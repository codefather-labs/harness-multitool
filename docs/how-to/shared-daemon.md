# A shared daemon for a team

One multitool daemon on the project's server, and each developer's window connected to it
(CON-225, [ADR 0032](../decisions/0032-shared-daemon.md)). This page covers what is built: the
connection, its members and their worktrees. A server profile and sign-in per member, the team feed
and Telegram per member are still to come.

## On the server

1. Install multitool as on any machine, and run its daemon as a service (`multitool daemon`), for
   the user who holds the project's checkout.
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
4. Fix the port remote windows reach, in the daemon's environment (the service's unit):
   `MULTITOOL_REMOTE_PORT=7070`. The daemon listens there on 127.0.0.1 only, and only while it has
   members; restart it after adding the first one (`multitool daemon restart`).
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

## On each developer's machine

```sh
multitool remote login https://dev.example.com      # paste the token; kept in ~/.harness/remotes.toml (0600)
cd ~/code/app                                       # a clone of the project: its remote names it
MULTITOOL_DAEMON_URL=https://dev.example.com multitool
```

Or give the token in `MULTITOOL_DAEMON_TOKEN`. The window says "Connected to the shared daemon at
…". With a wrong token it keeps trying and says why in its reconnecting toast; it never runs its
conversations itself instead. Plain `http` is refused except to this machine.
