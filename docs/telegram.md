# Telegram

The daemon carries a Telegram channel of its own: you write to your agents from the phone, they answer there with text, pictures and files, and you approve their plans and control the harness with buttons.

## What it is

Telegram is the harness daemon's own channel, in `crates/daemon/src/telegram.rs`, independent of any other program (CON-156). One bot serves every session of the machine, whatever profile its window runs on (CON-87, CON-124).

Each chat, or each forum topic of a group, is bound to one session. A message from an allowed user reaches that session's agent as the user's own words, and the agent answers into the same chat or topic.

## How it works

### Who can reach an agent

Only users listed in `allowed_users` are delivered (CON-52):

- anyone else is dropped and counted, and their text is never logged or stored;
- an empty list delivers nothing;
- the list changes only in the configuration, never through the channel;
- `/id` answers anyone with their own user id and nothing else, so you can learn yours before you are allowed.

The bot token is the harness's own. It appears in no log, status or error, and the settings page never shows a saved token (CON-52, CON-87).

### How a message reaches an agent

A message from Telegram reaches the agent as `[telegram_message]: <text>` (CON-158). In the window it shows as a Telegram card.

The agent treats it as a message typed in its window: it counts as the user's words, for example for approving a plan. Callbacks and other agents' messages stay data; tool permission prompts also appear in Telegram with inline buttons (CON-163 amended).

