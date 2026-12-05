#!/bin/bash
# A shared multitool daemon on a server, for its live run (CON-225 of harness-multitool, journal#2222):
# run as root on the server, repeatable. It touches only its own: the user harnessmt-team (no sudo,
# no password), /opt/harness-multitool-team, the unit harness-multitool-team.service, and a test
# project under that user's home. nginx is not touched here.
#   bash team-server-setup.sh <multitool binary> [remote port, 7070]
set -euo pipefail
binary="${1:?usage: team-server-setup.sh <multitool binary> [port]}"
port="${2:-7070}"
user=harnessmt-team
home=/home/$user
opt=/opt/harness-multitool-team
remote="git@example.com:team/demo.git"
[ "$(id -u)" = 0 ] || { echo "setup: run as root" >&2; exit 1; }

id "$user" >/dev/null 2>&1 || useradd --system --create-home --home-dir "$home" --shell /bin/bash "$user"
passwd -l "$user" >/dev/null
install -d -o root -g root -m 0755 "$opt/bin"
install -o root -g root -m 0755 "$binary" "$opt/bin/multitool"

as_user() { sudo -u "$user" -H env HOME="$home" PATH="$home/.local/bin:$opt/bin:/usr/local/bin:/usr/bin:/bin" "$@"; }

# The test project: the server's checkout, named by a remote no one fetches from.
if [ ! -d "$home/srv/demo/.git" ]; then
  as_user mkdir -p "$home/srv/demo"
  as_user git -C "$home/srv/demo" init -q -b main
  as_user sh -c "printf '# demo\nA project for the shared daemon live run.\n' > $home/srv/demo/README.md"
  as_user git -C "$home/srv/demo" add README.md
  as_user git -C "$home/srv/demo" -c user.email=team@localhost -c user.name=team commit -q -m "first"
  as_user git -C "$home/srv/demo" remote add origin "$remote"
fi
as_user multitool team project "$remote" "$home/srv/demo"

cat >/etc/systemd/system/harness-multitool-team.service <<UNIT
# A shared multitool daemon (CON-225 of harness-multitool): windows connect through nginx's
# /team/daemon/ws to 127.0.0.1:$port. Written by team-server-setup.sh.
[Unit]
Description=harness-multitool shared daemon (team)
After=network.target

[Service]
User=$user
Group=$user
Environment=HOME=$home
Environment=PATH=$home/.local/bin:$opt/bin:/usr/local/bin:/usr/bin:/bin
Environment=MULTITOOL_REMOTE_PORT=$port
Environment=MULTITOOL_AGENT_SCOPES=0
WorkingDirectory=$home
ExecStart=$opt/bin/multitool daemon
Restart=on-failure
RestartSec=3
MemoryMax=2G
NoNewPrivileges=true
PrivateTmp=true
ProtectSystem=full

[Install]
WantedBy=multi-user.target
UNIT
systemctl daemon-reload
echo "setup: done. Members: sudo -u $user -H env HOME=$home $opt/bin/multitool members add <name>; then systemctl enable --now harness-multitool-team"
