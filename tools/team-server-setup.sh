#!/bin/bash
# A shared multitool daemon on a server (CON-225 as amended, journal#2254): run as root, repeatable.
# It touches only its own: the user harnessmt-team (no sudo, no password), /opt/harness-multitool-team,
# the unit harness-multitool-team.service, and the served project's context. Nothing signs in here.
# nginx is not touched here.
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

# The project served by its remote alone (CON-225 as amended, journal#2254): no checkout, no
# session and no vendor sign-in run here; members' own daemons bind their clones to it.
as_user multitool team project "$remote"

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
