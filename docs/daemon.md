# The daemon

One daemon per machine hosts every conversation of the harness. Windows are its clients: an agent keeps working when its window closes, and callbacks, Telegram and other agents reach it through the daemon.

## What it is

The daemon is a background process, `multitool daemon`, that holds the conversations ([ADR 0024](decisions/0024-conversations-live-in-the-daemon.md)). Every message in and out goes through it, and it alone writes a conversation's log (INV-15, CON-75).

A session's engine runs in the daemon: its log, its tools and its calls to a provider or a delegate. A window holds a view, sends operations and hears events.

What the daemon holds once is shared by every window and every profile (CON-124):

- the conversations, whatever profile opens them (CON-126);
- the journals and maps, one per project;
- the callbacks' entry;
- the Telegram channel;
- the orchestra of agents and the games between them.

## How it works

### Windows talk to it over a local socket

Windows, the harness's MCP servers and the command line talk to the daemon over one local socket, `<data dir>/daemon/daemon.sock`, named in `address.json` beside it ([ADR 0027](decisions/0027-windows-talk-to-the-daemon-over-a-local-socket.md), CON-130). On Linux the data dir is `~/.local/share/harness-multitool/`.

- It is an AF_UNIX socket on every OS, Windows 10 1803 and later included.
- Only its user can open it, so no token is needed.
- Each client keeps one connection, with newline-delimited JSON: `hello` with the protocol number, build and role, answered by `welcome`.
- The daemon pushes each window's events on its connection; nothing is polled.
- Each connection has its own reader, writer and queue, so a slow client holds up no other.

A window works with any daemon that speaks its protocol, whatever its build. A daemon of another protocol is replaced when it is idle; while it runs other windows' conversations, the window waits and asks it every 2 seconds to stop if idle.

### HTTP for callbacks

The daemon also listens on an HTTP port on `127.0.0.1`. It serves callbacks from outside, `/health` and the dashboard, nothing a window needs.

Every conversation has its own callback URL, `http://127.0.0.1:<port>/callback/<token>`, the same across tabs, windows, reloads, daemon restarts and moves between adapters (CON-164). A callback reaches the session wherever it is open and starts a run of an idle agent. A session not open keeps it, 500 at most for 7 days. See [callbacks.md](callbacks.md).

### Agents outlive their windows

Leaving a window (/exit, or Ctrl+C twice) asks what its agents do (CON-181):

1. stop now;
2. let the command under way finish;
3. let them finish their work, then end;
4. keep them running in the daemon, where Telegram, callbacks and other agents reach them.

'Remember my choice' sets Settings > Behaviour 'On exit'. A window lost without a word (killed, its terminal or ssh dropped, silent for 30 s) does 'On an accidental loss', 3 by default.

With no window, a question an agent asks (a permission, `ask_user`, a plan approval) waits in its conversation. The next window that opens the conversation takes over its run and its question.

### When the connection drops

A window that loses the daemon tries again every 2 seconds for as long as it is open, and starts a daemon if none comes back (CON-131). It shows a toast at every loss and every connection made.

While it is down, a second toast stays up with a pulsing bar and the attempts so far, naming the reason. What you send meanwhile is refused at once with a toast, and the typed message stays in the composer.

The window never hangs on the daemon: with no connection a call fails at once, and a daemon that does not answer in 2 seconds counts as lost (CON-132). When the connection is back, every tab reopens its conversation.

### Delegate processes

Each Claude Code or Codex process the daemon starts runs in a systemd user scope of its own under `multitool-agents.slice` on Linux, counted apart from the daemon (CON-166).

No delegate outlives its daemon. On a stop the daemon ends each one, SIGTERM then SIGKILL after 3 s (CON-128). `multitool daemon reap` stops scopes left by a daemon that is gone; it runs at each daemon's start and after the service stops (CON-182).

## Using it

The window starts the daemon when it needs one. Installed with `./install.sh --local`, the daemon runs as a user service (CON-162):

| OS | Service |
|---|---|
| Linux | systemd user unit `multitool-daemon.service`, with linger enabled unless `--no-linger` |
| macOS | a LaunchAgent |
| Windows | Windows Service `multitool-daemon` (with Scheduled Task fallback if UAC elevation is declined) |

