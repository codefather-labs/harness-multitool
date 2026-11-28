#!/usr/bin/env python3
"""Debug, CON-206: the Dashboard button of a real TUI, with a daemon of its own.
  1. The session shows '▦ Dashboard' above '⚙ Settings'.
  2. A click on Dashboard runs the browser (MULTITOOL_BROWSER, a script that writes the address it
     got) with the project's dashboard address; the page answers 200, and its socket says hello
     with this project's folder.
  3. /dashboard does the same.
  4. With no display and no browser set (an ssh window), a click shows the address in a toast.
Needs pyte. Usage: tools/pty_dashboard.py <absolute path to multitool> [a directory for the proofs]"""
import sys, os; sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import pty_cleanup
import base64, fcntl, json, pty, re, select, shutil, signal, socket, struct, tempfile, termios, time, urllib.request
import pyte

B = sys.argv[1]
keep = sys.argv[2] if len(sys.argv) > 2 else tempfile.mkdtemp(prefix="mt-dash-proof")
os.makedirs(keep, exist_ok=True)
root = os.path.realpath(tempfile.mkdtemp(prefix="mt-dash-root")); home = tempfile.mkdtemp(prefix="mt-dash-home")
os.makedirs(home + "/cfg/harness-multitool")
opened = home + "/opened"; browser = home + "/browser"
open(browser, "w").write(f"#!/bin/sh\necho \"$1\" >> {opened}\n")
os.chmod(browser, 0o755)
open(home + "/cfg/harness-multitool/config.toml", "w").write('[session]\nprovider = "ollama"\nmodel = "none"\n\n[session.providers.ollama]\nkind = "ollama"\nbase_url = "http://127.0.0.1:9"\n\n[session.auth.ollama]\nnone = true\n\n[behaviour]\non_exit = "stop"\n')
results = {}
lines = []
def say(s):
    print(s); lines.append(s)

def run(env_extra, drop):
    env = dict(os.environ, XDG_CONFIG_HOME=home + "/cfg", MULTITOOL_HOME=home + "/mt-home", XDG_DATA_HOME=home + "/data", TERM="xterm-256color", MULTITOOL_GRAPHICS="off", **env_extra)
    for k in drop:
        env.pop(k, None)
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(root); os.environ.clear(); os.environ.update(env); os.execv(B, [B, "--new"])
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))
    screen = pyte.Screen(120, 40); stream = pyte.ByteStream(screen)
    def pump(sec):
        end = time.time() + sec
        while time.time() < end:
            r, _, _ = select.select([fd], [], [], 0.05)
            if r:
                try: stream.feed(os.read(fd, 65536))
                except OSError: return
    def text(): return "\n".join(l.rstrip() for l in screen.display)
    def until(cond, sec):
        end = time.time() + sec
        while time.time() < end and not cond(): pump(0.3)
        return cond()
    def click(word):
        for y, line in enumerate(screen.display):
            x = line.find(word)
            if x >= 0:
                os.write(fd, f"\x1b[<0;{x + 2};{y + 1}M".encode()); time.sleep(0.05)
                os.write(fd, f"\x1b[<0;{x + 2};{y + 1}m".encode())
                return True
        return False
    until(lambda: "Enter send" in text(), 40)
    return pid, fd, pump, text, until, click

def hello(url):
    m = re.match(r"http://127\.0\.0\.1:(\d+)(/dashboard/project/[0-9a-f]{16})\?token=(.+)", url)
    port, path, token = int(m.group(1)), m.group(2), m.group(3)
    s = socket.create_connection(("127.0.0.1", port), timeout=10)
    s.sendall(f"GET {path}/ws?token={token} HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {base64.b64encode(os.urandom(16)).decode()}\r\nSec-WebSocket-Version: 13\r\n\r\n".encode())
    head = b""
    while not head.endswith(b"\r\n\r\n"): head += s.recv(1)
    h = s.recv(2); n = h[1] & 0x7f
    if n == 126: n = struct.unpack(">H", s.recv(2))[0]
    elif n == 127: n = struct.unpack(">Q", s.recv(8))[0]
    data = b""
    while len(data) < n: data += s.recv(n - len(data))
    s.close()
    return head.split(b"\r\n")[0].decode(), json.loads(data)

# 1-3: with a browser.
pid, fd, pump, text, until, click = run({"MULTITOOL_BROWSER": browser}, [])
screen = text()
open(os.path.join(keep, "screen-buttons.txt"), "w").write(screen)
rows = screen.splitlines()
d = next((i for i, l in enumerate(rows) if "Dashboard" in l), None); s_ = next((i for i, l in enumerate(rows) if "Settings" in l), None)
results["dashboard_above_settings"] = d is not None and s_ is not None and d < s_
say(f"buttons: Dashboard row {d}, Settings row {s_}")
click("Dashboard")
results["click_opened"] = bool(until(lambda: os.path.exists(opened) and open(opened).read().strip(), 10))
url = open(opened).read().split()[0] if results["click_opened"] else ""
say("opened: " + re.sub(r"token=[^&\s]+", "token=…", url))
results["no_folder_in_address"] = os.path.basename(root) not in url
if url:
    page = urllib.request.urlopen(url, timeout=10)
    body = page.read().decode()
    results["page_200"] = page.status == 200 and "Mind maps" in body
    status, msg = hello(url)
    say(f"socket: {status}, hello {msg}")
    results["socket_hello_this_project"] = status.endswith("101 Switching Protocols") and msg.get("t") == "hello" and msg["project"]["root"] == root
pump(1)
results["toast_says_opened"] = "Opened the project's dashboard" in text()
open(os.path.join(keep, "screen-after-click.txt"), "w").write(text())
for c in "/dashboard": os.write(fd, c.encode()); time.sleep(0.01)
os.write(fd, b"\r")
results["command_opened"] = until(lambda: len(open(opened).read().split()) >= 2, 10)
os.kill(pid, signal.SIGTERM); time.sleep(1)

# 4: no display, no browser: the address in a toast.
pid, fd, pump, text, until, click = run({}, ["DISPLAY", "WAYLAND_DISPLAY", "MULTITOOL_BROWSER"])
click("Dashboard")
results["no_browser_address_shown"] = until(lambda: "/dashboard/project/" in text() and "No browser here" in text(), 10)
open(os.path.join(keep, "screen-no-browser.txt"), "w").write(re.sub(r"token=[0-9a-f-]+", "token=…", text()))
os.kill(pid, signal.SIGTERM); time.sleep(1)
# The daemon of this test.
try:
    dp = json.load(open(home + "/data/harness-multitool/daemon/address.json"))["pid"]
    os.kill(dp, signal.SIGTERM)
except Exception: pass
time.sleep(1)
shutil.rmtree(root, ignore_errors=True); shutil.rmtree(home, ignore_errors=True)
say("RESULTS: " + json.dumps(results))
open(os.path.join(keep, "steps.txt"), "w").write("\n".join(lines) + "\n")
print("ALL PASSED" if results and all(results.values()) else "FAILED")
