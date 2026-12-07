#!/usr/bin/env python3
"""An Ollama server on another address, set in a real window's Settings (CON-190 point 12,
journal#2325, todo journal#2328). Run as
`uv run --with pyte python tools/pty_ollama_remote.py <multitool> <proof dir>`.

- A second `ollama serve` listens on 172.17.0.1:11500, the docker bridge: a network address, not
  loopback, that is not reachable from the LAN. It reads the system's models, read-only.
- A proxy on 172.17.0.1:11501 lets a request through only with `Authorization: Bearer secret`.
- The window runs in a home of its own, on the Ollama row with gemma4:e2b. In Settings > Provider it
  types the second server's address on the Server line, and a turn is answered from there; Ollama's
  log on 11500 shows it.
- Then the proxy's address: a turn says the key is missing. `k` and the key, and a turn is answered.
Every check's result is in the dict printed at the end."""
import http.client, http.server, json, os, pty, select, signal, socketserver, struct, subprocess, sys, tempfile, termios, threading, time, fcntl
import pyte

BIN, OUT = sys.argv[1], sys.argv[2]
os.makedirs(OUT, exist_ok=True)
HOST, PORT, PROXY = "172.17.0.1", 11500, 11501
MODEL = os.environ.get("MODEL", "gemma4:e2b")
r = {}

# The second server, in a memory-capped scope of its own.
olog = open(os.path.join(OUT, "ollama-11500.log"), "w")
env = dict(os.environ, OLLAMA_HOST=f"{HOST}:{PORT}", OLLAMA_MODELS="/usr/share/ollama/.ollama/models", OLLAMA_NOPRUNE="1", OLLAMA_IGPU_ENABLE="1", OLLAMA_DEBUG="1")
server = subprocess.Popen(["systemd-run", "--user", "--scope", "-p", "MemoryMax=10G", "-q", "ollama", "serve"], env=env, stdout=olog, stderr=subprocess.STDOUT, start_new_session=True)
for _ in range(60):
    try:
        http.client.HTTPConnection(HOST, PORT, timeout=1).request("GET", "/api/version")
        break
    except OSError:
        time.sleep(0.5)
r["second_server_up"] = json.loads(subprocess.run(["curl", "-s", f"http://{HOST}:{PORT}/api/tags"], capture_output=True, text=True).stdout or "{}").get("models") is not None

# The proxy that wants a key.
plog = []


class Proxy(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def relay(self, method):
        auth = self.headers.get("authorization")
        plog.append((method, self.path, auth == "Bearer secret"))
        body = self.rfile.read(int(self.headers.get("content-length", 0))) if method == "POST" else None
        if auth != "Bearer secret":
            out = b'{"error":"unauthorized"}'
            self.send_response(401)
            self.send_header("content-type", "application/json")
            self.send_header("content-length", str(len(out)))
            self.end_headers()
            self.wfile.write(out)
            return
        up = http.client.HTTPConnection(HOST, PORT, timeout=600)
        up.request(method, self.path, body=body, headers={"content-type": "application/json"})
        resp = up.getresponse()
        self.send_response(resp.status)
        self.send_header("content-type", resp.getheader("content-type", "application/json"))
        self.send_header("transfer-encoding", "chunked")
        self.end_headers()
        while True:
            chunk = resp.read1(65536)
            if not chunk:
                break
            self.wfile.write(b"%x\r\n%s\r\n" % (len(chunk), chunk))
            self.wfile.flush()
        self.wfile.write(b"0\r\n\r\n")

    def do_GET(self):
        self.relay("GET")

    def do_POST(self):
        self.relay("POST")

    def log_message(self, *a):
        pass


class Threaded(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True


proxy = Threaded((HOST, PROXY), Proxy)
threading.Thread(target=proxy.serve_forever, daemon=True).start()

# The window, on the Ollama row, in a home of its own.
root = tempfile.mkdtemp(prefix="mt-ollama-remote-")
home = tempfile.mkdtemp(prefix="mt-ollama-remote-home-")
subprocess.run(["git", "-C", root, "init", "-q", "-b", "main"], check=True)
os.makedirs(home + "/cfg/harness-multitool")
cfg = home + "/cfg/harness-multitool/config.toml"
open(cfg, "w").write(f'[session]\nprovider = "ollama"\nmodel = "{MODEL}"\n[session.providers.ollama]\nkind = "ollama"\nbase_url = "http://127.0.0.1:11434"\n[session.auth.ollama]\nnone = true\n')
wenv = dict(os.environ, HOME=home, MULTITOOL_HOME=home + "/.harness", XDG_DATA_HOME=home + "/data", XDG_CONFIG_HOME=home + "/cfg", TERM="xterm-256color", MULTITOOL_GRAPHICS="off")
for k in ("ANTHROPIC_API_KEY", "OLLAMA_API_KEY", "MULTITOOL_DAEMON_URL", "MULTITOOL_TELEGRAM_TOKEN"):
    wenv.pop(k, None)
pid, fd = pty.fork()
if pid == 0:
    os.chdir(root)
    os.execve(BIN, [BIN, "--new"], wenv)
COLS, ROWS = 160, 50
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))
screen = pyte.Screen(COLS, ROWS)
stream = pyte.ByteStream(screen)
seen, last = "", ""


