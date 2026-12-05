# ADR 0032: a shared daemon, one context for a project's team

Status: accepted by the owner 2026-12-04 (CON-225, journal#2168). **Amended 2026-12-05 by the
owner's decision journal#2252 (CON-225 as amended, journal#2254): see "Amendment" below.** It
replaces points 1, 4 and 6 and the thin clients of the context. Built and proven live (journal#2278).

## Context

A project with several developers today has as many daemons, each with its own journal, maps and
flowcharts: their agents' context drifts apart, and what one learns or decides the others do not see.
The owner asked (journal#2166) for one daemon on the project's shared machine, its dev or prod server,
to which every developer connects their multitool, so the context is one and current at every moment,
and colleagues' updates reach every agent as they happen. He chose thin clients (journal#2167): the
agents run on that server, and each developer's window is a client of it.

What stands in the way today (docs/daemon.md, "Across machines"): the daemon binds 127.0.0.1 only
(`crates/daemon/src/lib.rs:319`), its socket is a local AF_UNIX file (`socket.rs:87`), a window
registers its project by its local path (`lib.rs` `register`), and nobody but the machine's user
reaches it. Remote daemons are on the roadmap (M3, IF-12, P-9) and not built.

## Decision

1. **One daemon on the server, windows elsewhere.** `MULTITOOL_DAEMON_URL=https://host multitool`
   connects the window to that daemon and never starts a local one. The token is
   `MULTITOOL_DAEMON_TOKEN`, or the one `multitool remote login <url>` keeps in
   `~/.harness/remotes.toml` (0600).
2. **The same protocol, in a WebSocket.** The window's hello/welcome and request lines (socket.rs,
   protocol 1) go unchanged inside a WebSocket at `<url>/daemon/ws`. The daemon keeps binding
   127.0.0.1; the server's reverse proxy terminates TLS, as the site's nginx does. Plain http only to
   a loopback host. A dropped link reconnects as a local one does (CON-131).
3. **Members.** `multitool members add <name> [--admin]` prints a token once; the daemon keeps only
   its hash. Sessions belong to their member; journal entries and map nodes record their author. Only
   an admin restarts the daemon or changes its global settings.
4. **Code apart, knowledge together.** The project is found by its repository's remote, not a client
   path. Each member's sessions work in their own git worktree of the server's checkout, on a branch
   of their own, so edits never collide; the journal, keyed by the remote (CON-197), is one. Each
   member has a server profile with their own Claude Code and Codex sign-in, through the vendor's own
   flow, its URL shown in the member's window.
5. **The team feed.** What a colleague's session does that every agent must know is sent to every
   other session of the project as a callback, `[callback:team:<kind>]`: a plan approved, a
   specification added or replaced, a todo closed with its proof. Settings > Team chooses per kind
   whether it wakes an agent or waits for its next message.
6. **Telegram.** One bot per daemon; each member's Telegram id is theirs, and reaches only their
   sessions.

## Rejected

- **A hub with local agents** (journal#2166, option A): code and sign-ins stay on each machine, but
  every daemon has to sync with the hub. The owner chose thin clients.
- **One shared checkout for all**: concurrent edits by several members' agents would collide.
- **TLS in the daemon itself**: a reverse proxy already does it on the server, with its certificates
  renewed; the daemon stays on 127.0.0.1.
- **Plans approved without a person**: the owner's "automatic approvals" is read as the approval
  being sent automatically to every session (journal#2174); approving stays the user's (CON-163).

## Consequences

- The server needs each vendor CLI installed, and each member signs in there with their own account.
- What the window does locally stays local: the clipboard, the file picker, the terminal. A chat
  dump is written on the server, in the member's worktree.
- The site's slide for it says "coming" until this is built and proven (journal#2169).

## Amendment, 2026-12-05 (journal#2252, journal#2254)

The owner stopped the sign-in on the server: a vendor account signed in on a shared VPS risks a ban,
and nothing of the kind must run there. The context stays one for the team; the agents move back to
each developer's machine. This is option A of journal#2166, which the original decision rejected
(the research is journal#2253).

1. **A window and its own local daemon, as always** (replaces point 1). Each developer's window
   runs on their own local daemon, with their own sessions, agents and sign-ins. With
   `MULTITOOL_DAEMON_URL=https://host multitool` and a member token, the window passes the address
   to its local daemon. The local daemon binds the project, by its git remote, to the shared
   daemon. There is no window that runs no daemon of its own.
2. **Point 2 stands, between daemons.** The same protocol in a WebSocket now links a local daemon
   to the shared one.
3. **Point 3 stands.** Entries and map nodes record their member, who is the local daemon's
   member.
4. **Context together, code and sign-ins at home** (replaces point 4).
   - The shared daemon serves a project by its remote alone (`multitool team project <remote>`).
     It needs no checkout, no worktree, no vendor CLI and no sign-in.
   - Every journal, map and flowchart call of a bound project goes to the shared daemon through
     the local daemon's `/memory`, for native sessions and delegates' MCP tools alike.
   - With the shared daemon away the call fails, saying why. Nothing is written locally, so the
     context never forks (journal#2255).
5. **The team feed over the links** (point 5, by another route). The local daemon sends a plan
   approved in its window to the shared daemon. Specifications and closed todos are seen there as
   they are written. The shared daemon sends each event to every local daemon bound to the
   project, over a window of their own on it. Each local daemon tells its own sessions, but not
   the one the event came from.
6. **Telegram is each developer's own again** (replaces point 6), on their own machine.
7. **Settings > Team and the dashboard.** A bound project's Settings > Team is the shared daemon's
   team, for an admin. Its dashboard shows the shared journal and maps, with each item's member.

Removed: the thin window, the server's member worktrees, profiles and environments, the sign-in
on the server, and Telegram by member.

Consequences, instead of the first two above:
- The server needs no vendor CLI and holds no account.
- Code, the clipboard, the file picker, chat dumps and the terminal are each developer's own.
- A project's context needs the shared daemon reachable to be written.
