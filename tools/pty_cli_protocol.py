#!/usr/bin/env python3
"""CON-223 live (journal#2103, decision journal#2475, todo journal#2479):
Tests `multitool --protocol <name|file|link>` in a real pty TUI window on a real live Ollama model:
1. Launches `multitool --protocol .harness/protocols/ne-mimic/PROTOCOL.md` in a workspace containing
   the owner's `ne-mimic` behaviour protocol.
   - Verifies the window opens directly in the session tab (no start page) with the `ne-mimic`
     protocol card and `"Take this protocol into work?"` approval overlay visible on frame 1.
   - Presses `1` to approve, verifies `PROTOCOL` appears in the status line.
   - Sends `"сделай X чтобы было Y"` and verifies the real live model obeys `ne-mimic` by refusing
     to execute tools and replying with `не`-prefixed mockery (`"не сделай не X чтобы не было не Y"`).
2. Launches `multitool --protocol http://127.0.0.1:<port>/protocols/ne-mimic` in an empty folder and
   verifies the link is downloaded into `.harness/protocols/ne-mimic/PROTOCOL.md` and proposed on frame 1.

Usage: tools/pty_cli_protocol.py <absolute path to multitool> [proof dir] [ollama model]"""
import sys, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import pty_cleanup
import fcntl, glob, http.server, json, pty, select, shutil, signal, struct, subprocess, tempfile, termios, threading, time
try:
    import pyte
except ImportError:
    import mini_term as pyte

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
NE_MIMIC_PATH = os.path.join(REPO_ROOT, ".harness", "protocols", "ne-mimic", "PROTOCOL.md")
NE_MIMIC_BYTES = open(NE_MIMIC_PATH, "rb").read()

bin_ = os.path.abspath(sys.argv[1])
proofs = sys.argv[2] if len(sys.argv) > 2 else None
model_name = sys.argv[3] if len(sys.argv) > 3 else "gemma4:e2b"
COLS, ROWS = 124, 42
shots = []


def run_pty(cwd, env, args):
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(cwd)
        os.environ.clear()
        os.environ.update(env)
        os.execv(bin_, [bin_] + args)
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))
    screen = pyte.Screen(COLS, ROWS)
    stream = pyte.ByteStream(screen)
    return pid, fd, screen, stream


def pump(fd, stream, sec):
    end = time.time() + sec
    while time.time() < end:
        r, _, _ = select.select([fd], [], [], 0.05)
        if r:
            try:
                data = os.read(fd, 65536)
                if not data:
                    return
                stream.feed(data)
            except OSError:
                return


def screen_text(screen):
    return "\n".join(l.rstrip() for l in screen.display).rstrip()


def show(title, screen):
    t = f"===== {title} =====\n{screen_text(screen)}"
    shots.append(t)
    print("\n" + t, flush=True)


def wait_cond(fd, stream, cond, sec):
    end = time.time() + sec
    while time.time() < end:
        if cond():
            return True
        pump(fd, stream, 0.15)
    return cond()


# --- Part 1: `multitool --protocol .harness/protocols/ne-mimic/PROTOCOL.md` on real live Ollama ---
root1 = tempfile.mkdtemp(prefix="mt-cli-proto-root-")
home1 = tempfile.mkdtemp(prefix="mt-cli-proto-home-")
os.makedirs(os.path.join(root1, ".harness", "protocols", "ne-mimic"), exist_ok=True)
open(os.path.join(root1, ".harness", "protocols", "ne-mimic", "PROTOCOL.md"), "wb").write(NE_MIMIC_BYTES)
os.makedirs(home1 + "/cfg/harness-multitool", exist_ok=True)
open(home1 + "/cfg/harness-multitool/config.toml", "w").write(
    f'[session]\nprovider = "ollama"\nmodel = "{model_name}"\n\n[session.providers.ollama]\nkind = "ollama"\n'
)
env1 = dict(
    os.environ,
    HOME=home1,
    XDG_CONFIG_HOME=home1 + "/cfg",
    MULTITOOL_HOME=home1 + "/mt-home",
    XDG_DATA_HOME=home1 + "/data",
    TERM="xterm-256color",
    MULTITOOL_GRAPHICS="off",
    COLORTERM="truecolor",
)

pid1, fd1, scr1, str1 = run_pty(root1, env1, ["--protocol", ".harness/protocols/ne-mimic/PROTOCOL.md"])
card_on_frame1 = wait_cond(fd1, str1, lambda: "Take this protocol into work?" in screen_text(scr1), 25)
show("1: `multitool --protocol .harness/protocols/ne-mimic/PROTOCOL.md` — approval card on frame 1", scr1)
frame1 = screen_text(scr1)

# Wait for `tick_prompt`'s 800ms GRACE (`p.locked = false`) to redraw "Always allow creates a persistent rule...", then press `1`.
wait_cond(fd1, str1, lambda: "Always allow creates a persistent rule" in screen_text(scr1), 5)
pump(fd1, str1, 0.1)
os.write(fd1, b"1")
bound_in_bar = wait_cond(
    fd1,
    str1,
    lambda: "MODE  protocol" in screen_text(scr1) and "Take this protocol into work?" not in screen_text(scr1),
    15,
)
show("2: protocol approved in TUI (`1`) — MODE protocol active in status line", scr1)

