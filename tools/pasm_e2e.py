#!/usr/bin/env python3
"""PASM end to end (CON-216, todo journal#1906), apart from the user's own daemon.

The daemon runs in a Docker container: a rootfs of only the dynamic loader, libc, libm, libgcc_s
and dash, imported as pasm-e2e-daemon:local, the multitool binary mounted read-only at its own path,
the e2e folder mounted at its own path, and the host's network (to reach Ollama). Two terminal
windows run on the host under a pty with the same isolated HOME, data, config and profiles, so they
connect to that daemon and nothing of the user's. The agents run on Ollama (the own loop).

The agents are told to make and join the pipeline. Then a client opens two runs, verifies every
reply's signature, sends each run's next state after each reply, and checks that both close.
Usage: tools/pasm_e2e.py <absolute path to multitool> <proof dir> [model]
"""
import sys, os; sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import pty_cleanup
import json, time, pty, fcntl, struct, termios, select, sqlite3, subprocess, tempfile, threading, hmac, hashlib, uuid
from http.server import BaseHTTPRequestHandler, HTTPServer
import urllib.request, urllib.error

for _k in list(os.environ):
    if _k.startswith("MULTITOOL_OWN_"):
        os.environ.pop(_k, None)

binary, proofs = sys.argv[1], sys.argv[2]
# A bind mount of a missing path is made by Docker, as root: never ask for one.
if not os.path.isfile(binary): sys.exit(f"no binary at {binary}: build it first")
extra_args = [a for a in sys.argv[3:] if not a.startswith("--")]
flags = {a for a in sys.argv[3:] if a.startswith("--")}
model = extra_args[0] if extra_args else "gemma4:e2b"
kill_mid_iteration = "--no-kill" not in flags
os.makedirs(proofs, exist_ok=True)
base = tempfile.mkdtemp(prefix="pasm-e2e-")
home, data, cfg, mt, project = (f"{base}/{d}" for d in ("home", "data", "cfg", "mt", "project"))
for d in (home, data, cfg + "/harness-multitool", mt, project):
    os.makedirs(d, exist_ok=True)
open(cfg + "/harness-multitool/config.toml", "w").write(f'[session]\nprovider = "ollama"\nmodel = "{model}"\n\n[session.providers.ollama]\nkind = "ollama"\n')
env = dict(os.environ, HOME=home, XDG_DATA_HOME=data, XDG_CONFIG_HOME=cfg, MULTITOOL_HOME=mt, TERM="xterm-256color", MULTITOOL_GRAPHICS="off")
datadir = data + "/harness-multitool"
log = open(f"{proofs}/e2e.log", "w")
def say(*a):
    line = " ".join(str(x) for x in a)
    print(line, flush=True); log.write(line + "\n"); log.flush()

# The template, in the project's journal: Order placed -> Check card -> Shipped.
node = lambda i, kind, text: {"id": i, "parent": 1, "kind": kind, "text": text, "state": "open", "refs": [], "author": None}
chart = {"id": 1, "title": "orders", "owner_nick": "e2e", "owner_host": None, "state": "open", "shared": True, "layout": "flowchart", "direction": "right", "node_count": 4, "open_nodes": 4, "created_at": 1, "updated_at": 1,
         "root": 1, "nodes": [{"id": 1, "parent": None, "kind": "topic", "text": "orders", "state": "open", "refs": [], "author": None}, node(2, "start", "Order placed"), node(3, "process", "Check card"), node(4, "end", "Shipped")],
         "edges": [{"id": 1, "from": 2, "to": 3, "label": "", "refs": []}, {"id": 2, "from": 3, "to": 4, "label": "", "refs": []}], "chains": [], "links": []}
subprocess.run([binary, "journal", "import", "--dir", project, "-"], input=json.dumps({"map": chart}) + "\n", text=True, env=env, check=True, capture_output=True)
states = f"{project}/.harness/pasm/orders/states"
os.makedirs(states, exist_ok=True)
open(f"{states}/order-placed.md", "w").write("A new order came. Call the tool pasm_reply now, with data {\"accepted\": true, \"order\": <the value of data.order>} and the iteration number from the callback. Do nothing else.")
open(f"{states}/check-card.md", "w").write("Check the card: the card is ok when data.amount is under 100, else it is declined. Call the tool pasm_reply now, with data {\"ok\": true} or {\"ok\": false} and the iteration number from the callback. Do nothing else.")
open(f"{states}/shipped.md", "w").write("The order shipped. Call the tool pasm_reply now, with data {\"done\": true} and the iteration number from the callback. Do nothing else.")

