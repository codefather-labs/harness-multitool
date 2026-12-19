# Harness Ultimatool — Native Desktop Application (CON-243)

**Harness Ultimatool** (`apps/ultimatool/`) is the official cross-platform native desktop edition of `harness-multitool` for **macOS** (`.dmg`), **Windows** (`.msi` / `.exe`), and **Linux** (`.AppImage` / `.deb`), inspired by the **Ultimatool constellation** (7-star amber-and-cyan `"U"` emblem).

## Architecture (Zero Duplicated Logic)

- **`crates/desktop-bridge/`** — Pure-Rust workspace crate (zero GTK/WebKit dependencies, tested on every CI host via `cargo test -p harness-desktop-bridge`). Wraps `harness-daemon::client::Client`, `harness-session::message_hooks`, and `harness-session::protocols` for daemon status, Built-In Native Project Dashboard aggregation, Knowledge Graph snapshots, Message Hooks CRUD, Protocol listing, session RPCs, Chrome Bridge status, monitors, and an env-gated debug router (`MULTITOOL_DEBUG_MODE=1`).
- **`apps/ultimatool/src-tauri/`** — Thin Tauri v2 native shell (`dev.ultimatool.harness`) exposing `crates/desktop-bridge` commands to the WebView. Excluded from the root Cargo workspace default members so CLI/daemon builds remain GTK-free.
- **`apps/ultimatool/src/`** — React 19 + TypeScript + Vite 6 + Vitest UI implementing:
  - **Dark (Obsidian Starlight)**, **Light (Daylight Alabaster)**, and **System** (`prefers-color-scheme`) themes (`src/styles/tokens.css`, `src/lib/theme.ts`).
  - **Launch Splash & Startup Home** (`CON-224` feature slideshow, filterable Recent Sessions across all 5 adapters).
  - **Main Multi-Tab Workspace** (`Antigravity`, `Claude Code`, `Codex`, `OpenCode`, `Ollama` + own loop, diffs, framed `HOOK` / `CALLBACK` / `PROTOCOL` cards, docked composer, live Mind Map + Journal inspector).
  - **Built-In Native Project Dashboard** embedded directly inside Harness Ultimatool (KPIs, 3-column Journal Kanban `Pending` / `In Progress` / `Verified`, live daemon activity feed, interactive mini-graph, optional Public Tunnel toggle — zero external Chrome tab required).
  - **Interactive Knowledge Graph** (`Flowchart`, `Mind Map`, `Journal` views with zoomable Bezier SVG canvas and detail drawer).
  - **All Interactive Overlays & 8-Kind Notifications** (`PermissionModal`, `LeaveModal` CON-181, `PlanAskModal`, `ChatEditorModal` CON-189, `OrchestraRoomPanel` CON-203, all 8 `InboundKind` toast/card variants + status banners).
  - **16-Section Settings Control Center** (`Provider` + 3-tier `Prompt Load`, `Tools` Chrome Bridge + MCP Sync, `Telegram` Master-Slave Failover Mesh CON-241, `Theme`, `Journal` SQLite/Postgres/Neo4j + GitHub/ClickUp/Jira/Asana, `Games` Texas Hold'em, `Pipelines`, plus live **Message Hooks Manager** CON-242).

## Visual Reference Library

All 12 approved visual design mockups live in `docs/design/desktop/`:
`01-main-workspace.jpg` through `12-ultimatool-splash-screen.jpg`.

## Local Development & Verification

```bash
# Pure-Rust daemon bridge integration tests (no GTK needed)
cargo test -p harness-desktop-bridge

# Frontend unit & component tests + production build
cd apps/ultimatool
npm install
npm run test
npm run build

# Run native Tauri v2 desktop app (requires WebKitGTK 4.1 on Linux, Xcode on macOS, WebView2 on Windows)
npx @tauri-apps/cli@2 dev
```

## Cross-Platform Release CI

`.github/workflows/release-desktop.yml` builds native `.dmg`, `.msi`, and `.AppImage`/`.deb` installers via `tauri-apps/tauri-action` on `macos-15`, `windows-latest`, and `ubuntu-24.04`.

## Terminal Verifier-Subagent Gate Parity (CON-244)

Harness Ultimatool surfaces live CON-244 Verifier Gate state directly from `multitool-daemon` via `harness_desktop_bridge::verifier_gate_status` and the `verifier_gate_status` Tauri IPC command:
- **Workspace:** sibling Verifier tabs display a `VERIFIER` badge, and the right inspector renders a live **Verifier Gate Card** (`VERIFY GATE · R{n}`, phase pill, protocol name, defect list, and exclusive close-handle indicator) in both Dark & Light themes.
- **Built-In Native Project Dashboard:** shows an active Verifier Gate status strip across the top of the Kanban view.
- **Interactive Knowledge Graph:** renders terminal `verify` gate nodes on the Flowchart canvas.

## Unified Releases & `ultimatool.dev` (CON-245)

- **Unified Atomic Releases (`.github/workflows/release.yml`):** Every `v<version>` GitHub Release (`--latest`) atomically ships CLI bundles, Chrome Extension, and Harness Ultimatool Desktop installers (`.dmg`, `.msi`, `-setup.exe`, `.AppImage`, `.deb`) with per-file `.sha256` checksums.
- **Official Rust Website (`apps/ultimatool-site/`):** Standalone `actix-web` server for `ultimatool.dev` featuring Obsidian Starlight (Dark) + Daylight Alabaster (Light) themes, interactive Desktop Showcase, cache-busted static assets (`/static/app.css?v=<hash>`, `/static/app.js?v=<hash>`), and OS-aware downloads hydrated live from `/api/latest`.

## Classic LLM Chat UX & Explicit `.harness` Project Attachment (CON-246)

- **Zero Mocks:** Harness Ultimatool launches directly into a clean classic LLM chat workspace (left Projects/Chats sidebar, adapter selector, `Chat | Plan | Debug` mode bar, centered empty state, bottom-pinned composer) with no splash screen and no hardcoded demo data.
- **Explicit `Open Project`:** Ultimatool never auto-scans or auto-loads `multitool` projects on startup. Clicking **Open Project** opens the native folder picker (`pick_project_folder` via `rfd`) and inspects the selected directory with `harness_desktop_bridge::inspect_project`, automatically activating its `.harness` contract (`journal`, `maps`, `hooks`, `protocols`) shared seamlessly with `multitool` CLI.
- **Live Project Conversation & Transcript Sync:** Opening a project automatically populates the `CHATS` sidebar with its real `multitool` conversations (`project_sessions` + `project_session_messages` with bounded head+tail reads safe on 100+ MB logs) and renders the selected conversation's transcript.
- **Linux `.deb` AppStream Metadata:** `tauri.conf.json` bundles `metainfo/dev.ultimatool.harness.metainfo.xml` (`DeveloperTool`, `Section: devel`) for Linux software centers.
- **Honest Empty States:** Project Dashboard and Knowledge Graph display clean empty states with an **Open Project** CTA until a `.harness` project is explicitly attached.

## Live Bidirectional Chat, Streaming & Commercial Markdown UX (CON-247)

- **Real Daemon Execution (`chat_send`, `chat_stop`, `chat_answer`, `chat_poll_events`, `authorized_models`, `live_sessions`):**
  - New chats and closed/historical project sessions open directly in Ultimatool's persistent `multitool-daemon` conversation window with live streaming of `thinking`, `text`, `tool_call`, `ask`, `error`, and `turn_finished` events.
  - Sessions already open in a live `multitool` TUI window automatically route messages through `/conversations` `deliver_user` (`label: "ultimatool"`) and live-tail the session transcript so responses appear seamlessly inside Ultimatool (`Live in TUI` badge).
  - Clean sidebar titles automatically strip internal harness prefixes (`[from the harness]`, `[callback:`, `[agent:`) and surface live emerald indicators, adapter badges, and relative timestamps.
- **Commercial Markdown & Composer:** Assistant replies render full GFM Markdown (`react-markdown` + `remark-gfm`) with language-tagged fenced code blocks, one-click Copy buttons, inline code pills, clickable links, tables, blockquotes, compact tool-call pills, inline approval cards (`Allow once` / `Always allow` / `Deny`), Stop button, auto-scroll, and an auto-growing `Enter` / `Shift+Enter` composer.
