export const ALPINE_DEV_PACKAGES = [
  "curl",
  "wget",
  "python3",
  "py3-pip",
  "git",
  "nano",
  "htop",
  "jq",
  "ca-certificates",
  "bash",
  "docker-cli"
] as const;

export const DEBIAN_DEV_PACKAGES = [
  "bash",
  "curl",
  "wget",
  "python3",
  "python3-pip",
  "git",
  "nano",
  "htop",
  "jq",
  "ca-certificates",
  "docker.io",
  "systemd"
] as const;

export const TOOLKIT_DONE_MARKER = "LINUXBOX_TOOLKIT_READY";

export function buildToolkitInstallCommand(mode: "alpine" | "debian" | "auto" = "auto"): string {
  const alpineCmd =
    `apk update && apk add --no-cache -X https://dl-cdn.alpinelinux.org/alpine/v3.24/community ${ALPINE_DEV_PACKAGES.join(" ")}`;
  const debianCmd =
    `$([ "$(id -u)" = 0 ] || echo sudo) sh -c 'DEBIAN_FRONTEND=noninteractive apt-get update && apt-get install -y --no-install-recommends ${DEBIAN_DEV_PACKAGES.join(" ")}'`;
  const verifyCmd =
    `python3 --version && curl --version | head -n 1 && wget --version | head -n 1 && git --version && (docker --version || true) && printf "\\n%s\\n" "${TOOLKIT_DONE_MARKER}"`;

  if (mode === "alpine") return `(${alpineCmd}) && ${verifyCmd}\n`;
  if (mode === "debian") return `(${debianCmd}) && ${verifyCmd}\n`;
  return `if command -v apt-get >/dev/null 2>&1; then ${debianCmd}; elif command -v apk >/dev/null 2>&1; then ${alpineCmd}; else echo "No apk/apt-get found"; false; fi && ${verifyCmd}\n`;
}
