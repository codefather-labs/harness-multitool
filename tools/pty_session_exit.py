#!/usr/bin/env python3
"""CON-230 live (journal#2270, spec journal#2473, todo journal#2476):
Launches a real `multitool --new` TUI window in a pty against an isolated daemon + model endpoint,
sends a prompt asking the agent to finish its task and call `session_exit`, and verifies:
1. The TUI window process exits cleanly on its own with code `0` (no permission card hang).
2. `multitool daemon --status` reports `open_windows: []` once the turn completes.
3. `<session>.jsonl` ends cleanly with the `session_exit` tool result, the final assistant summary,
   and `turn_end`.
Usage: tools/pty_session_exit.py <absolute path to multitool> [proof dir]"""
import sys, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import pty_cleanup
import fcntl, glob, http.server, json, pty, select, struct, subprocess, tempfile, termios, threading, time
try:
    import pyte
except ImportError:
    import mini_term as pyte


def sse(ev):
    return "".join(f"event: {e['type']}\ndata: {json.dumps(e)}\n\n" for e in ev).encode()


def turn(text, tool=None):
    ev = [
        {"type": "message_start", "message": {"usage": {"input_tokens": 200, "output_tokens": 1}}},
        {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}},
        {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}},
        {"type": "content_block_stop", "index": 0},
    ]
    if tool:
        ev += [
            {"type": "content_block_start", "index": 1, "content_block": {"type": "tool_use", "id": tool[0], "name": tool[1], "input": {}}},
            {"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": json.dumps(tool[2])}},
            {"type": "content_block_stop", "index": 1},
        ]
    ev += [
        {"type": "message_delta", "delta": {"stop_reason": "tool_use" if tool else "end_turn"}, "usage": {"output_tokens": 20}},
        {"type": "message_stop"},
    ]
    return sse(ev)


turns = [
    turn("Working on the task and scheduling window exit.", ("e1", "session_exit", {})),
    turn("All work finished; window closed cleanly via session_exit."),
]
requests = []


class Model(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        requests.append(self.rfile.read(int(self.headers.get("content-length", 0))).decode())
        if len(requests) == 2:
            # Small pause so the daemon finishes after the TUI has detached with finish-work.
            time.sleep(0.3)
        b = turns.pop(0) if turns else turn("done")
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("content-length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)

    def log_message(self, *a):
        pass


model = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Model)
threading.Thread(target=model.serve_forever, daemon=True).start()

root = tempfile.mkdtemp(prefix="mt-exit-root")
home = tempfile.mkdtemp(prefix="mt-exit-home")
os.makedirs(home + "/cfg/harness-multitool")
with open(home + "/cfg/harness-multitool/config.toml", "w") as f:
    f.write(
        f'[session]\nprovider = "anthropic"\nmodel = "claude-sonnet-4-6"\n\n'
        f'[session.providers.anthropic]\nbase_url = "http://127.0.0.1:{model.server_port}"\n'
    )

COLS, ROWS = 120, 36
bin_ = os.path.abspath(sys.argv[1])
proofs = sys.argv[2] if len(sys.argv) > 2 else None
env = dict(
    os.environ,
    XDG_CONFIG_HOME=home + "/cfg",
    MULTITOOL_HOME=home + "/mt-home",
    XDG_DATA_HOME=home + "/data",
    ANTHROPIC_API_KEY="test-key-local-fake",
    TERM="xterm-256color",
    MULTITOOL_GRAPHICS="off",
    COLORTERM="truecolor",
)

pid, fd = pty.fork()
if pid == 0:
    os.chdir(root)
    os.environ.update(env)
    os.execv(bin_, [bin_, "--new"])

fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))
screen = pyte.Screen(COLS, ROWS)
stream = pyte.ByteStream(screen)


def pump(sec):
    end = time.time() + sec
    while time.time() < end:
        r, _, _ = select.select([fd], [], [], 0.05)
        if r:
            try:
                data = os.read(fd, 65536)
                if not data:
                    return False
                stream.feed(data)
            except OSError:
                return False
    return True


def text():
    return "\n".join(l.rstrip() for l in screen.display).rstrip()


shots = []


def show(title):
    s = f"===== {title} =====\n{text()}"
    shots.append(s)
    print("\n" + s)


deadline = time.time() + 25
while time.time() < deadline and "claude-sonnet-4-6" not in text():
    pump(0.1)
show("1: session tab ready in `multitool --new`")

os.write(fd, b"Finish the task and close your session.\r")

# Wait for the TUI child process to exit on its own via `session_exit`.
exit_code = None
deadline = time.time() + 25
while time.time() < deadline:
    pump(0.1)
    wpid, status = os.waitpid(pid, os.WNOHANG)
    if wpid == pid:
        exit_code = os.waitstatus_to_exitcode(status)
        break
show(f"2: last rendered frame before window exit (exit_code={exit_code})")

# Wait for the daemon to finish the closing turn and drop the window.
status_json = {}
deadline = time.time() + 15
while time.time() < deadline:
    res = subprocess.run([bin_, "daemon", "--status"], env=env, cwd=root, capture_output=True, text=True)
    if res.returncode == 0 and res.stdout.strip():
        try:
            status_json = json.loads(res.stdout)
        except ValueError:
            pass
    conv = status_json.get("conversations", {})
    if len(requests) >= 2 and conv.get("windows") == 0 and conv.get("busy") == 0:
        break
    time.sleep(0.15)

logs = glob.glob(home + "/data/harness-multitool/sessions/*/*.jsonl")
log_text = open(logs[0]).read() if logs else ""

# Stop isolated daemon cleanly.
subprocess.run([bin_, "daemon", "stop"], env=env, cwd=root, capture_output=True)

conv = status_json.get("conversations", {})
checks = {
    "window_exit_zero": exit_code == 0,
    "both_turns_ran": len(requests) == 2,
    "no_open_windows": conv.get("windows") == 0 and conv.get("busy") == 0 and conv.get("roots") == [],
    "log_has_tool_result": "Closing: this window will leave once your turn ends." in log_text,
    "log_has_final_summary": "All work finished; window closed cleanly via session_exit." in log_text,
    "log_has_turn_end": '"event":"turn_finished"' in log_text and '"stop":"end_turn"' in log_text,
}
print("\nChecks:", json.dumps(checks, indent=2))
print("Daemon status after turn:", json.dumps(status_json, indent=2))

if proofs:
    os.makedirs(proofs, exist_ok=True)
    with open(os.path.join(proofs, "pty_session_exit.txt"), "w") as f:
        f.write("\n\n".join(shots) + "\n\nChecks:\n" + json.dumps(checks, indent=2) + "\n\nDaemon status:\n" + json.dumps(status_json, indent=2) + "\n\nSession log:\n" + log_text)

if not all(checks.values()):
    sys.exit(1)
