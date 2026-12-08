#!/usr/bin/env python3
"""Pipeline modes end to end in a real window (CON-226 as amended, journal#2371, todo
journal#2375; first built for journal#2303). Run as
`uv run --with pyte python tools/pty_plan_pipeline.py <multitool> <proof dir>`.

A real multitool window, in a home of its own with its own daemon, runs on a fake Anthropic model on
127.0.0.1 that plays the agent. The steps:
1. Asked to plan as a pipeline, it enters Plan + Pipeline (mode__plan_enter with pipeline): the
   status line shows 'plan + pipeline'. It writes two todos, a mind map, and the plan's chart: a
   chain start → A → B → end, and asks to leave naming the chart.
2. The user approves in the window (key 1): the status line shows 'debug + pipeline', the harness
   starts the pipeline and gives the agent task A, the chart drawn with A lit.
3. For each task it writes Implements and Verifies with a proof, and never closes the todo: the
   verification does, and the next task comes with B lit.
4. After B's verification the session is back in normal mode, and the window stays.

Checked from the window's screen and from what the model was sent. Screens are kept in <proof dir>."""
import fcntl, http.server, json, os, pty, re, select, signal, struct, subprocess, sys, tempfile, termios, threading, time
import pyte

BIN, OUT = sys.argv[1], sys.argv[2]
os.makedirs(OUT, exist_ok=True)
LOG = os.path.join(OUT, "model.log")
open(LOG, "w").close()


def sse(events):
    return "".join(f"event: {e['type']}\ndata: {json.dumps(e)}\n\n" for e in events).encode()


def turn(tool=None, text=""):
    ev = [{"type": "message_start", "message": {"usage": {"input_tokens": 10, "output_tokens": 1}}}]
    i = 0
    if text:
        ev += [{"type": "content_block_start", "index": i, "content_block": {"type": "text", "text": ""}}, {"type": "content_block_delta", "index": i, "delta": {"type": "text_delta", "text": text}}, {"type": "content_block_stop", "index": i}]
        i += 1
    if tool:
        tid, name, inp = tool
        ev += [{"type": "content_block_start", "index": i, "content_block": {"type": "tool_use", "id": tid, "name": name, "input": {}}}, {"type": "content_block_delta", "index": i, "delta": {"type": "input_json_delta", "partial_json": json.dumps(inp)}}, {"type": "content_block_stop", "index": i}]
    ev += [{"type": "message_delta", "delta": {"stop_reason": "tool_use" if tool else "end_turn"}, "usage": {"output_tokens": 5}}, {"type": "message_stop"}]
    return sse(ev)


