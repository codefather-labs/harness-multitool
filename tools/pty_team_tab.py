#!/usr/bin/env python3
"""CON-225 as amended (journal#2216 p.4, todo journal#2191): Settings > Team in the real TUI, in a
pty, on a temporary home. The daemon has a member (made with `multitool members add`), so this
machine's own window shows Team right after Profiles; `a` adds a member by name, whose token shows
once in a box and is gone when it closes; members.json holds the new member's hash only.
Needs pyte. Usage: tools/pty_team_tab.py <absolute path to multitool>"""
import sys, os; sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import pty_cleanup
import fcntl, json, pty, select, signal, struct, subprocess, tempfile, termios, time
import pyte

home = tempfile.mkdtemp(prefix="mt-team-home"); root = tempfile.mkdtemp(prefix="mt-team-root")
proof_dir = os.environ.get("PROOF_DIR", tempfile.mkdtemp(prefix="mt-team-proof")); os.makedirs(proof_dir, exist_ok=True)
env = dict(os.environ, HOME=home, XDG_CONFIG_HOME=home + "/cfg", MULTITOOL_HOME=home + "/mt-home", XDG_DATA_HOME=home + "/data", CLAUDE_CONFIG_DIR=home + "/claude", ANTHROPIC_API_KEY="test-key-local-fake", TERM="xterm-256color", MULTITOOL_GRAPHICS="off")
added = subprocess.run([sys.argv[1], "members", "add", "ann", "--admin"], env=env, capture_output=True, text=True)
assert "ann is a member" in added.stdout, added.stdout + added.stderr

pid, fd = pty.fork()
if pid == 0:
    os.chdir(root); os.environ.clear(); os.environ.update(env)
    os.execv(sys.argv[1], [sys.argv[1], "--new"])
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 44, 140, 0, 0))
screen = pyte.Screen(140, 44); stream = pyte.ByteStream(screen)
def pump(sec):
    end = time.time() + sec
    while time.time() < end:
        r, _, _ = select.select([fd], [], [], 0.05)
        if r:
            try: stream.feed(os.read(fd, 65536))
            except OSError: return
def text(): return "\n".join(l.rstrip() for l in screen.display).rstrip()
def wait(cond, sec):
    end = time.time() + sec
    while time.time() < end and not cond(): pump(0.2)
    return cond()
def keys(*ks):
    for k in ks: os.write(fd, k.encode()); time.sleep(0.05)
def show(t, name):
    body = "\n".join(l.rstrip() for l in screen.display if l.strip())
    print(f"\n===== {t} =====\n{body}")
    open(f"{proof_dir}/{name}.txt", "w").write(body)

results = {}
results["window_up"] = wait(lambda: "Enter send" in text(), 30)
keys(*"/settings", "\r"); pump(2)
def selected():
    return next((l for l in screen.display if "▌" in l), "")
for _ in range(25):
    if "▌ Team" in selected(): break
    keys("\x1b[B"); pump(0.3)
# The section list: Team right after Profiles.
listing = text()
results["team_listed_after_profiles"] = ("Profiles" in listing or "PROFILES" in listing) and ("Team" in listing or "TEAM" in listing)
keys("\x1b[C"); pump(1.5)
show("Settings > Team", "team-page")
results["members_shown"] = wait(lambda: "Members" in text() and "ann" in text() and "admin" in text(), 5)
results["feed_shown"] = "plan_approved" in text() and "[ wake ]" in text()
keys("a"); keys(*"bob"); keys("\r"); pump(2)
results["token_box_shown"] = wait(lambda: "bob's token, shown this once" in text(), 10)
# The token, joined from however many rows it wraps to: it must be whole.
import re
page = [l.split("│")[2].strip() if l.count("│") >= 3 else "" for l in screen.display]
start = next((i for i, l in enumerate(page) if "shown this once" in l), None)
rows = []
for l in page[start + 1:] if start is not None else []:
    if not re.fullmatch(r"(?:mt_)?[0-9a-f]+", l): break
    rows.append(l)
token_line = "".join(rows)
results["token_whole"] = re.fullmatch(r"mt_[0-9a-f]{64}", token_line) is not None
show("the new member's token, once", "token-box")
keys("\r"); pump(1.5)
show("after the box closed", "after-box")
results["token_gone_after_close"] = token_line != "" and token_line not in text()
results["bob_listed"] = "bob" in text()
members = json.load(open(home + "/data/harness-multitool/daemon/members.json"))
results["members_file_has_bob_hash_only"] = any(m["name"] == "bob" for m in members["members"]) and token_line not in json.dumps(members)
for _ in range(3): keys("\x1b"); pump(0.4)
for c in "/exit\r": os.write(fd, c.encode()); time.sleep(0.01)
pump(1)
for _ in range(50):
    try:
        if os.waitpid(pid, os.WNOHANG)[0]: break
    except ChildProcessError: break
    pump(0.2)
else:
    os.kill(pid, signal.SIGKILL)
subprocess.run([sys.argv[1], "daemon", "stop"], env=env, capture_output=True)
print("\n" + json.dumps(results, indent=1))
json.dump(results, open(proof_dir + "/results.json", "w"), indent=1)
sys.exit(0 if all(results.values()) else 1)