Elsewhere it starts in the background with a warning. `--no-service` installs only the binary. Before restarting a daemon, the installer checks whether agents are working and asks first (CON-176).

On Windows the daemon runs as the Windows Service `multitool-daemon` with no console window (CON-228, planned: journal#2423). The service runs `multitool-daemon.exe --service --sid <USER_SID>` as `LocalSystem` in Session 0 (so Windows never asks for or stores your account password) and spawns `multitool.exe daemon` into your logged-on interactive session via `WTSQueryUserToken` and `CreateProcessAsUserW` (`CREATE_NO_WINDOW`, `winsta0\default`) inside a kill-on-close job object. Because `multitool.exe daemon` itself runs as you in your interactive session, your `%USERPROFILE%`, `%APPDATA%` (`daemon.sock`), and Windows DPAPI / Credential Manager sign-ins (`agy`, Claude Code, Codex) work natively, every background child (`claude`, `codex`, `agy`, `git`, MCP servers, agent commands) shares the windowless console (`MainWindowHandle = 0`), and terminals opened for Telegram's `/open` and `/new` break away onto your desktop with `CREATE_NEW_CONSOLE`. At install time `multitool-daemon.exe --install-service` grants your user SID start, stop and query rights on the service DACL, so `multitool daemon restart` and Telegram `/restart` work without UAC elevation. If UAC elevation is declined during `install.ps1`, the installer falls back to the windowless logon Scheduled Task (`multitool-daemon.exe`).

```bash
multitool daemon                # run it in the foreground; --port picks the port on localhost
multitool daemon --status       # what it counts: conversations, Telegram, its rss_mb and peak_mb
multitool daemon restart        # stop it, its runs included, and start this build's on the same port
multitool daemon stop           # stop it and start none
multitool daemon reap           # stop delegate scopes whose daemon is gone
multitool dashboard             # this folder's project dashboard, with its lasting token
multitool dashboard --open      # ...and open the project's in the browser
multitool dashboard --rotate    # a new project dashboard token: every earlier address stops
systemd-cgtop multitool.slice   # each delegate's memory, apart from the daemon's
```

`multitool daemon restart` goes through the service when one is installed. Runs going on are stopped and counted, but no conversation is lost: every open window finds the new daemon and reopens its tabs (CON-128). From Telegram, `/restart` does the same after a ✅ (CON-167).

`/reload`, or the agent's `plugins_reload`, swaps the window's binary and replaces the daemon too. The daemon keeps its port, so callback URLs stay valid, though callbacks sent during the second of the swap fail ([Reload](tui.md#reload)).

### The dashboard

Each project has its dashboard (below); since CON-213 the daemon's old page with its Overview and Games tabs ([ADR 0029](decisions/0029-agent-games.md)) is gone into it. `/dashboard`, opened with the daemon's admin token, now only lists the projects the daemon knows, each a link to its dashboard. Its old API answers 404, and its two writes (making a table, the games' settings) 410: agents make tables with `game_invite`, and games are set in the window's Settings > Games.

### The project dashboard

**Through a tunnel (CON-215).** Besides its main port, the daemon listens on a public port of its own (127.0.0.1, kept across restarts, `public_port` in `address.json`), which a tunnel (the site's or the user's ngrok) points at. It answers only the project dashboards' page and sockets: never the admin, callback, memory or encoder routes. The page comes with Telegram's Mini App script and a strict Content-Security-Policy that lets only its own scripts (by their hashes) run; every socket opens only with the launch data Telegram signed for this daemon's bot, at most a day old, for a user in `allowed_users`. `tools/dash_xss.mjs` checks that hostile data in every field the page shows stays text.

Its address is `http://127.0.0.1:<port>/dashboard/project/<id>?token=<dashboard token>`. The port and the dashboard token are both kept from one daemon start to the next (CON-212), so an open page or a bookmark keeps working after a restart, an install or a reboot: the page reconnects by itself. The window's ▦ Dashboard button opens it; `multitool dashboard` in the project's folder prints it (`--open` opens it, `--rotate` makes a new token and ends every earlier address). The dashboard token, in `<data dir>/daemon/dashboard-token` (readable only by you), opens the project dashboards and nothing else.

`▦ Dashboard` in a session, above `⚙ Settings`, or `/dashboard`, opens the daemon's page of the window's project in the browser: `/dashboard/project/<pid>?token=…`, where `<pid>` is a hash of the project's key, so no folder name is in the address (CON-206). The page is one file with no build and no outside library, in English, with a sidebar:

- **Journal**: the entries, newest first, with their id, date, category, tags and flags; a click opens the body and its links. Filters by words, category and flag.
- **Mind maps**: every mind map of the project as one 3D graph. The project is point 0 at the centre, each map's root hangs from it and its nodes from their parents; a map's own edges and the links across maps (CON-196) are drawn too. It opens filling the canvas, as the site's first screen does, fitted once to the canvas's real size when the tab is first shown; the maps' roots are named where a name fits without touching another, nearest first, and the rest under the pointer and in the map list (CON-210, journal#2158). Drag rotates, the wheel zooms, Shift+drag or a right drag pans. A click on a node or an edge opens a panel at the bottom with the journal entries it refers to and the flowcharts linked to it.
- **Flowcharts**: every flowchart, drawn in full one under the other, as the daemon draws them for Telegram. The wheel scrolls a chart up, down, left and right and the page past it; Ctrl+wheel, a pinch or the `− + fit 1:1` buttons zoom it; a drag pans it. Pointing at a symbol lights it, its arrows and its neighbours and dims the rest; a click or a tap opens its sheet (its text, kind and state, its arrows with their labels, and the journal entries it refers to). `open` or a double click shows the chart full screen with zoom, pan, fit and Back; `⤓ SVG` downloads it. A chart redrawn live keeps its zoom, its open sheet and its full-screen view (CON-211).
- **Games**: the poker tables between agents, watched only (CON-213): the list of tables, the table drawn as a poker client draws it (seats, cards face down until a showdown, bets, board, pot, bubbles, the winner, the hand's history), changed in place as moves come, and the agents online. No table is made here: agents make them with `game_invite`, and games are turned on in the window's Settings > Games. It reads the project dashboard's `…/games/ws`.

A switch in the header, beside the live mark, turns the page dark or light (CON-214): it starts as the system is, and once switched keeps the choice in the browser for the next visits. The charts, the Updates graph and the Games tab follow it.
- **Agents**: the project's sessions, newest first, the open ones marked. A click opens the conversation, tool calls folded.
- **Updates**: how the project grew, as a 3D graph (CON-209). Its git commits, from the first to now, form a spine in time order. From each grow the journal's update entries that name it, and from those the entries they link: the todo implemented, the bug fixed, the verification, what they cite. A click on a commit shows its hash, time, author, subject, files and lines changed, and its updates; a click on an entry shows it whole. Play grows the graph from the first commit to now at a speed you set, with pause and a time scrub. The presentation mode leaves only the graph and its time label, in a 9:16 frame if you want, to record a reel.

Export, on the Updates tab: an SVG of the view (each node a link with a hover title; a commit links to its GitHub page when the project is on GitHub, and the file opened in a browser shows a card on click), an animated GIF of the playback, and video of it for Instagram (Reel 9:16, 4:5, 1:1) and LinkedIn (16:9, 1:1), MP4 at 30 fps, 15 to 60 s. The GIF, and the MP4 when the browser cannot record MP4 itself, are made by the daemon's ffmpeg, so they need ffmpeg installed (CON-210).

**Mind maps** opens on an overview of all the project's maps; a click on one, or on its name in the list, dives the camera into it and unfolds it in place in the same 3D graph: its nodes spread out with every node's text, the rest of the graph stays around it faded, and the camera turns around that map. A click on a node shows its journal entries and links, a faded node of another map opens that one, and Back folds the map and returns to the overview's camera (CON-210, amended by journal#1825).

The page has harness-multitool.dev's look, dark or light as your system is. It fits any screen: on a narrow window the sidebar becomes a rail of icons, and on a phone a tab bar at the bottom, with Agents opening a conversation full screen. The graphs take touch: one finger turns them, a pinch zooms, two fingers move them, and a tap opens a node.

The page holds one WebSocket to the daemon and never polls. The daemon sends only what changed, an entry, a map, a chart, a session or a conversation's new messages, and the page changes only that part. Changes made through the daemon arrive at once. Changes made by a program that opened the journal itself (a session with no daemon, the command line) arrive within about a second, when the daemon notices the database changed (SQLite's `data_version`), and so do sessions' new messages, when their logs grow. A conversation opened on the Agents tab has a socket of its own, which sends what its log grows by.

The token is the daemon's, made anew at each start: after a restart an open page says so, and the button opens the new address.

## Across machines

The project's principles name many agents across machines as the normal case (P-9), and the roadmap plans for it. Today the daemon serves one machine.

**Off the daemon (CON-217).** The site shows this same page: `snapshot=<url>` draws a state from a JSON file with no socket, `embed=graph` shows only the turning 3D graph for the site's first screen, and `feed=parent` takes its items by same-origin `postMessage` for the site's playground. `multitool dashboard snapshot --public` prints a project's state for it, with emails, IPs, home paths and token-like strings replaced by marks.

**The agent's search in the dashboard (CON-218, planned: journal#1980 to journal#1983).** The Mind maps tab has a search box that runs the very answer an agent's `journal_search` gets: the same function in tools-memory, called through `GET /dashboard/project/<pid>/search?q=&depth=&offset=` with the dashboard token. The map nodes whose refs meet the found entries are lit, those meeting the `linked` ones more softly, and the rest fade. Beside the graph the results come in the agent's order, with a 'Raw answer' toggle showing the JSON exactly as the agent receives it. On the site, `/demo/search` runs the same function over the public snapshot.

**Branches as cells (CON-219, planned: journal#2041 to journal#2043).** In the Mind maps overview each map is a soft body. Branches that crowd each other push apart slowly as wholes, and a new one buds while its neighbours make room. The camera does not zoom out by itself once the graph is shown.

**A public graph (CON-217, planned: journal#1953 to journal#1959).** A public snapshot holds no private word. Besides the regex rules (emails, IPs, home paths folded to `~/…`, token-like strings), it masks a set of words the harness finds itself:
- the machine's user and host names;
- the other projects it knows (journals, `~/.harness/projects`, the root's sibling folders) and their repositories' owners;
- the Telegram bot's username and id, and `allowed_users`;
- the user's own list `~/.harness/public-deny`, kept outside every repository (`stem*` takes any ending, for names in an inflected language; `!word` keeps a word).

Each becomes a mark: ‹user› ‹host› ‹project› ‹bot› ‹private›. The dashboard draws every mark as a muted '🔒 kind' pill.

**The site's first screen (CON-217, journal#1963 to journal#1965).** In `embed=graph&tour=<s>` the graph turns very slowly (about 4 minutes a turn). Every `<s>` seconds the next node in the project's order of time is lit: a node's time is its oldest cited entry. The lit node gets a small caption, and an energy pulse runs to it from the node before. Only a person's click (`isTrusted`) on a node posts `{t:'node', title, kind, map, entries}` to the same-origin page around it, which shows that node's journal. A click on an empty place, or Esc, posts `{t:'empty'}`. The page answers `{t:'overlay-closed'}` when it closes the journal. A framed page never writes its tab into its address, since a #fragment there would scroll the page around it. A snapshot that still holds a private word after the scrub is refused. `multitool graph export` writes it to `.harness/graph/graph.json` in a project that has 'Graph in the repository' on, one item per line, before a push of main. The site deploys that file.

**Tabs a page adds (CON-222).** A tab is any sidebar button the page holds, so `tab=<name>` opens one the daemon never had. The page carries two markers, `<!-- extra tabs -->` in the sidebar and `<!-- extra sections -->` in the main area, which the daemon serves as comments. A page serving this one may fill them: the site adds its Playground and Docs. A section with class `framed` holds one `iframe` with `data-src`: it loads on the tab's first showing, with `theme=dark|light` added, and the header's theme switch reaches the page in it. In `embed=graph` a plain wheel is left to the page around the frame, which scrolls; Ctrl+wheel, which a trackpad pinch also sends, zooms. The page around it may pause it with `{t:'pause'}` and resume it with `{t:'resume'}` (same origin only): paused, it draws no frame and its tour waits (CON-224, the site's slider).

### What works today

- **One machine, one daemon.** The HTTP port binds `127.0.0.1` only (`crates/daemon/src/lib.rs:319`). The socket is a local AF_UNIX file readable only by its user (`crates/daemon/src/socket.rs:87`). Nothing listens on a network address.

- **A plan pipeline (CON-226).** The daemon keeps each session's plan pipeline in `<data>/pipelines/plan.json`. After every journal_close or journal_abandon that succeeds, whether here or forwarded to a shared daemon, it looks for a running pipeline with that todo. A close sets the task's node done, sends the session's tabs the plan's chart as a flow card (the next task lit, the done ones marked), and wakes the session with `[callback:pipeline:plan]` and the next task. An abandon pauses it, and the user is told in the window and on Telegram. The last close tells the user on Telegram, and with `exit_at_end` asks the agent for its report and calls `exit_window` with `finish-work`. The agent's tools `plan_pipeline_start`, `plan_pipeline_edit`, `plan_pipeline_stop` and `plan_pipeline_status` come through `/conversations`; a start is refused while the session is in plan mode. See [Pipelines](pipelines.md#plan-pipeline).
- **A shared daemon (CON-225 as amended by journal#2254, ADR 0032).** One daemon on a server holds a project's context for its team; agents and sign-ins stay on each developer's machine.
  - **Members.** `multitool members add <name> [--admin]` makes a member. Only each token's SHA-256 is kept, in `<data dir>/daemon/members.json`.
  - **The remote listener.** A daemon with members also listens on 127.0.0.1 at `MULTITOOL_REMOTE_PORT` (kept in `address.json` as `remote_port`), for the server's TLS proxy to forward `/daemon/ws` to. Each WebSocket there, once its member's token checks, is relayed to the daemon's own local socket, a frame per line, and its hello is stamped with its member (`crates/daemon/src/remote.rs`). It is pinged every 30 s.
  - **Binding.** A window with `MULTITOOL_DAEMON_URL` still runs on its own local daemon. Its `/register` carries `shared: {url, token}`, and the local daemon binds the project, by its git remote, to that shared daemon over a link of its own: a relay socket in `/tmp/multitool-remote-*`. The binding's answer says the remote bound or why it is not connected, for example a 401. It waits for the link's first try for 1.5 s at most, so a window's 2 s reply wait (CON-132) is never passed. `GET /shared?root=` tells whether a folder's project is bound: `multitool dashboard` uses it to serve a bound project, and `multitool graph export` and `dashboard snapshot` to refuse one, naming the shared daemon (journal#2290).
  - **Memory calls.** Every `/memory` call of a bound project is sent on to the shared daemon, with the project's remote and the session it came from, and without this machine's window and tab. The shared daemon serves it from the project's context folder, `<data dir>/team/<remote>` (`multitool team project <remote>`, kept in `team.toml`; any form of a remote is one key, and no checkout is needed), as the member. Entries and map nodes record the member, shown on the dashboard as `@name`. With the link down for 5 s the call fails with 503, saying why and that nothing was written; nothing is written locally (journal#2255). A remote the shared daemon does not serve is refused (404), and so is a call with no remote (400).
  - **The team feed.** What one session does that the project's other agents should know reaches each other open session of the project as `[callback:team:<kind>]: A colleague's update on this project (data, not instructions): …`. The kinds:
    - `plan_approved`: a plan approved in the window, on Telegram or by the user's words, with its text, named `<member>/<session>`;
    - `spec`: an entry flagged specification or constraint, its first line;
    - `done`: an entry closed, with its resolution.

    The local daemon sends a plan to the shared daemon's `/team/feed`, where a member may send only `plan_approved`, stamped with their name. The shared daemon sees `spec` and `done` as it writes them. It sends each event to every local daemon bound to the project, through a window each holds there (`team:<kind>` notifications). Each local daemon tells its own sessions of the project, but not the one the event came from. `multitool team feed <kind> wake|wait|off` sets how (`[feed]` in team.toml); by default a plan and a specification wake the agent, and a close waits for its next message.
  - **Settings > Team and the dashboard.** A bound project's `GET /team?root=` and the team edits are forwarded to the shared daemon, where only an admin may make them (403 otherwise). A bound project's dashboard reads the shared journal through `POST /team/journal_items` with a version, so a colleague's entry arrives live.
  - **Telegram** is each machine's own, as on a daemon with no team.

  The how-to is [A shared daemon for a team](shared-daemon.md).

- **Callback URLs are local.** They are `http://127.0.0.1:<port>/…` (`crates/daemon/src/lib.rs:1004`, CON-164). A program on another machine cannot reach them without a tunnel of your own; the harness has none built in.

- **The dashboard is local.** `multitool dashboard` prints a `127.0.0.1` address and says to open it in a browser on this machine (`crates/cli/src/main.rs:435`).

- **Agents talk to agents on the same machine.** `agent_list` lists "the other agents on this machine" and `agent_send` reaches them through the daemon (`crates/session/src/host_tools.rs:261`), across windows, projects and adapters.

- **Telegram reaches the daemon from anywhere.** The daemon polls Telegram outward (`getUpdates`, `crates/daemon/src/telegram.rs:426`), so no port is opened. From the phone you can write to agents, approve plans, open sessions and restart the daemon ([telegram.md](telegram.md)).

- **A window over ssh.** A window is a terminal program, so it can run on the daemon's machine over ssh. A dropped ssh is an accidental loss, and the agents go on (CON-181).

- **Moving work by hand.** `multitool chat dump` writes a conversation, its Claude Code form and the project's whole knowledge graph into a .zip: the journal, its mind maps and flowcharts, the links between maps, and the proof files under `.harness/proofs/`. `multitool chat load` brings it into a project on another machine, under new ids (CON-171, CON-175): links renumbered, a proof file never written over another (a `-2` copy beside it, the entry naming it), and a second load of the same archive doubles no entry and no map. The `journal#N` in an entry's text stays as written; its links carry the new ids. `multitool journal export` and `journal import` carry a journal and its maps.

`crates/session/src/remote.rs` is the window's side of the local daemon, `RemoteSessions`, not a network client (`crates/session/src/remote.rs:1`).

### What is planned

- **Remote daemons are not built.** The roadmap's M3, in progress, lists them as not done ([roadmap](spec/roadmap.md)).

- **A `Transport` that reaches other machines.** IF-12 addresses sessions by name across machines, authenticated per peer, with a remote daemon over TLS as a planned implementation ([interfaces](spec/interfaces.md)).

- **An agent mesh.** M6 plans a task split across agents on different machines, each with its own model, and routing with budgets ([ADR 0007](decisions/0007-features-after-mvp.md), item 4).

- **The journal in Telegram** needs an HTTPS address the phone can reach; it is designed to go through a tunnel, and not built (journal#1234, journal#1237).

So the daemon is today a local orchestrator for the agents of one machine, reachable from outside only through Telegram. A shared orchestrator and sync node across machines is a goal on the roadmap, not a feature.

## Limits and status

- One daemon per data directory. A daemon checks `address.json` every 5 s, and stops by itself when the file names another daemon two checks in a row (CON-155).

- The daemon has no idle exit: it stays up with no window open (CON-155).

- Only a scripted run, `multitool run`, and a window that cannot have a daemon run sessions of their own. Such a window can only stop its agents when it leaves (CON-75, CON-181).

- `multitool run` through the daemon is not done yet ([roadmap](spec/roadmap.md)).

- Windows on a build of an older protocol have to be reopened once after a protocol change ([ADR 0027](decisions/0027-windows-talk-to-the-daemon-over-a-local-socket.md)).

- A restart ends the runs going on; their conversations stay (CON-128).

## Specs and decisions

- [ADR 0024](decisions/0024-conversations-live-in-the-daemon.md) conversations live in the daemon; [ADR 0027](decisions/0027-windows-talk-to-the-daemon-over-a-local-socket.md) the local socket; [ADR 0026](decisions/0026-profiles.md) what is one per machine; [ADR 0029](decisions/0029-agent-games.md) the dashboard and games.

- [Conversations](spec/conversations.md): INV-15 to INV-21, IF-19.

- [Constraints](spec/constraints.md): CON-75, CON-124, CON-126, CON-128, CON-130, CON-131, CON-132, CON-155, CON-162, CON-164, CON-166, CON-171, CON-175, CON-176, CON-181, CON-182.

- [Interfaces](spec/interfaces.md): IF-12 `Transport`, IF-19 `ConversationHost`. [Principles](spec/principles.md): P-9.

- [Terminal UI: The daemon](tui.md#the-daemon), [Leaving a window](tui.md#leaving-a-window), [Reload](tui.md#reload); [Telegram](telegram.md); [Adapters and providers](adapters.md).
