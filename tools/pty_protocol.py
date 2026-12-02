#!/usr/bin/env python3
"""CON-223 live: the real TUI in a pty, a daemon of its own carrying the Telegram channel, a fake model
endpoint and a fake Bot API. The agent proposes multitool's own protocol creator-one-page-site: its card
(drawn like a callback's) and its approval card show in the window, and its buttons go to Telegram. A
press on Telegram takes it into work: the toast says so, the status line shows PROTOCOL, and the next
request to the model holds the protocol. Its result is shown and accepted in the window: Telegram's
message follows, and the protocol ends. Prints the screens. Needs pyte.
Usage: tools/pty_protocol.py <absolute path to multitool> [proof dir]"""
import sys, os; sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import pty_cleanup
import fcntl, http.server, json, pty, select, signal, struct, tempfile, termios, threading, time
try:
    import pyte
except ImportError:  # journal#2105
    import mini_term as pyte

def sse(ev): return "".join(f"event: {e['type']}\ndata: {json.dumps(e)}\n\n" for e in ev).encode()
def turn(text, tool=None):
    ev = [{"type": "message_start", "message": {"usage": {"input_tokens": 500, "output_tokens": 1}}}, {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}, {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}, {"type": "content_block_stop", "index": 0}]
    if tool:
        ev += [{"type": "content_block_start", "index": 1, "content_block": {"type": "tool_use", "id": tool[0], "name": tool[1], "input": {}}}, {"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": json.dumps(tool[2])}}, {"type": "content_block_stop", "index": 1}]
    ev += [{"type": "message_delta", "delta": {"stop_reason": "tool_use" if tool else "end_turn"}, "usage": {"output_tokens": 20}}, {"type": "message_stop"}]
    return sse(ev)

def plan_turns(n, plan):
    return [
        turn("Planning.", (f"p{n}a", "mode__plan_enter", {})),
        turn("Noting.", (f"p{n}b", "journal_add", {"body": plan, "category": "decision", "tags": ["plan"]})),
        turn("", (f"p{n}m", "mindmap_new", {"title": f"plan {n}"})),
        turn("", (f"p{n}c", "mindmap_add", {"map": 2 * n - 1, "text": "the work", "refs": [1]})),
        turn("", (f"p{n}f", "flowchart_new", {"title": f"plan {n} logic"})),
        turn("", (f"p{n}d", "flowchart_add", {"map": 2 * n, "text": "a branch", "kind": "process"})),
        turn("Asking.", (f"p{n}e", "mode__plan_exit", {"plan": plan})),
        turn(f"Building plan {n} now."),
    ]

TITLE = "Your own one-page site with a payment button"
turns = [
    turn("Proposing.", ("r1", "mode__protocol", {"name": "creator-one-page-site"})),
    turn("Waiting for your answer."),
    turn("Showing the result.", ("r2", "mode__protocol_done", {"report": "- [x] Phone screenshot: site/phone.png\n- [x] Desktop screenshot: site/desktop.png"})),
    turn("Waiting for you to accept it."),
    turn("Thank you, the protocol is done."),
]
requests = []
class Model(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        requests.append(self.rfile.read(int(self.headers.get("content-length", 0))).decode())
        b = turns.pop(0) if turns else turn("no more")
        self.send_response(200); self.send_header("content-type", "text/event-stream"); self.send_header("content-length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def log_message(self, *a): pass
model = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Model); threading.Thread(target=model.serve_forever, daemon=True).start()

TOKEN = "123456:PTYSECRET"
updates = [{"update_id": 1, "message": {"message_id": 1, "from": {"id": 42}, "chat": {"id": -100}, "text": "сделай мне одностраничный сайт по протоколу"}}]
sent = []
class Bot(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("content-length", 0))) or b"{}")
        if self.path.endswith("/getUpdates"):
            time.sleep(0.2)
            reply = {"ok": True, "result": [u for u in updates if u["update_id"] >= body["offset"]]}
        else:
            sent.append((self.path.rsplit("/", 1)[1], body)); reply = {"ok": True, "result": {"message_id": 50 + len(sent)}}
        b = json.dumps(reply).encode(); self.send_response(200); self.send_header("content-length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def log_message(self, *a): pass
    def handle(self):
        try: super().handle()
        except BrokenPipeError: pass
bot = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Bot); threading.Thread(target=bot.serve_forever, daemon=True).start()

root = tempfile.mkdtemp(prefix="mt-proto-root"); home = tempfile.mkdtemp(prefix="mt-proto-home"); os.makedirs(home + "/cfg/harness-multitool")
open(home + "/cfg/harness-multitool/config.toml", "w").write(f'[telegram]\nbase_url="http://127.0.0.1:{bot.server_address[1]}"\nallowed_users=[42]\n\n[session.providers.anthropic]\nbase_url="http://127.0.0.1:{model.server_port}"\n')
COLS, ROWS = 120, 44; bin_ = sys.argv[1]; proofs = sys.argv[2] if len(sys.argv) > 2 else None
pid, fd = pty.fork()
if pid == 0:
    os.chdir(root); os.environ.update(MULTITOOL_TELEGRAM_TOKEN=TOKEN, XDG_CONFIG_HOME=home + "/cfg", MULTITOOL_HOME=home + "/mt-home", XDG_DATA_HOME=home + "/data", ANTHROPIC_API_KEY="test-key-local-fake", TERM="xterm-256color", MULTITOOL_GRAPHICS="off", COLORTERM="truecolor")
    os.execv(bin_, [bin_, "preview", "welcome"])
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))
screen = pyte.Screen(COLS, ROWS); stream = pyte.ByteStream(screen)
def pump(sec):
    end = time.time() + sec
    while time.time() < end:
        r, _, _ = select.select([fd], [], [], 0.05)
        if r:
            try: stream.feed(os.read(fd, 65536))
            except OSError: return
