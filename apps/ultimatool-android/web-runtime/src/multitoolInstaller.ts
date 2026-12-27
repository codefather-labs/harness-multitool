export const MULTITOOL_INSTALL_URL = "https://harness-multitool.dev/install.sh";

export const MULTITOOL_DONE_MARKER = "LINUXBOX_MULTITOOL_READY";

export const MULTITOOL_PREREQ_PACKAGES = [
  "curl",
  "ca-certificates",
  "tar",
  "bash"
] as const;

export function buildMultitoolInstallCommand(): string {
  const sudoPrefix = `$([ "$(id -u)" = 0 ] || echo sudo)`;
  const glibcGuard =
    `if ! ldd --version 2>&1 | grep -qiE 'glibc|gnu libc'; then echo "Harness Multitool requires Debian (glibc >= 2.31); switch to Debian 13 in Space -> Distros"; false; fi`;
  const ensurePrereqs =
    `if ! command -v curl >/dev/null 2>&1 || ! command -v tar >/dev/null 2>&1 || ! command -v bash >/dev/null 2>&1 || [ ! -f /etc/ssl/certs/ca-certificates.crt ]; then ${sudoPrefix} sh -c 'DEBIAN_FRONTEND=noninteractive apt-get update && apt-get install -y --no-install-recommends ${MULTITOOL_PREREQ_PACKAGES.join(" ")}'; fi`;
  const runInstaller =
    `curl --proto '=https' --tlsv1.2 -sSf ${MULTITOOL_INSTALL_URL} | sh -s -- --no-service`;
  const wirePath =
    `export PATH="$HOME/.local/bin:/usr/local/bin:$PATH"; (grep -q '.local/bin' ~/.bashrc 2>/dev/null || echo 'export PATH="$HOME/.local/bin:/usr/local/bin:$PATH"' >> ~/.bashrc); (grep -q '.local/bin' ~/.profile 2>/dev/null || echo 'export PATH="$HOME/.local/bin:/usr/local/bin:$PATH"' >> ~/.profile)`;
  const verifyCmd =
    `multitool --version && printf "\\n%s\\n" "${MULTITOOL_DONE_MARKER}"`;

  return [glibcGuard, ensurePrereqs, runInstaller, wirePath, verifyCmd].join(" && ") + "\n";
}