def text():
    global last
    try:
        last = "\n".join(l.rstrip() for l in screen.display)
    except IndexError:
        pass
    return last


def pump(sec):
    global seen
    end = time.time() + sec
    while time.time() < end:
        rr, _, _ = select.select([fd], [], [], 0.1)
        if rr:
            try:
                stream.feed(os.read(fd, 65536))
            except OSError:
                return
            seen += text() + "\n"


def flat():
    return " ".join(seen.split())


def wait(word, sec):
    end = time.time() + sec
    while time.time() < end and word not in flat():
        pump(0.3)
    return word in flat()


def keys(*ks):
    for k in ks:
        os.write(fd, k if isinstance(k, bytes) else k.encode())
        pump(0.15)


def typed(s):
    for c in s:
        os.write(fd, c.encode())
        time.sleep(0.01)
    pump(0.2)


def shot(name):
    open(os.path.join(OUT, name), "w").write("\n".join(l for l in text().splitlines() if l.strip()))


DOWN, TAB, ENTER, ESC, BS = b"\x1b[B", b"\t", b"\r", b"\x1b", b"\x7f"


def to_server_line(old):
    """Opens Settings on the Provider page and puts the cursor on the Server line."""
    global seen
    typed("/settings\r")
    pump(1.0)
    keys(TAB)
    # The provider rows are the radio buttons: ( ● ) for the chosen one, (   ) for the rest.
    n = sum(1 for l in text().splitlines() if "( ● )" in l or "(   )" in l)
    for _ in range(n):
        keys(DOWN)
    seen = ""
    return n


def set_address(old, new):
    to_server_line(old)
    keys(ENTER)
    ok = f"[ {old}▏ ]" in text() or old in text()
    for _ in range(len(old) + 2):
        keys(BS)
    typed(new)
    keys(ENTER)
    pump(1.5)
    return ok


def close_settings():
    """Esc until the settings window is gone: a key or address entry takes one Esc of its own."""
    for _ in range(4):
        if "Select the model adapter" not in text():
            return True
        keys(ESC)
        pump(0.4)
    return "Select the model adapter" not in text()


def turn(prompt, word, sec):
    """A prompt in the composer, the settings closed first; true once `word` is in a new answer."""
    global seen
    assert close_settings(), "the settings did not close"
    seen = ""
    typed(prompt + "\r")
    return wait(word, sec)


pump(4)
for _ in range(60):
    if "Ask about the repo" in text():
        break
    pump(0.3)

