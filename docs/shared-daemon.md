# A shared daemon for a team

> **Being redesigned (CON-225 as amended by journal#2254, planned 2026-12-05).** Nothing signs in on
> the shared server and no agent runs there: each developer keeps their own local daemon, sessions
> and Claude Code or Codex sign-in, and `MULTITOOL_DAEMON_URL` binds the project to the shared daemon,
> which holds the team's journal, maps, flowcharts and feed. The server-side sessions, worktrees,
> member profiles and the sign-in on the server described below go (journal#2256 to journal#2261).

One multitool daemon on the project's server, and each developer's window connected to it
(CON-225, [ADR 0032](decisions/0032-shared-daemon.md)). This page covers what is built: the
connection, its members and their own server profiles, their worktrees, the team feed and
Telegram per member, and each member signing in to their own profile from their own window.

## On the server

1. Install multitool as on any machine (`./install.sh --local`), for the user who holds the
   project's checkout. On Linux the daemon runs as that user's systemd unit
   `multitool-daemon.service`, with linger on, so it runs with nobody logged in.
2. Add a member for each developer, and give each their token once:

   ```sh
   multitool members add alice --admin
   multitool members add bob
   multitool members list
   ```

   Only each token's SHA-256 is kept. A member's name is also the name of their server profile
   (lowercase letters, digits and `-`), made by `members add`: their sessions run on that
   profile's Claude Code, Codex and ChatGPT folders only, never on another member's or the server
   user's own, and none of the server user's API keys reach them. `multitool members remove bob`
   refuses bob's token from his next connection and keeps his profile (`multitool profile delete
   bob` removes it).
3. Serve the project: tell the daemon which checkout on the server each remote is.

   ```sh
   multitool team project git@github.com:acme/app.git /srv/app
   multitool team list
   ```

   A member's window, opened in their own clone of it, works on the server in
   `/srv/app/.harness/worktrees/<member>`, on the branch `team/<member>`; the journal is one for all.
4. Fix the port remote windows reach, in the daemon's environment. The daemon listens there on
   127.0.0.1 only, and only while it has members; restart it after adding the first one.

   ```sh
   systemctl --user edit multitool-daemon      # add the two lines below
   #   [Service]
   #   Environment=MULTITOOL_REMOTE_PORT=7070
   multitool daemon restart
   ```
5. Forward `/daemon/ws` to it from the server's web server, with TLS, as for any WebSocket. With
   nginx:

   ```nginx
   location /daemon/ws {
       proxy_pass http://127.0.0.1:7070;
       proxy_http_version 1.1;
       proxy_set_header Upgrade $http_upgrade;
       proxy_set_header Connection "upgrade";
       proxy_set_header Authorization $http_authorization;
       proxy_read_timeout 1d;
   }
   ```

6. The team feed, optional: what one member's session does reaches the project's other agents as
   `[callback:team:<kind>]`. A plan approved and a specification wake them; a todo closed waits
   for their next message. Change it per kind:

   ```sh
   multitool team feed done wake       # plan_approved | spec | done, and wake | wait | off
   ```
7. Telegram, optional: one bot for the daemon (Settings > Telegram, as on any machine, see
   [Telegram](telegram.md)). Each member sends `/id` to the bot, and an admin binds it:

   ```sh
   multitool members telegram alice 123456789
   multitool members telegram bob 987654321    # `none` unbinds
   ```

   A member's messages and voice notes reach only their own sessions, and their sessions' plans
   and words go only to their chat; a plan's buttons answer only for its member. Only an admin
   gets the Service menu (/restart, /reload, /open, /new, /exit, /dashboard). A user on
   `allowed_users` who is no member is the server's own: they reach the sessions of no member.

## Settings > Team

The same edits from a window, for an admin's window or the server's own (a member who is no admin
has no Team tab): the members (`a` adds one, `A` an admin, its token shown once in a box and gone
when it closes; `x` removes; `t` binds a Telegram id; `r` asks which vendors each member's profile
is signed in to), the served projects (`p` adds one: the remote, a space, the server's checkout)
and the team feed (Space turns a kind wake → wait → off). They write the same files as the commands
above. A member added here has a server profile made at their first session or sign-in.

## On each developer's machine

```sh
multitool remote login https://dev.example.com      # paste the token; kept in ~/.harness/remotes.toml (0600)
cd ~/code/app                                       # a clone of the project: its remote names it
MULTITOOL_DAEMON_URL=https://dev.example.com multitool
```

Then sign in to your own profile on the server, once per vendor:

```sh
MULTITOOL_DAEMON_URL=https://dev.example.com multitool login claude-code   # or: login codex
```

(or Sign in in the window's Settings > Profiles). The vendor's own CLI runs on the server, in your
profile there (`claude auth login`, or `codex login --device-auth`), under a pseudo-terminal: its
screen is in your terminal and what you type goes to it, as over ssh, for that one command. You
open its address in your browser and, for Claude Code, paste the code back. multitool keeps and logs
none of it (CON-56). `multitool logout claude-code` signs your profile out there. Your agents run on
that sign-in only.

Or give the token in `MULTITOOL_DAEMON_TOKEN`. The window says "Connected to the shared daemon at
…". With a wrong token it keeps trying and says why in its reconnecting toast; it never runs its
conversations itself instead. Plain `http` is refused except to this machine.

## Also built

- **Map nodes record their member**, as journal entries do; the dashboard shows `@member` on a
  node's sheet.
- **Keep-alive.** The daemon pings each window's WebSocket every 30 s
  (`MULTITOOL_REMOTE_PING_SECS`), so a proxy such as Cloudflare, which closes a silent socket after
  100 s, keeps a quiet window connected.

Proven behind a real proxy on 2026-12-05, on the site's server behind nginx and Cloudflare
(journal#2245): connection over wss, a member's sign-in reaching their terminal from the server's
own `claude auth login`, a plan approved in one window reaching a colleague's agent, a quiet window
kept past Cloudflare's 100 s, and an unknown token refused. `tools/team-server-setup.sh` sets such a
server up.
