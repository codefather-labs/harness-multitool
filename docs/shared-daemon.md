# A shared daemon for a team

One multitool daemon on a server holds a project's context for its whole team: the journal, the
mind maps, the flowcharts and the team feed (CON-225, [ADR 0032](decisions/0032-shared-daemon.md)).
Everything else stays on each developer's own machine:
- their window and their local daemon;
- their sessions and agents;
- their Claude Code, Codex or API-key sign-in.

Nothing signs in on the server and no agent runs there (journal#2254).

```
 alice's machine                      server                        bob's machine
 window → local daemon ──wss──▶  shared daemon  ◀──wss── local daemon ← window
   sessions, agents, sign-in      journal, maps, feed        sessions, agents, sign-in
```

## On the server

1. Install multitool for the user who runs the shared daemon (`./install.sh --local`). It needs no
   checkout of the project and no vendor CLI. On Linux the daemon runs as that user's systemd
   unit `multitool-daemon.service`, with linger on, so it runs with nobody logged in.
2. Add a member for each developer, and give each their token once:

   ```sh
   multitool members add alice --admin
   multitool members add bob
   multitool members list
   ```

   Only each token's SHA-256 is kept. `multitool members remove bob` refuses bob's token from his
   next connection.
3. Serve the project by its git remote:

   ```sh
   multitool team project git@github.com:acme/app.git
   multitool team list
   ```

   The daemon keeps that project's journal, maps and flowcharts in a folder of its own. Members'
   clones of the remote, in any form (`git@…`, `https://…`), are the same project.
4. Fix the port remote links reach, in the daemon's environment. The daemon listens there on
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

`tools/team-server-setup.sh` does steps 1, 3 and 4 for a system user of its own.

## On each developer's machine

```sh
multitool remote login https://dev.example.com      # paste the token; kept in ~/.harness/remotes.toml (0600)
cd ~/code/app                                       # a clone of the project: its remote names it
MULTITOOL_DAEMON_URL=https://dev.example.com multitool
```

Or give the token in `MULTITOOL_DAEMON_TOKEN`. Plain `http` is refused except to this machine.

The window runs on your own local daemon, as always, with your own sessions, agents and sign-ins.
It passes the address and the token to that daemon, which binds the project, by its remote, to the
shared daemon. The window says so once: "This project's journal, maps and team feed are on the
shared daemon at …; your sessions and sign-ins stay here."

From then on, for this project:

- **One context.** Every journal, map and flowchart call of your sessions and of your delegates'
  MCP tools goes to the shared daemon, as your member. Entries and map nodes record their member,
  and the dashboard shows `@alice` beside them. Nothing of the project is written to a journal on
  your machine.
- **The shared daemon away.** A call fails, saying why: "the shared daemon at … is not reachable
  (…): nothing was written". It is never written locally instead, so the context never forks. It
  works again as soon as the shared daemon is back.
- **A wrong token.** The window says "The shared daemon at …: not connected: the shared daemon
  answered 401 …", and nothing is written.
- **The team feed.** A plan you approve in your window goes to the shared daemon. A specification
  you write and a todo you close are seen there as they are written. The shared daemon sends each
  one to every colleague's local daemon bound to the project. Each tells its own open sessions of
  the project, but not the one it came from, as `[callback:team:<kind>]`, named by member
  ("alice/…"), waking or waiting as the team's policy says.
- **The dashboard.** `multitool dashboard` in the clone, or the window's Dashboard, shows the
  shared journal and maps, a colleague's new entry coming without a reload.
- **Settings > Team.** For an admin, it is the shared daemon's team. A member who is no admin is
  refused it.

`multitool graph export` and `multitool dashboard snapshot` read a local journal. In a bound
project they refuse and name the shared daemon that holds it (journal#2290).

A project you open without `MULTITOOL_DAEMON_URL` keeps its own local journal, as on a machine with
no team. Telegram, the clipboard, the file picker and chat dumps are your machine's, as ever.

## Settings > Team

An admin's window edits the team, for a bound project on the shared daemon itself:
- `a` adds a member and `A` adds an admin. The token is shown once in a box, and is gone when the
  box closes.
- `x` removes a member.
- `p` adds a served project by its remote.
- Space on a feed kind turns it wake → wait → off.
- `r` asks again.

These keys write the same files as the commands above.

## Also built

- **Keep-alive.** The shared daemon pings each link's WebSocket every 30 s
  (`MULTITOOL_REMOTE_PING_SECS`). A proxy such as Cloudflare closes a silent socket after 100 s;
  the pings keep a quiet link open.

Proven on 2026-12-05 behind a real proxy, on the site's server behind nginx and Cloudflare, with
nothing signed in there (journal#2278). alice's and bob's windows, each on their own local daemon,
were bound over wss. Then:
- alice's entry was kept on the server, signed alice, and bob's session read it;
- no local journal was written;
- a plan alice approved woke bob's agent;
- bob's dashboard showed alice's entry;
- a link stayed open past 160 s of quiet;
- with the shared daemon stopped, a write failed in 5 s with the reason, and worked again once it
  was back;
- an unknown token was told as a 401.
