# Contributing to Harness Multitool & Harness Ultimatool

Thank you for your interest in contributing! This repository is a plugin-first Rust workspace hosting both the **multitool** Terminal TUI / daemon and the **Harness Ultimatool** native Tauri v2 desktop application.

## Repository Layout

- `crates/core`, `crates/api`, `crates/session`, `crates/daemon` — core agent loop, event bus, MCP host, pipelines, Verifier Gates (`CON-244`), and background daemon.
- `crates/frontend-tui`, `crates/cli` — Terminal UI and CLI entry point.
- `crates/backend-*`, `crates/provider-*` — delegate adapters (Claude Code, Codex, Antigravity, OpenCode) and own-loop providers (Anthropic, OpenAI, Ollama).
- `crates/desktop-bridge` — pure-Rust bridge shared by Harness Ultimatool Desktop (GTK/WebKit-free).
- `apps/ultimatool/` — Harness Ultimatool Tauri v2 shell + React 19 / TypeScript / Vite frontend.
- `apps/ultimatool-site/` — Rust (`actix-web`) website for [ultimatool.dev](https://ultimatool.dev).
- `assets/prompts/` — 3-tier externalized harness prompt library (`strong` / `medium` / `weak`).
- `docs/` — specifications (`docs/spec/`), ADRs (`docs/decisions/`), and feature guides.

## Local Verification Gate

Before opening a pull request, run:

```bash
# 1. Rust workspace lint & tests
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 2. Documentation & journal consistency
cargo run -p multitool -- docs check

# 3. Harness Ultimatool Desktop frontend (when touching apps/ultimatool/)
cd apps/ultimatool && npm ci && npm run test && npm run build

# 4. ultimatool.dev site (when touching apps/ultimatool-site/)
cargo test --manifest-path apps/ultimatool-site/Cargo.toml
```

## Pull Request Guidelines

1. Keep changes focused and reference relevant spec IDs (`CON-*`, `INV-*`, `IF-*`) where applicable.
2. Add unit and/or integration tests for every new behavior or bug fix.
3. Update `docs/` whenever you change user-facing tools, modes, or specifications, and confirm `multitool docs check` passes.