# The daemon, in its container.
subprocess.run(["docker", "rm", "-f", "pasm-e2e"], capture_output=True)
bindir = os.path.dirname(binary)
run = ["docker", "run", "-d", "--name", "pasm-e2e", "--network", "host", "--user", f"{os.getuid()}:{os.getgid()}", "-v", f"{base}:{base}", "-v", f"{bindir}:{bindir}:ro", "-w", project]
for k in ("HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "MULTITOOL_HOME", "TERM"):
    run += ["-e", f"{k}={env[k]}"]
def start_container(prev_admin=None):
    subprocess.run(["docker", "rm", "-f", "pasm-e2e"], capture_output=True)
    subprocess.run(run + ["pasm-e2e-daemon:local", binary, "daemon"], check=True, capture_output=True)
    def ready():
        if not (os.path.exists(f"{datadir}/daemon/address.json") and os.path.exists(f"{datadir}/daemon/daemon.sock")):
            return False
        try:
            a = json.load(open(f"{datadir}/daemon/address.json"))
            return a.get("admin") and a.get("admin") != prev_admin
        except Exception:
            return False
    until("the daemon in the container", ready, 60)
    return json.load(open(f"{datadir}/daemon/address.json"))

def until(what, ok, sec):
    end = time.time() + sec
    while time.time() < end and not ok(): time.sleep(0.5)
    if not ok(): sys.exit(f"timed out: {what}")
address = start_container()
say("daemon in container pasm-e2e, port", address["port"], "pid", address.get("pid"))

# Two windows, each with one agent.
windows = []
def window(prompt):
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(project); os.environ.clear(); os.environ.update(env); os.execv(binary, [binary, "preview", "welcome"])
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 46, 140, 0, 0))
    windows.append((pid, fd))
    pump(fd, 4)
    for c in prompt + "\r":
        os.write(fd, c.encode()); time.sleep(0.003)
    return fd
def pump(fd, sec):
    end = time.time() + sec
    while time.time() < end:
        r, _, _ = select.select([fd], [], [], 0.05)
        if r:
            try: os.read(fd, 65536)
            except OSError: return
def pump_all(sec):
    end = time.time() + sec
    while time.time() < end:
        for _, fd in windows: pump(fd, 0.02)
db = lambda: sqlite3.connect(f"{datadir}/pasm/history.sqlite")
def rows(q, *a):
    try:
        with db() as c: return c.execute(q, a).fetchall()
    except sqlite3.Error: return []
def wait(what, ok, sec):
    end = time.time() + sec
    while time.time() < end and not ok(): pump_all(1)
    if not ok():
        say("TIMED OUT:", what); cleanup(); sys.exit(1)
def cleanup():
    for pid, fd in windows:
        try: os.kill(pid, 9)
        except OSError: pass
    subprocess.run(["docker", "logs", "pasm-e2e"], stdout=open(f"{proofs}/daemon.log", "w"), stderr=subprocess.STDOUT)
    subprocess.run(["docker", "rm", "-f", "pasm-e2e"], capture_output=True)

t0 = time.time()
window("Call the tool pasm_create with name \"orders\" and flowchart 1. Then call the tool pasm_join with pipeline \"orders\". Then say done.")
wait("the pipeline made", lambda: rows("SELECT token FROM pipelines WHERE name='orders'"), 600)
window("Call the tool pasm_join with pipeline \"orders\". Then say done.")
wait("two agents in the pool", lambda: len(rows("SELECT session FROM pool WHERE pipeline='orders'")) == 2, 600)
token = rows("SELECT token FROM pipelines WHERE name='orders'")[0][0]
project_id = rows("SELECT project FROM pipelines WHERE name='orders'")[0][0]
pool = [r[0] for r in rows("SELECT session FROM pool WHERE pipeline='orders'")]
say("pipeline made and joined in", round(time.time() - t0), "s; pool", pool)

# The client: replies verified, each run's next state sent after each reply.
replies, bad = [], []
class Reply(BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers["content-length"]))
        sig = "sha256=" + hmac.new(token.encode(), body, hashlib.sha256).hexdigest()
        ok = hmac.compare_digest(sig, self.headers.get("x-multitool-signature", ""))
        (replies if ok else bad).append(json.loads(body))
        self.send_response(200); self.end_headers()
    def log_message(self, *a): pass
server = HTTPServer(("127.0.0.1", 0), Reply)
threading.Thread(target=server.serve_forever, daemon=True).start()
reply_url = f"http://127.0.0.1:{server.server_port}/reply"
def callback_url():
    return f"http://127.0.0.1:{address['port']}/pasm/{project_id}/orders/callback"
