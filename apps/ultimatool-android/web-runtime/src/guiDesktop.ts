export type DesktopEnvironment = "openbox" | "xfce";

export const GUI_READY_MARKER = "LINUXBOX_GUI_STARTED";

export const ALPINE_OPENBOX_PACKAGES = [
  "xorg-server",
  "xf86-video-fbdev",
  "xf86-input-evdev",
  "xinit",
  "openbox",
  "tint2",
  "xterm",
  "xsetroot",
  "font-dejavu"
] as const;

export const ALPINE_XFCE_PACKAGES = [
  "xorg-server",
  "xf86-video-fbdev",
  "xf86-input-evdev",
  "xinit",
  "xfce4",
  "xfce4-terminal",
  "dbus",
  "font-dejavu"
] as const;

export const DEBIAN_OPENBOX_PACKAGES = [
  "xserver-xorg-core",
  "xserver-xorg-video-fbdev",
  "xserver-xorg-input-evdev",
  "xinit",
  "openbox",
  "tint2",
  "xterm",
  "pcmanfm",
  "x11-xserver-utils",
  "fonts-dejavu-core"
] as const;

export const DEBIAN_XFCE_PACKAGES = [
  "xserver-xorg-core",
  "xserver-xorg-video-fbdev",
  "xserver-xorg-input-evdev",
  "xinit",
  "xfce4",
  "xfce4-terminal",
  "dbus-x11",
  "fonts-dejavu-core"
] as const;

export function buildFbdevConfigCommand(): string {
  const conf =
    'Section \\"Device\\"\\n  Identifier \\"LinuxBoxFB\\"\\n  Driver \\"fbdev\\"\\n  Option \\"fbdev\\" \\"/dev/fb0\\"\\nEndSection\\nSection \\"ServerFlags\\"\\n  Option \\"DontVTSwitch\\" \\"true\\"\\nEndSection\\n';
  return `$([ "$(id -u)" = 0 ] || echo sudo) sh -c 'mkdir -p /etc/X11/xorg.conf.d && printf "${conf}" > /etc/X11/xorg.conf.d/10-fbdev.conf'`;
}

export function buildDesktopInstallCommand(
  env: DesktopEnvironment,
  distro: "alpine" | "debian" | "auto" = "auto"
): string {
  const alpinePkgs = env === "openbox" ? ALPINE_OPENBOX_PACKAGES : ALPINE_XFCE_PACKAGES;
  const debianPkgs = env === "openbox" ? DEBIAN_OPENBOX_PACKAGES : DEBIAN_XFCE_PACKAGES;

  const alpineCmd = `apk update && apk add --no-cache -X https://dl-cdn.alpinelinux.org/alpine/v3.24/community ${alpinePkgs.join(" ")}`;
  const debianCmd = `$([ "$(id -u)" = 0 ] || echo sudo) sh -c 'DEBIAN_FRONTEND=noninteractive apt-get update && apt-get install -y --no-install-recommends ${debianPkgs.join(" ")}'`;

  if (distro === "alpine") return `${alpineCmd}\n`;
  if (distro === "debian") return `${debianCmd}\n`;
  return `if command -v apt-get >/dev/null 2>&1; then ${debianCmd}; elif command -v apk >/dev/null 2>&1; then ${alpineCmd}; else echo "No apt-get/apk found"; false; fi\n`;
}

export function buildDesktopLaunchCommand(env: DesktopEnvironment): string {
  const sessionBin = env === "openbox" ? "openbox-session" : "startxfce4";
  const xinitBody =
    env === "openbox"
      ? `#!/bin/sh\\nxsetroot -solid '#1e293b' 2>/dev/null || true\\ntint2 >/tmp/tint2.log 2>&1 &\\nxterm >/tmp/xterm.log 2>&1 &\\nexec openbox-session\\n`
      : `#!/bin/sh\\nxsetroot -solid '#2c0e24' 2>/dev/null || true\\nexec dbus-launch --exit-with-session startxfce4\\n`;
  const sudoPrefix = `$([ "$(id -u)" = 0 ] || echo sudo)`;
  const waitX0 = `i=0; while [ ! -S /tmp/.X11-unix/X0 ] && [ $i -lt 40 ]; do sleep 0.5; i=$((i+1)); done`;
  return [
    buildFbdevConfigCommand(),
    `if ! command -v ${sessionBin} >/dev/null 2>&1; then ${buildDesktopInstallCommand(env, "auto").trim()}; fi`,
    `printf "${xinitBody}" > ~/.xinitrc`,
    `chmod +x ~/.xinitrc`,
    `${sudoPrefix} pkill -TERM Xorg 2>/dev/null || true`,
    `${sudoPrefix} rm -f /tmp/.X0-lock /tmp/.X11-unix/X0 2>/dev/null || true`,
    `printf "\\n%s:%s\\n" "${GUI_READY_MARKER}" "${env}"`,
    `${sudoPrefix} sh -c 'nohup /usr/bin/Xorg :0 -nolisten tcp -novtswitch -sharevts >/tmp/xorg.log 2>&1 </dev/null &'`,
    waitX0,
    `DISPLAY=:0 nohup sh ~/.xinitrc >/tmp/gui.log 2>&1 </dev/null &`
  ].join(" && ") + "\n";
}

export function buildDesktopStopCommand(): string {
  return `pkill -TERM Xorg 2>/dev/null || pkill -TERM openbox 2>/dev/null || pkill -TERM xfce4-session 2>/dev/null || true\n`;
}