- **Voice notes** are transcribed on this machine by the engine chosen in Settings > Speech to text (whisper or parakeet), and arrive as `[telegram_voice_message]: <text>` (CON-89). A note of any length is heard whole: Whisper hears 30 s at a time, so a longer recording is cut at its quiet moments into pieces of at most 28 s, all of them read in one run of the engine and their words joined (journal#1733). With no engine set up, you are told in the window and in the chat; the agent is not.
- **Pictures, videos, audio and files** (`photo`, `video`, `video_note`, `animation`, `audio`, `document`) are fetched by the daemon and saved to `<data dir>/telegram/files/` (readable only by you, removed after 30 days). On Telegram's cloud server a bot can fetch files of at most 20 MB; with a local Bot API server there is no limit (below, CON-207). The agent gets the caption with an `attached: <path> (<type>, <size>)` line per file, for its file tools (CON-160).

A message for a session that is not open waits for it and goes by itself when it opens, marked `(sent <local time>, held until now)`. A message that waited more than 24 hours is dropped and said, never delivered as new (CON-168).

### How an agent answers

The agent answers with `telegram_send`, which asks your permission first, naming the files (CON-52, CON-159):

- `text`, and `files`: up to 10 paths;
- .png, .jpg, .jpeg and .webp up to 10 MB go as photos, anything else as documents up to 50 MB;
- the text is the first file's caption when it fits 1024 characters, else its own message first;
- text over 4096 characters is split;
- a missing file, a folder, a file over 50 MB or more than 10 files is refused before anything is sent.

A delegate (Claude Code, Codex) gets `telegram_send` over the harness's MCP server, as `mcp__harness__telegram_send` ([tools.md](tools.md)).

### Plan approval

A plan waiting for approval is asked in two places at once, for a delegate and the harness's own loop alike (CON-161, CON-163, journal#1240):

- a card in the window, with approve, always for this session, and reject;
- the plan in the session's chat, with ✅ approve, ✅ Always (per-session auto-approval), and ✏️ change buttons.

The first answer decides, and the other place follows. Answered in the window, the Telegram message loses its buttons and says where it was decided. Answered on Telegram, the window's card is withdrawn and a toast says so. Choosing **Always** (in either the window or Telegram) approves this plan and auto-approves subsequent plans for that session (while still running all CON-117 / flowchart checks), posting a notice on Telegram with a `🔄 Сбросить Always` button; `/plans` lists active sessions and `/plans off` disables it. A press from someone not allowed does nothing.

### Tool permission prompts

Tool permission requests on own-loop adapters (Ollama, Local, OpenAI, Anthropic, ChatGPT) and user-tab delegates are also forwarded to the session's bound Telegram chat/topic with three inline buttons (`✅ Разрешить`, `🔓 Всегда`, `✖️ Отклонить`, callback `perm:y/a/n:<session>`, CON-163 amended, journal#3064). Whichever side answers first wins: answering in Telegram withdraws the TUI/Ultimatool card via `ask_withdrawn`, and answering in the terminal edits the Telegram message to clear its buttons.

## Using it

### Setup

1. Create a bot of its own for the harness. Another program polling the same bot competes for its messages, and the daemon's Telegram status names that as its error (CON-156).
2. Give the token in `MULTITOOL_TELEGRAM_TOKEN` (it wins over the file), or on Settings > Telegram.
3. Send `/id` to the bot, and put your user id in `[telegram] allowed_users`, on Settings > Telegram.
4. Saving the page restarts the channel at once (CON-87).

Telegram's settings live in `~/.harness/shared.toml`, the same for every profile ([ADR 0026](decisions/0026-profiles.md)). With no token, nothing polls.

```toml
[telegram]
allowed_users = [123456789]
terminal = "gnome-terminal --"  # optional: the command /open and /new put multitool after
```

### Commands

| Command | Does |
|---|---|
| `/start`, `/agents` | list the open sessions, with a button each (CON-87) |
| `/switch <number or words>` | bind this chat or topic to a session |
| `/unbind` | unbind this chat or topic from its session |
| `/whoami` | say which session this chat is bound to |
| `/nick <name>` | name the bound session's agent (CON-88) |
| `/id` | your own user id; answers anyone |
| `/open` | every conversation the daemon has hosted, by project, newest first: an open one is switched to, a closed one opens in a new terminal window in its project (CON-167) |
| `/new` | a new session in a chosen project |
| `/reload` | reload every open window |
| `/restart` | restart the daemon through its service, after a ✅; it ends the runs going on |
| `/service` | bring back the Service button |
| `/dashboard` | the project's dashboard here, through its tunnel (CON-215) |
| `/miniapp <short name>` | the Direct Link Mini App made in @BotFather for the dashboard, for a group or a topic |

These commands reach no agent. An unknown command goes to the bound session like a message. `/open`, `/new`, `/reload` and `/restart` say in the chat when they are done.

A message with no binding goes to the only open session, and says so. With several open, it is held, and you get buttons to choose; at most 20 are held per chat, never dropped in silence (CON-87).

### The Service button

A `🛠 Service` button stays at the bottom of each chat (CON-169). It reaches no agent, and opens these controls as buttons: 📊 Dashboard, Open, New, Reload windows, Restart daemon, Sessions, Which session and Exit.

**📊 Dashboard (CON-215)** opens the bound session's project dashboard inside Telegram, through the tunnel the agent opened for it (`dashboard_tunnel_open`). With no tunnel it offers three buttons: 🌐 Through the site (the daemon opens it at once and answers with the dashboard), 🔌 My own ngrok (the choice goes to the chat's agent, which asks for the ngrok token and domain) and ✖ Cancel. In the private chat with the bot it is a button that opens the dashboard at once. In a group or a topic Telegram allows such a button only as the bot's Direct Link Mini App: made once in @BotFather (`/newapp`, its URL `https://harness-multitool.dev/tg` for a site tunnel, or the project's ngrok address), then named to the bot with `/miniapp <short name>` (or `/miniapp` and then the name as the next message). With the steps the bot sends the picture BotFather asks for: the site's logo at 640×360, ready to forward (`crates/daemon/assets/miniapp-640x360.png`, made by `tools/miniapp/`). Only the user's own Telegram account opens it: the daemon checks the launch data Telegram signs with the bot's token.

**Exit** (CON-192) closes a multitool window from the phone, as `/exit` in the window does. It lists the open windows, each with its agents and project. A pick asks how:
- ⛔ close at once: every run stops, the delegate's process ends, and the window quits;
- ⏳ let it finish: the run goes on to its end in the daemon, and the window quits now;
- ✖ cancel.

The chat is told when the window has gone (`✅ Окно закрыто`), or that it has not after 30 s. `/exit` typed in the chat does the same.

### Status

`multitool daemon --status` shows the channel's counters, and the harness says how the channel stands: off with no token, on with the chats bound and the messages waiting, or on with its last error. The token is never shown.

## Limits and status

