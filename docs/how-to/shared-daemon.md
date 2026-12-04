# A shared daemon for a team

One multitool daemon on the project's server, and each developer's window connected to it
(CON-225, [ADR 0032](../decisions/0032-shared-daemon.md)). This page covers what is built: the
connection, its members, their worktrees, the team feed and Telegram per member. A server profile
and sign-in per member are still to come: until then every member's agents run on the server's own
Claude Code and Codex sign-in.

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

   Only each token's SHA-256 is kept. `multitool members remove bob` refuses bob's token from his
   next connection.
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
   [Telegram](../telegram.md)). Each member sends `/id` to the bot, and an admin binds it:

   ```sh
   multitool members telegram alice 123456789
   multitool members telegram bob 987654321    # `none` unbinds
   ```

   A member's messages and voice notes reach only their own sessions, and their sessions' plans
   and words go only to their chat; a plan's buttons answer only for its member. Only an admin
   gets the Service menu (/restart, /reload, /open, /new, /exit, /dashboard). A user on
   `allowed_users` who is no member is the server's own: they reach the sessions of no member.

## On each developer's machine

```sh
multitool remote login https://dev.example.com      # paste the token; kept in ~/.harness/remotes.toml (0600)
cd ~/code/app                                       # a clone of the project: its remote names it
MULTITOOL_DAEMON_URL=https://dev.example.com multitool
```

Or give the token in `MULTITOOL_DAEMON_TOKEN`. The window says "Connected to the shared daemon at
…". With a wrong token it keeps trying and says why in its reconnecting toast; it never runs its
conversations itself instead. Plain `http` is refused except to this machine.