def post(body):
    req = urllib.request.Request(callback_url(), json.dumps(body).encode(), {"content-type": "application/json", "authorization": f"Bearer {token}"})
    try:
        with urllib.request.urlopen(req) as r: return r.status, json.loads(r.read())
    except urllib.error.HTTPError as e: return e.code, json.loads(e.read() or b"{}")
amounts = {"order-1": 50, "order-2": 150}
for key in amounts:
    status, answer = post({"uuid": str(uuid.uuid4()), "idempotent_id": key, "state": "Order placed", "data": {"order": key}, "reply_url": reply_url})
    say("open", key, status, answer)

killed_mid_run = False
redelivered_after_kill = False
if kill_mid_iteration:
    # Wait until at least one opening callback has entered an agent's inbox in memory (`delivered_ms IS NOT NULL`)
    # while still unanswered (`replied_ms IS NULL`), then SIGKILL the daemon container mid-iteration!
    t_wait = time.time() + 30
    while time.time() < t_wait:
        pump_all(0.05)
        if rows("SELECT 1 FROM iterations i JOIN callbacks c ON c.run=i.run AND c.iteration=i.n WHERE i.replied_ms IS NULL AND c.delivered_ms IS NOT NULL"):
            break
    prev_admin = address["admin"]
    subprocess.run(["docker", "logs", "pasm-e2e"], stdout=open(f"{proofs}/daemon-before-kill.log", "w"), stderr=subprocess.STDOUT)
    subprocess.run(["docker", "kill", "-s", "KILL", "pasm-e2e"], check=True, capture_output=True)
    killed_mid_run = True
    say("SIGKILLed pasm-e2e mid-iteration; restarting container on the same data dir")
    address = start_container(prev_admin=prev_admin)
    say("restarted daemon in container pasm-e2e, new port", address["port"], "pid", address.get("pid"))
    redelivered_after_kill = len(rows("SELECT 1 FROM iterations WHERE attempts >= 2")) >= 1
nxt = {"Order placed": ("Check card", lambda k: {"amount": amounts[k]}), "Check card": ("Shipped", lambda k: {})}
sent = set()
def drive():
    for r in list(replies):
        k, st = r["idempotent_id"], r.get("state")
        if (k, st) in sent or st not in nxt: continue
        sent.add((k, st))
        state, data = nxt[st]
        say("reply", k, st, r["data"], "-> send", state, post({"uuid": str(uuid.uuid4()), "idempotent_id": k, "state": state, "data": data(k)}))
    return len([r for r in replies if r.get("state") == "Shipped"]) == 2
wait("both runs shipped", drive, 1200)
# The daemon reads each iteration's tool calls from the agent's log a few seconds after its reply.
wait("every iteration's tool calls read", lambda: len(rows("SELECT 1 FROM iterations WHERE tools_ms IS NULL")) == 0, 60)

# The evidence.
runs = rows("SELECT idempotent_id, session, outcome, iteration FROM runs WHERE pipeline='orders' ORDER BY idempotent_id")
iterations = rows("SELECT r.idempotent_id, i.n, i.node, i.attempts, i.reply FROM iterations i JOIN runs r ON r.id = i.run ORDER BY r.idempotent_id, i.n")
tools = rows("SELECT r.idempotent_id, t.iteration, t.name FROM tool_calls t JOIN runs r ON r.id = t.run ORDER BY r.idempotent_id, t.iteration")
by_key = {}
for (k, s) in rows("SELECT r.idempotent_id, r.session FROM runs r"): by_key[k] = s
check = {
    "both closed done": all(r[2] == "done" for r in runs) and len(runs) == 2,
    "each run on its own agent": len({r[1] for r in runs}) == 2,
    "every reply signed": not bad and len(replies) == 6,
    "the instructions followed": {r["idempotent_id"]: r["data"] for r in replies if r.get("state") == "Check card"} == {"order-1": {"ok": True}, "order-2": {"ok": False}},
    "the tool calls of every iteration recorded": len({(t[0], t[1]) for t in tools if t[2] == "pasm_reply"}) == 6,
    "accepted with the order": all(r["data"].get("order") == r["idempotent_id"] for r in replies if r.get("state") == "Order placed"),
    "durable recovery after SIGKILL": (not kill_mid_iteration) or (killed_mid_run and any(i[3] >= 2 for i in iterations)),
}
result = {"model": model, "seconds": round(time.time() - t0), "runs": runs, "iterations": iterations, "tool_calls": tools, "replies": replies, "unsigned": bad, "check": check}
json.dump(result, open(f"{proofs}/e2e.json", "w"), indent=1, default=str)
say(json.dumps(check, indent=1))
cleanup()
sys.exit(0 if all(check.values()) else 1)