- **Built:** the channel, allowed users, bindings by chat and topic, text, voice notes, pictures and files both ways, plan approval buttons, the commands above, the Service button, held messages.

- `/open` and `/new` open a terminal window on Linux only for now: `[telegram] terminal`, else xdg-terminal-exec, ptyxis, gnome-terminal or x-terminal-emulator (CON-167).

- A permission prompt is answered in the window, not on Telegram (CON-158).

- One bot for the daemon: one bot per profile was rejected ([ADR 0026](decisions/0026-profiles.md)).

- **The journal in Telegram is planned, not built.** The design is a `Журнал` button in a conversation's own chat that opens a Telegram Mini App, a read-only web view of that project's journal, maps and flowcharts (journal#1234). A Mini App needs an HTTPS address the phone can reach, and the daemon serves `127.0.0.1` only, so it would go through a tunnel (journal#1237). CON-167 says `/journal` follows when its interface is chosen.

## Specs and decisions

- [Constraints](spec/constraints.md): CON-52, CON-87, CON-88, CON-89, CON-124, CON-156, CON-158, CON-159, CON-160, CON-161, CON-163, CON-167, CON-168, CON-169, CON-238, CON-239, CON-240, CON-241.
- [ADR 0026](decisions/0026-profiles.md): Telegram and voice are shared by every profile.
- [Terminal UI: Telegram](tui.md#telegram), and [The daemon](daemon.md), which carries the channel.
- [Tools and modes](tools.md): `telegram_send`.

## Big files: a local Bot API server

Telegram's cloud Bot API lets a bot fetch files of at most 20 MB and send files of at most 50 MB, whatever people can send each other. Telegram's own Bot API server, run on this machine in its local mode, has no download limit and takes uploads up to 2000 MB (CON-207).

1. `multitool telegram server build` builds it from the official source (github.com/tdlib/telegram-bot-api) into `<data dir>/telegram-bot-api`. It needs cmake, a C++17 compiler, gperf and the OpenSSL and zlib headers; on Linux, if native build deps are missing and `docker` is available, it automatically falls back to pulling `aiogram/telegram-bot-api:latest` and installing a host-network wrapper with env-only credentials.
2. Get an api_id and api_hash for your Telegram account at https://my.telegram.org (API development tools), then run `multitool telegram server setup`. They are kept in the config file, readable only by you, and given to the server in its environment, never on its command line.
3. Restart the daemon (`multitool daemon restart`). It starts the server on 127.0.0.1, logs the bot out of Telegram's cloud server once, as Telegram asks before a bot runs locally, and polls the local server from then on. In Master-Slave Hub mode (CON-239), the Master also exposes an authenticated `/bot-api/...` reverse proxy on its Hub port (`:40726`) and advertises `bot_api_proxy: true` in `mesh_topology`, so connected Slave peers (e.g. Windows) automatically route Bot API calls and up-to-2 GB file transfers through the Master with zero extra configuration. Going back to the cloud server is possible only 10 minutes after that log-out.

`multitool telegram server status` says what is built, configured and running. Without the server, or its credentials, everything stays on the cloud server, and a file over 20 MB is answered with what to do.

## Multiple daemons sharing one bot (CON-238, CON-239)

Several `multitool` daemons on different machines (for example a Linux server and a Windows desktop) can share the same Telegram bot token without competing for updates. Two modes are supported:

### Master-Slave Fan-Out Hub (CON-239, recommended — instant <200 ms latency)

One **Master** daemon runs instant Telegram long-polling (`getUpdates`, `timeout = 25`, immediate `offset` ACK) and broadcasts every incoming `Update` over an authenticated WebSocket (`/telegram/hub`) to any number of **Slave** peer daemons on your LAN/VPN. Slaves never call `getUpdates` (zero HTTP 409 conflicts) and send outbound replies directly to the Telegram Bot API.

Master (`~/.harness/shared.toml` on Linux `192.168.0.102`):

```toml
[telegram]
allowed_users = [123456789]
node = "linux"
hub_listen = "0.0.0.0:40726"
```

Slave (`~/.harness/shared.toml` on Windows `192.168.0.106`):

```toml
[telegram]
allowed_users = [123456789]
node = "windows"
hub_url = "ws://192.168.0.102:40726/telegram/hub"
```

- **Authentication:** the WebSocket handshake uses `Authorization: Bearer <sha256("multitool-telegram-hub:" + bot_token)>` — derived automatically on both sides from the shared bot token, without sending the raw bot token over the LAN.
- **Universal `🛠 Service` & unified `💬 Sessions`:** in Hub+Peer mode, the Master answers `🛠 Service` / `/service` once in every topic (including brand-new unbound topics), and answers `/agents` / `💬 Sessions` with **one** unified message combining local and connected Slave sessions (`[linux]`, `[windows]`, …) so replies never duplicate. Topic-scoped actions (`📊 Dashboard`, `❓ Which session`, `🔄 Reload`, `♻️ Restart`, `🚪 Exit`) are handled strictly by whichever daemon owns that topic.
- **Cross-machine agent mesh (CON-240):** the same `/telegram/hub` WebSocket syncs open agents across connected machines so `agent_list` and `agent_send` work seamlessly between Linux, Windows, and any other peer daemon ([Agents](agents.md#talking-across-machines-con-240)).
- **Automatic Master failover & CLI primitives (CON-241):** configure and inspect nodes directly from the CLI without editing TOML by hand:
  ```bash
  multitool daemon start --master                       # start as Master Hub on 0.0.0.0:40726 (steps down any active Master)
  multitool daemon start --slave 192.168.0.102          # connect as Slave Peer (port 40726 by default) with failover ready
  multitool daemon status                               # show live role (master/slave), active Master URL, peers & failover order
  ```
  Every node persists the live peer table in `<data_dir>/daemon/mesh_peers.json` (sorted by `started_at_ms` descending). If the Master goes offline, the most recently started Slave (or sole remaining node) automatically promotes itself to Master and all surviving Slaves reconnect to it. If a Slave starts while its Master is powered off, it automatically promotes itself to Master so Telegram inbound messages work immediately; when the old Master comes back online, it probes saved peers and joins as a Slave (sticky Master) unless explicitly told `multitool daemon start --master`.
- **Strict non-target filtering & handoff:** messages, files, and voice notes in topics not bound to a daemon are silently ignored before downloading or transcribing. Tapping another node's `switch` or `open` button in a bound topic automatically unbinds the previous daemon; `/unbind` explicitly releases a binding.

### Network-free fallback: Short-Polling with Delayed ACK (CON-238)

When daemons cannot reach each other over LAN/VPN, set `shared_bot = true` in `[telegram]` (`~/.harness/shared.toml`) on **every** participating daemon:

```toml
[telegram]
allowed_users = [123456789]
shared_bot = true
node = "linux"          # optional, defaults to machine hostname
poll_interval_secs = 10 # optional, default 10 s (±10% jitter)
ack_delay_secs = 60     # optional, default 60 s
```

How it works:

- Each daemon short-polls `getUpdates(timeout=0)` once every `poll_interval_secs` (0.1 req/s per daemon) and retries rare HTTP 409 overlaps silently with jitter.
- Each daemon keeps `seen_ids` in `telegram.json` so it never processes an update twice, and advances Telegram's `offset` only after updates age past `ack_delay_secs` (60 s by default, with burst protection at 80+ updates), giving every peer daemon multiple poll cycles to observe each update.
- **Strict non-target filtering:** messages, photos, documents, voice notes, and topic-scoped commands (`/whoami`, `/nick`, `/dashboard`, `/miniapp`, `/unbind`, `🛠 Service`, `/reload`, `/restart`, `/exit`) in topics not bound to a daemon are silently ignored before downloading files, transcribing voice, or mutating `reply_to`.
- **Cross-daemon discovery & handoff:** `/agents`, `/start`, `/open`, and `/new` answer with a `[<node>]` header and node-scoped `@<tag>:` buttons. Tapping another node's `switch` or `open` button in a bound topic automatically unbinds the previous daemon; `/unbind` explicitly releases a binding.
- **Trade-offs:** incoming messages have up to `poll_interval_secs` (10 s) latency, and if a peer daemon is offline longer than `ack_delay_secs` (60 s), another daemon will confirm and purge older updates on Telegram's server.

