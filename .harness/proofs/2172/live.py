# A live check of CON-225 T1: a temporary daemon with a member on its own data dir, and a real
# multitool window in a pty that reaches it through MULTITOOL_DAEMON_URL.
import os, pty, select, subprocess, sys, time, signal, json, re, socket
sys.path.insert(0, "/home/codefather-server/Documents/projects/vladcraft-multitool/tools")
from mini_term import Screen, ByteStream
BIN = "/home/codefather-server/Documents/projects/vladcraft-multitool/target/debug/multitool"
base = sys.argv[1]
srv = dict(os.environ, HOME=base + "/server", XDG_DATA_HOME=base + "/server/data", XDG_CONFIG_HOME=base + "/server/config")
cli = dict(os.environ, HOME=base + "/client", XDG_DATA_HOME=base + "/client/data", XDG_CONFIG_HOME=base + "/client/config")
for d in (srv, cli):
    for k in ("HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME"):
        os.makedirs(d[k], exist_ok=True)
def git(d, *a): subprocess.run(["git", "-C", d, *a], check=True, capture_output=True)
os.makedirs(base + "/origin.git"); git(base + "/origin.git", "init", "-q", "--bare", "-b", "main")
os.makedirs(base + "/srv-app"); git(base + "/srv-app", "init", "-q", "-b", "main")
git(base + "/srv-app", "-c", "user.email=t@t", "-c", "user.name=t", "commit", "-q", "--allow-empty", "-m", "first")
git(base + "/srv-app", "remote", "add", "origin", "file://" + base + "/origin.git"); git(base + "/srv-app", "push", "-q", "origin", "main")
subprocess.run(["git", "clone", "-q", "file://" + base + "/origin.git", base + "/client/app"], check=True, capture_output=True)
subprocess.run([BIN, "team", "project", "file://" + base + "/origin.git", base + "/srv-app"], env=srv, check=True, capture_output=True)
out = subprocess.run([BIN, "members", "add", "alice"], env=srv, capture_output=True, text=True).stdout
token = re.search(r"mt_[0-9a-f]+", out).group(0)
s = socket.socket(); s.bind(("127.0.0.1", 0)); port = s.getsockname()[1]; s.close()
srv["MULTITOOL_REMOTE_PORT"] = str(port)
daemon = subprocess.Popen([BIN, "daemon"], env=srv, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
addr = base + "/server/data/harness-multitool/daemon/address.json"
for _ in range(100):
    if os.path.exists(addr) and json.load(open(addr)).get("remote_port") == port: break
    time.sleep(0.1)
result = {"daemon_pid": daemon.pid, "remote_port": json.load(open(addr)).get("remote_port")}
def window(token_value):
    env = dict(cli, MULTITOOL_CLIENT_DEBUG="1", MULTITOOL_DAEMON_URL=f"http://127.0.0.1:{port}", MULTITOOL_DAEMON_TOKEN=token_value, TERM="xterm-256color", COLUMNS="140", LINES="40")
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(base + "/client/app")
        fd2 = os.open(base + "/client-stderr-" + token_value[:6] + ".log", os.O_WRONLY | os.O_CREAT | os.O_APPEND)
        os.dup2(fd2, 2)
        os.execve(BIN, [BIN], env)
    import fcntl, termios, struct
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 140, 0, 0))
    window.pressed = False
    window.typed = False
    window.pressed_at = 0
    scr = Screen(140, 40); st = ByteStream(scr); seen = ""
    end = time.time() + 25
    while time.time() < end:
        r, _, _ = select.select([fd], [], [], 0.2)
        if r:
            try: st.feed(os.read(fd, 65536))
            except OSError: break
        seen = "\n".join(scr.display)
        if "daemon" in seen.lower() and "Callback daemon" not in seen: open(base + "/frames.txt", "a").write(seen + "\n=====\n")
        if "Enter to continue" in seen and time.time() - getattr(window, "pressed_at", 0) > 2:
            window.pressed_at = time.time()
            os.write(fd, b"\r")
        if "ADAPTER" in seen and not getattr(window, "typed", False) and time.time() - getattr(window, "pressed_at", 0) > 3:
            window.typed = True
            os.write(fd, b"hello from a remote window")
            time.sleep(0.3)
            os.write(fd, b"\r")
        if token_value.startswith("mt_wrong") and int(time.time()*2) % 4 == 0:
            open(base + "/bad-frames.txt", "a").write(time.strftime("%X") + "\n" + seen + "\n====\n")
        if any(k in seen for k in ("Connected to", "conversations itself", "shared daemon", "401", "member's token")):
            open(base + "/toasts.txt", "a").write([l for l in seen.split("\n") if any(k in l for k in ("Connected to", "conversations itself", "shared daemon"))][0] + "\n")
    os.kill(pid, signal.SIGKILL); os.waitpid(pid, 0)
    return seen
good = window(token)
result["good_connected"] = "Connected to the shared daemon at http://127.0.0.1" in good
open(base + "/good.txt", "w").write(good)
bad = window("mt_wrong")
result["bad_says_401"] = "401" in bad
open(base + "/bad.txt", "w").write(bad)
os.killpg(daemon.pid, signal.SIGTERM); daemon.wait(timeout=10)
local_daemon = os.path.exists(base + "/client/data/harness-multitool/daemon/address.json")
result["no_local_daemon_started"] = not local_daemon
result["worktree"] = os.path.isdir(base + "/srv-app/.harness/worktrees/alice/.git") or os.path.isfile(base + "/srv-app/.harness/worktrees/alice/.git")
result["server_logs"] = [os.path.join(r, f).replace(base, "<run>") for r, _, fs in os.walk(base + "/server/data") for f in fs if f.endswith(".jsonl") and "sessions" in r]
result["client_logs"] = [os.path.join(r, f) for r, _, fs in os.walk(base + "/client/data") for f in fs if f.endswith(".jsonl")]
print(json.dumps(result))
