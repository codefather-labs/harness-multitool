export const COMPILERS_DONE_MARKER = "LINUXBOX_COMPILERS_READY";
export const COMPILERS_SCRIPT_NAME = "install_compilers.sh";

export const ALPINE_COMPILER_PACKAGES = [
  "build-base",
  "cmake",
  "pkgconf",
  "openssl-dev",
  "sqlite-dev",
  "zlib-dev",
  "go",
  "rust",
  "cargo",
  "git",
  "ripgrep",
  "tmux",
  "sqlite",
  "jq",
  "curl",
  "wget",
  "python3",
  "nano",
  "htop",
  "file"
] as const;

export const DEBIAN_CORE_COMPILER_PACKAGES = [
  "gcc",
  "g++",
  "make",
  "libc6-dev",
  "cmake",
  "pkg-config",
  "libssl-dev",
  "libsqlite3-dev",
  "zlib1g-dev",
  "git",
  "ripgrep",
  "tmux",
  "sqlite3",
  "jq",
  "curl",
  "wget",
  "python3",
  "nano",
  "htop",
  "file"
] as const;

export const DEBIAN_GO_PACKAGES = ["golang-go"] as const;
export const DEBIAN_RUST_PACKAGES = ["rustc", "cargo"] as const;

export function buildCompilersVerifyScript(): string {
  return `mkdir -p /tmp/linuxbox_dev_verify
cd /tmp/linuxbox_dev_verify

cat <<'EOF' > test_c.c
#include <stdio.h>
#include <openssl/crypto.h>
#include <sqlite3.h>
#include <zlib.h>
int main(void) {
  printf("[C+LIBS OK] %s | sqlite %s | zlib %s\\n",
         OpenSSL_version(OPENSSL_VERSION), sqlite3_libversion(), zlibVersion());
  return 0;
}
EOF
gcc test_c.c $(pkg-config --cflags --libs openssl sqlite3 zlib) -o test_c
./test_c

cat <<'EOF' > test_cpp.cpp
#include <iostream>
#include <numeric>
#include <vector>
int main() {
  std::vector<int> v{1, 2, 3, 4, 5};
  std::cout << "[C++17 OK] sum=" << std::accumulate(v.begin(), v.end(), 0) << std::endl;
  return 0;
}
EOF
g++ -std=c++17 test_cpp.cpp -o test_cpp
./test_cpp

cat <<'EOF' > test_go.go
package main
import (
  "fmt"
  "runtime"
)
func main() {
  fmt.Printf("[GO OK] %s %s/%s\\n", runtime.Version(), runtime.GOOS, runtime.GOARCH)
}
EOF
GOCACHE=/tmp/gocache go build -o test_go test_go.go
./test_go

cat <<'EOF' > test_rs.rs
fn main() {
  println!("[RUST OK] compiled native binary");
}
EOF
rustc test_rs.rs -o test_rs
./test_rs

cargo --version
cmake --version | head -n 1
make --version | head -n 1
rg --version | head -n 1
tmux -V
sqlite3 --version | head -n 1
jq --version
git --version
python3 --version
printf "\\n%s\\n" "${COMPILERS_DONE_MARKER}"
`;
}

export function buildCompilersSuiteScript(mode: "alpine" | "debian" | "auto" = "auto"): string {
  const alpineBlock = `$SUDO apk update
  $SUDO apk add --no-cache -X https://dl-cdn.alpinelinux.org/alpine/v3.24/community ${ALPINE_COMPILER_PACKAGES.join(" ")}`;
  const debianBlock = `$SUDO sh -c 'DEBIAN_FRONTEND=noninteractive apt-get update && apt-get install -y --no-install-recommends ${DEBIAN_CORE_COMPILER_PACKAGES.join(" ")} && apt-get clean && apt-get install -y --no-install-recommends ${DEBIAN_GO_PACKAGES.join(" ")} && apt-get clean && apt-get install -y --no-install-recommends ${DEBIAN_RUST_PACKAGES.join(" ")} && apt-get clean'`;

  const installBlock =
    mode === "alpine"
      ? alpineBlock
      : mode === "debian"
        ? debianBlock
        : `if command -v apt-get >/dev/null 2>&1; then
  ${debianBlock}
elif command -v apk >/dev/null 2>&1; then
  ${alpineBlock}
else
  echo "No apt-get/apk found"
  exit 1
fi`;

  return `#!/bin/sh
set -e
SUDO=""
if [ "$(id -u)" != "0" ]; then SUDO="sudo"; fi
$SUDO mount -o remount,size=85% / 2>/dev/null || true

${installBlock}

${buildCompilersVerifyScript()}`;
}

export function buildCompilersSuiteCommand(): string {
  return `sh /shared/${COMPILERS_SCRIPT_NAME}\n`;
}
