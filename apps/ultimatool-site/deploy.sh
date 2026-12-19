#!/usr/bin/env bash
# Builds ultimatool-site inside rust:1-bookworm (glibc 2.36, compatible with Ubuntu 24.04 Vultr)
# and deploys it to 95.179.242.74:/opt/ultimatool.dev.
set -euo pipefail
cd "$(dirname "$0")"

cargo test

docker run --rm \
  -v "$PWD:/src" \
  -w /src \
  rust:1-bookworm \
  cargo build --release --target-dir target-linux

ls -lh target-linux/release/ultimatool-site
echo "Built glibc-compatible binary at apps/ultimatool-site/target-linux/release/ultimatool-site"