r["window_on_ollama"] = "ADAPTER  ollama" in text()
# 1. The second server's address, typed on the Server line.
r["server_line_editable"] = set_address("http://127.0.0.1:11434", f"http://{HOST}:{PORT}")
shot("1-address-saved.txt")
r["address_saved_said"] = "The address is saved" in flat() or f"server is http://{HOST}:{PORT}" in flat()
profile = home + "/.harness/profiles/default/profile.toml"
r["config_has_base_url"] = f'base_url = "http://{HOST}:{PORT}"' in open(profile).read()
r["unencrypted_marked"] = "(unencrypted)" in flat()
keys(ESC)
pump(0.5)
before = open(os.path.join(OUT, "ollama-11500.log")).read().count("/api/chat")
before_chat = open(os.path.join(OUT, "ollama-11500.log")).read().count("/api/chat")
r["remote_turn_answered"] = turn("Answer with one word: hello", "ASSISTANT", 300)
pump(3)
shot("2-remote-turn.txt")
# The status line names the remote server (journal#2333).
r["status_names_host"] = any("ADAPTER  ollama@{HOST}:{PORT}".format(HOST=HOST, PORT=PORT) in l for l in text().splitlines())
log = open(os.path.join(OUT, "ollama-11500.log")).read()
r["second_server_got_the_chat"] = log.count("/api/chat") > before
ps = subprocess.run(["curl", "-s", f"http://{HOST}:{PORT}/api/ps"], capture_output=True, text=True).stdout
open(os.path.join(OUT, "ps-11500.json"), "w").write(ps)
r["model_loaded_there"] = MODEL in ps

# 2. The proxy that wants a key: refused and said so; with k and the key, answered.
set_address(f"http://{HOST}:{PORT}", f"http://{HOST}:{PROXY}")
keys(ESC)
pump(0.5)
r["no_key_said"] = turn("Answer with one word: again", "wants a key", 120)
shot("3-no-key.txt")
to_server_line(f"http://{HOST}:{PROXY}")
keys("k")
typed("secret")
keys(ENTER)
pump(1.5)
shot("4-key-saved.txt")
saved_cfg = open(profile).read()
r["key_saved"] = 'key = "secret"' in saved_cfg
r["key_never_shown"] = "secret" not in flat()
keys(ESC)
pump(0.5)
def answered():
    """The chats the second server answered whole: Ollama's access lines '| 200 | … POST "/api/chat"'."""
    return sum(1 for l in open(os.path.join(OUT, "ollama-11500.log")) if "| 200 |" in l and '"/api/chat"' in l)


done_before = answered()
turn("Answer with one word: thanks", "ASSISTANT", 300)
end = time.time() + 420
while time.time() < end and answered() <= done_before:
    pump(1)
pump(5)
r["keyed_turn_answered"] = answered() > done_before and any(ok and p.endswith("/api/chat") for _, p, ok in plog)
shot("5-keyed-turn.txt")
r["proxy_saw_refused_then_keyed"] = any(not ok for _, _, ok in plog) and any(ok and p.endswith("/api/chat") for _, p, ok in plog)
json.dump(plog, open(os.path.join(OUT, "proxy-log.json"), "w"), indent=1)

# Ends: the window, its daemon, the proxy and the second server.
for c in "/exit\r":
    os.write(fd, c.encode())
    time.sleep(0.02)
pump(2)
try:
    os.kill(pid, signal.SIGKILL)
except ProcessLookupError:
    pass
try:
    dp = json.load(open(home + "/data/harness-multitool/daemon/address.json")).get("pid")
    if dp:
        os.kill(int(dp), signal.SIGTERM)
except (OSError, ValueError):
    pass
proxy.shutdown()
os.killpg(server.pid, signal.SIGTERM)
server.wait(timeout=30)
time.sleep(1)
r["second_server_stopped"] = subprocess.run(["curl", "-s", "-m", "2", f"http://{HOST}:{PORT}/api/version"], capture_output=True).returncode != 0
subprocess.run(["rm", "-rf", root, home])
print(json.dumps(r, indent=1))
json.dump(r, open(os.path.join(OUT, "result.json"), "w"), indent=1)
sys.exit(0 if all(r.values()) else 1)