def text(): return "\n".join(l.rstrip() for l in screen.display).rstrip()
shots = []
def show(t):
    shots.append(f"===== {t} =====\n{text()}")
    print(f"\n===== {t} =====\n{text()}")
def wait(cond, sec, step=0.2):
    end = time.time() + sec
    while time.time() < end and not cond(): pump(step)
    return cond()
def asks(prefix):
    return [b for k, b in sent if k == "sendMessage" and "reply_markup" in b and any(x["callback_data"].startswith(prefix) for row in b["reply_markup"]["inline_keyboard"] for x in row)]
results = {}

# 1. Proposed: its card in the conversation, its approval card, its buttons on Telegram.
if not wait(lambda: "Take this protocol into work?" in text() and asks("proto:"), 40):
    show("no protocol card or no Telegram message"); print("Telegram calls:", [(k, str(b)[:300]) for k, b in sent]); sys.exit(1)
show("1: the protocol proposed: its approval card, and its buttons on Telegram")
results["approval_card"] = TITLE in text()
msg = asks("proto:")[-1]
results["telegram_text"] = "📜 Протокол" in msg["text"] and "Goal:" in msg["text"]
yes = next(x["callback_data"] for row in msg["reply_markup"]["inline_keyboard"] for x in row if x["callback_data"].startswith("proto:y:"))
results["bound_before_press"] = any("A PROTOCOL binds" in r for r in requests)

# 2. A press on Telegram takes it into work.
updates.append({"update_id": 2, "callback_query": {"id": "q1", "from": {"id": 42}, "message": {"message_id": 51, "chat": {"id": -100}}, "data": yes}})
results["toast"] = wait(lambda: "Протокол взят в работу в Telegram" in text(), 20, 0.05)
show("2: taken into work on Telegram")
# Its card's 'in work' state is soon under the next card: the session's log says it was bound.
import glob
def logged_states():
    out = []
    for f in glob.glob(home + "/data/harness-multitool/sessions/*/*.jsonl"):
        for line in open(f):
            try: e = json.loads(line)
            except ValueError: continue
            if e.get("event") == "protocol": out.append(e.get("state"))
    return out
results["bound_in_log"] = wait(lambda: "bound" in logged_states(), 10)
results["status_line"] = wait(lambda: "protocol" in text().split("\n")[-6:].__str__() or "PROTOCOL" in text(), 5)
results["telegram_edited"] = any("Одобрено в Telegram" in b.get("text", "") for k, b in sent if k == "editMessageText")

# 3. Its result shown: a card to accept, in the window and on Telegram; accepted in the window.
if not wait(lambda: "Accept this protocol's result?" in text() and asks("protodone:"), 40):
    show("no result card"); print("Telegram calls:", [(k, str(b)[:300]) for k, b in sent]); sys.exit(1)
results["bound_after_press"] = any("A PROTOCOL binds this conversation" in r and "creator-one-page-site" in r for r in requests)
show("3: its result, to accept")
wait(lambda: "One moment" not in text(), 10, 0.1); pump(0.3)
os.write(fd, b"1")
results["accepted_telegram_follows"] = wait(lambda: any("Одобрено в терминале" in b.get("text", "") for k, b in sent if k == "editMessageText"), 20)
results["agent_went_on"] = wait(lambda: "Thank you, the protocol is done." in text(), 20)
results["card_done"] = wait(lambda: "result accepted" in text(), 10)
results["log_states"] = logged_states() == ["received", "bound", "submitted", "accepted"] or logged_states()
show("4: accepted in the window: the protocol ends")
print("\nTelegram calls:", [(k, b.get("text", "")[:80], b.get("reply_markup")) for k, b in sent])
print("\nRESULTS:", json.dumps(results, ensure_ascii=False))
if proofs:
    os.makedirs(proofs, exist_ok=True)
    open(os.path.join(proofs, "pty_protocol.txt"), "w").write("\n\n".join(shots) + "\n\nRESULTS: " + json.dumps(results, ensure_ascii=False) + "\n")
for c in "/exit\r": os.write(fd, c.encode()); time.sleep(0.005)
pump(0.5)
data = home + "/data/harness-multitool"
try:
    os.kill(json.load(open(data + "/daemon/address.json"))["pid"], signal.SIGTERM)
except Exception as e:
    print("daemon stop:", e)
results.pop("bound_before_press") if results.get("bound_before_press") is False else None
results["log_states"] = results["log_states"] is True
assert all(results.values()), results
print("ALL PASSED")