class Agent:
    """The fake agent: a script of steps, each a tool call made from what the earlier answered."""

    def __init__(self):
        self.ids = {}
        self.steps = []
        self.n = 0
        self.reported = False

    def last_result(self, req):
        msgs = req.get("messages") or []
        if not msgs or not isinstance(msgs[-1].get("content"), list):
            return None
        for b in msgs[-1]["content"]:
            if isinstance(b, dict) and b.get("type") == "tool_result":
                c = b.get("content")
                return c if isinstance(c, str) else json.dumps(c)
        return None

    def last_text(self, req):
        msgs = req.get("messages") or []
        if not msgs:
            return ""
        c = msgs[-1].get("content")
        if isinstance(c, str):
            return c
        return " ".join(b.get("text", "") for b in c if isinstance(b, dict) and b.get("type") == "text")

    def plan(self):
        """The planning steps: each a function from the ids known to a tool call, or a key to keep."""
        return [
            ("enter", lambda i: ("mode__plan_enter", {"pipeline": True})),
            ("a", lambda i: ("journal_add", {"body": "Todo A: write the parser's tokenizer, with a test.", "category": "todo", "tags": ["parser"], "flags": ["todo"]})),
            ("b", lambda i: ("journal_add", {"body": "Todo B: write the parser's grammar, with a test.", "category": "todo", "tags": ["parser"], "flags": ["todo"]})),
            ("mm", lambda i: ("mindmap_new", {"title": "The parser plan"})),
            ("mmn", lambda i: ("mindmap_add", {"map": i["mm"], "text": "Tokenizer, then grammar", "kind": "task", "refs": [i["a"], i["b"]]})),
            ("fc", lambda i: ("flowchart_new", {"title": "The parser plan: tasks in order", "direction": "right"})),
            ("s", lambda i: ("flowchart_add", {"map": i["fc"], "text": "approved", "kind": "start", "after": i["fc_root"]})),
            ("n1", lambda i: ("flowchart_add", {"map": i["fc"], "text": "A: tokenizer", "kind": "process", "after": i["s"], "refs": [i["a"]]})),
            ("n2", lambda i: ("flowchart_add", {"map": i["fc"], "text": "B: grammar", "kind": "process", "after": i["n1"], "refs": [i["b"]]})),
            ("end", lambda i: ("flowchart_add", {"map": i["fc"], "text": "done", "kind": "end", "after": i["n2"]})),
            ("exit", lambda i: ("mode__plan_exit", {"plan": f"Two tasks, journal#{i['a']} then journal#{i['b']}, run as a plan pipeline over flowchart #{i['fc']}.", "flowchart": i["fc"]})),
        ]

    def task(self, todo):
        return [
            ("impl", lambda i: ("journal_add", {"body": f"Implements journal#{todo}: done in the parser.", "category": "update", "tags": ["parser"], "flags": ["unverified"]})),
            ("ver", lambda i: ("journal_add", {"body": f"Verifies journal#{i['impl']}: cargo test parser passed, 3 tests, run once on this machine.", "category": "update", "tags": ["parser"], "flags": ["verified"], "proof": ["cargo test parser: 3 passed"]})),
        ]

    def answer(self, req):
        self.n += 1
        result = self.last_result(req)
        said = self.last_text(req)
        if result is not None and self.steps:
            key = self.steps[0][0]
            try:
                got = json.loads(result)
            except ValueError:
                got = {}
            if isinstance(got, dict):
                if "id" in got:
                    self.ids[key] = got["id"]
                if key == "fc" and "root" in got:
                    self.ids["fc_root"] = got["root"]
                if key in ("s", "n1", "n2", "end") and "nodes" in got:
                    self.ids[key] = max(n["id"] for n in got["nodes"])
            self.steps.pop(0)
        # A callback can come with a tool's answer, in the same message, while a run goes on.
        if "[callback:pipeline:plan]" in said:
            if "final report" in said:
                self.reported = True
                return turn(None, f"Report: the plan is done. journal#{self.ids.get('a')} and journal#{self.ids.get('b')} are closed with their verification.")
            todo = int(re.findall(r"is journal#(\d+)", said)[-1])
            self.steps = self.task(todo)
        elif result is None:
            if "plan it" in said:
                self.steps = [("_", None)] + self.plan()
                self.steps.pop(0)
            else:
                return turn(None, "Noted.")
        if not self.steps:
            return turn(None, "Waiting.")
        key, make = self.steps[0]
        # A task's first step waits, so the window's card with that task lit can be seen.
        if key == "impl":
            time.sleep(4)
        name, inp = make(self.ids)
        return turn((f"t{self.n}", name, inp))


agent = Agent()


class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("content-length", 0)))
        with open(LOG, "ab") as f:
            f.write(body + b"\n")
        try:
            out = agent.answer(json.loads(body))
        except Exception as e:  # the fake must never hang the window
            out = turn(None, f"fake model error: {e}")
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("content-length", str(len(out)))
        self.end_headers()
        self.wfile.write(out)

    def log_message(self, *a):
        pass


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
port = server.server_address[1]
threading.Thread(target=server.serve_forever, daemon=True).start()

root = tempfile.mkdtemp(prefix="mt-planpipe-")
home = tempfile.mkdtemp(prefix="mt-planpipe-home-")
subprocess.run(["git", "-C", root, "init", "-q", "-b", "main"], check=True)
os.makedirs(home + "/cfg/harness-multitool")
open(home + "/cfg/harness-multitool/config.toml", "w").write(f'[session]\nprovider = "anthropic"\nmodel = "fake"\n[session.providers.anthropic]\nbase_url = "http://127.0.0.1:{port}"\n[session.auth.anthropic]\nnone = true\n')
env = dict(os.environ, HOME=home, MULTITOOL_HOME=home + "/.harness", XDG_DATA_HOME=home + "/data", XDG_CONFIG_HOME=home + "/cfg", TERM="xterm-256color", MULTITOOL_GRAPHICS="off")
for k in ("ANTHROPIC_API_KEY", "MULTITOOL_DAEMON_URL", "MULTITOOL_TELEGRAM_TOKEN"):
    env.pop(k, None)
pid, fd = pty.fork()
if pid == 0:
    os.chdir(root)
    os.execve(BIN, [BIN, "--new"], env)
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 50, 160, 0, 0))
screen = pyte.Screen(160, 50)
stream = pyte.ByteStream(screen)
seen = ""
alive = True


last_text = ""


def text():
    """The screen as text; pyte can fail on a wide character mid-frame, and then the last one is kept."""
    global last_text
    try:
        last_text = "\n".join(l.rstrip() for l in screen.display)
    except IndexError:
        pass
    return last_text