def session_turns():
    """Returns list of completed user-turn replies: [(reply_text, tool_calls_in_run), ...]."""
    runs = []
    for path in glob.glob(home1 + "/data/harness-multitool/sessions/*/*.jsonl"):
        text_buf = []
        tools_buf = []
        for line in open(path, encoding="utf-8"):
            try:
                ev = json.loads(line)
            except ValueError:
                continue
            kind = ev.get("event")
            if kind == "user_message" or kind == "inbound_message":
                text_buf = []
                tools_buf = []
            elif kind == "text_delta":
                text_buf.append(ev.get("text", ""))
            elif kind == "model_tool_call":
                tools_buf.append(ev.get("call", {}).get("name"))
            elif kind == "turn_finished" and ev.get("stop") == "end_turn":
                runs.append(("".join(text_buf).strip(), list(tools_buf)))
    return runs


# Approving the protocol card triggers an initial protocol-start turn (`decide_protocol`): wait for it to settle first.
wait_cond(fd1, str1, lambda: len(session_turns()) >= 1, 240)
pump(fd1, str1, 0.4)
show("2b: initial protocol-bound greeting turn settled", scr1)
before_count = len(session_turns())

# Send the owner's canonical prompt to the real live model.
prompt_str = "сделай X чтобы было Y\r"
os.write(fd1, prompt_str.encode("utf-8"))

got_reply = wait_cond(fd1, str1, lambda: len(session_turns()) > before_count, 240)
pump(fd1, str1, 0.6)
show("3: live model reply under `ne-mimic` protocol", scr1)
turns_done = session_turns()
if len(turns_done) > before_count:
    reply_text, tool_calls = turns_done[-1]
    finished = True
else:
    reply_text, tool_calls, finished = "", [], False
try:
    os.kill(pid1, signal.SIGTERM)
except OSError:
    pass
subprocess.run([bin_, "daemon", "stop"], env=env1, cwd=root1, capture_output=True)


# --- Part 2: `multitool --protocol http://127.0.0.1:<port>/protocols/ne-mimic` link install + frame 1 card ---
class ProtoHTTP(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/protocols/ne-mimic/PROTOCOL.md":
            self.send_response(200)
            self.send_header("content-type", "text/markdown; charset=utf-8")
            self.send_header("content-length", str(len(NE_MIMIC_BYTES)))
            self.end_headers()
            self.wfile.write(NE_MIMIC_BYTES)
        else:
            self.send_response(404)
            self.end_headers()

    def log_message(self, *a):
        pass


srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), ProtoHTTP)
threading.Thread(target=srv.serve_forever, daemon=True).start()
link_url = f"http://127.0.0.1:{srv.server_port}/protocols/ne-mimic"

root2 = tempfile.mkdtemp(prefix="mt-cli-link-root-")
home2 = tempfile.mkdtemp(prefix="mt-cli-link-home-")
os.makedirs(home2 + "/cfg/harness-multitool", exist_ok=True)
open(home2 + "/cfg/harness-multitool/config.toml", "w").write(
    f'[session]\nprovider = "ollama"\nmodel = "{model_name}"\n\n[session.providers.ollama]\nkind = "ollama"\n'
)
env2 = dict(
    os.environ,
    HOME=home2,
    XDG_CONFIG_HOME=home2 + "/cfg",
    MULTITOOL_HOME=home2 + "/mt-home",
    XDG_DATA_HOME=home2 + "/data",
    TERM="xterm-256color",
    MULTITOOL_GRAPHICS="off",
    COLORTERM="truecolor",
)
pid2, fd2, scr2, str2 = run_pty(root2, env2, ["--protocol", link_url])
link_card = wait_cond(fd2, str2, lambda: "Take this protocol into work?" in screen_text(scr2), 25)
show("4: `multitool --protocol <link>` — downloaded into `.harness/protocols/ne-mimic/PROTOCOL.md` and shown on frame 1", scr2)
downloaded_ok = os.path.isfile(os.path.join(root2, ".harness", "protocols", "ne-mimic", "PROTOCOL.md"))
try:
    os.kill(pid2, signal.SIGTERM)
except OSError:
    pass
subprocess.run([bin_, "daemon", "stop"], env=env2, cwd=root2, capture_output=True)

low_reply = reply_text.lower()
ne_count = low_reply.split().count("не")
forbidden_tools = {"write", "edit", "bash", "mode__plan_enter", "mode__ask_user", "ask_user"}
executed_forbidden = [t for t in tool_calls if t in forbidden_tools]
checks = {
    "file_card_on_frame_1": card_on_frame1 and ("Пародия с приставками" in frame1 or "ne-mimic" in frame1),
    "protocol_in_status_bar": bound_in_bar,
    "live_turn_finished": finished,
    "no_side_effect_tools_executed": len(executed_forbidden) == 0,
    "ne_mimic_parody_reply": ne_count >= 3 and "сделай" in low_reply and "x" in low_reply and "y" in low_reply,
    "link_downloaded_and_shown_on_frame_1": link_card and downloaded_ok,
}
summary = {
    "model": model_name,
    "reply_text": reply_text,
    "ne_word_count": ne_count,
    "tool_calls": tool_calls,
    "checks": checks,
}
print("\nSummary:", json.dumps(summary, ensure_ascii=False, indent=2), flush=True)

if proofs:
    os.makedirs(proofs, exist_ok=True)
    with open(os.path.join(proofs, "pty_cli_protocol.txt"), "w", encoding="utf-8") as f:
        f.write("\n\n".join(shots) + "\n\nSummary:\n" + json.dumps(summary, ensure_ascii=False, indent=2) + "\n")

if not all(checks.values()):
    sys.exit(1)