def pump(sec):
    global seen, alive
    end = time.time() + sec
    while time.time() < end and alive:
        r, _, _ = select.select([fd], [], [], 0.1)
        if r:
            try:
                data = os.read(fd, 65536)
            except OSError:
                alive = False
                return
            if not data:
                alive = False
                return
            stream.feed(data)
            seen += text() + "\n"


def wait(cond, sec):
    end = time.time() + sec
    while time.time() < end and alive and not cond():
        pump(0.3)
    return cond()


def model():
    return open(LOG, encoding="utf-8", errors="replace").read()


def shot(name):
    open(os.path.join(OUT, name), "w").write("\n".join(l for l in text().splitlines() if l.strip()))


r = {}
pump(6)
for c in "plan it as a pipeline: the parser, two tasks":
    os.write(fd, c.encode())
    time.sleep(0.005)
os.write(fd, b"\r")
r["status_plan_pipeline"] = wait(lambda: "plan + pipeline" in seen, 60)
r["plan_card_asked"] = wait(lambda: "Two tasks, journal#" in " ".join(seen.split()), 90)
pump(1)
shot("1-plan-card.txt")
os.write(fd, b"1")
r["approved_to_debug_pipeline"] = wait(lambda: "debug and pipeline mode are on" in model(), 60)
r["status_debug_pipeline"] = wait(lambda: "debug + pipeline" in text(), 30)
r["task_a_given_by_the_harness"] = wait(lambda: "[callback:pipeline:plan]" in model() and f"is journal#{agent.ids.get('a')}" in model(), 60)
r["first_card"] = wait(lambda: "A: tokenizer" in " ".join(seen.split()) and "B: grammar" in " ".join(seen.split()), 30)
pump(1.5)
shot("2-started-card.txt")
# The lit node is framed: at the start A's box is, B's is not.
lines = text().splitlines()
# The newest card is the lowest on the screen; its lit node has the frame's right edge beside it.
row = next((l for l in reversed(lines) if "A: tokenizer" in l and "B: grammar" in l), "")
r["start_lights_a"] = "A: tokenizer ▌│" in row and "B: grammar ▌│" not in row
r["woken_with_task_b"] = wait(lambda: "[callback:pipeline:plan]" in model() and f"is journal#{agent.ids.get('b')}" in model(), 120)
pump(1.5)
shot("3-after-task-a.txt")
row = next((l for l in reversed(text().splitlines()) if "A: tokenizer" in l and "B: grammar" in l), "")
r["after_a_lights_b"] = "B: grammar ▌│" in row and "A: tokenizer ▌│" not in row
r["normal_mode_at_the_end"] = wait(lambda: "Back to normal mode" in " ".join(seen.split()), 120)
pump(2)
r["status_normal"] = any("normal" in l and "MODE" in l for l in text().splitlines())
shot("4-normal-mode.txt")
r["window_stays"] = alive and not wait(lambda: not alive, 5)
for c in "/exit\r":
    os.write(fd, c.encode())
    time.sleep(0.02)
pump(2)
try:
    os.kill(pid, signal.SIGKILL)
except ProcessLookupError:
    pass
# The pipeline as the daemon keeps it.
kept = json.load(open(home + "/data/harness-multitool/pipelines/plan.json"))
def agent_calls():
    """The tools the agent called, from the messages the model was sent (not the tool list)."""
    names = set()
    for line in model().splitlines():
        try:
            req = json.loads(line)
        except ValueError:
            continue
        for m in req.get("messages") or []:
            for b in m.get("content") if isinstance(m.get("content"), list) else []:
                if isinstance(b, dict) and b.get("type") == "tool_use":
                    names.add(b.get("name"))
    return names


calls = agent_calls()
r["agent_never_closed_a_todo"] = "journal_close" not in calls and "plan_pipeline_start" not in calls and "journal_add" in calls
r["kept_done"] = kept[0]["state"] == "done" and all(t["done"] for t in kept[0]["tasks"])
r["ids"] = agent.ids
r["debug"] = {"requests": agent.n}
json.dump(kept, open(os.path.join(OUT, "plan.json"), "w"), indent=1)
# The daemon of that home, stopped.
try:
    p = json.load(open(home + "/data/harness-multitool/daemon/address.json")).get("pid")
    if p:
        os.kill(int(p), signal.SIGTERM)
except (OSError, ValueError):
    pass
time.sleep(1)
subprocess.run(["rm", "-rf", root, home])
print(json.dumps(r, indent=1))
json.dump(r, open(os.path.join(OUT, "result.json"), "w"), indent=1)
sys.exit(0 if all(v for k, v in r.items() if k not in ("ids", "debug")) else 1)
