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

## Live Bidirectional Chat, Full Harness Communication Visuals, Attachments & Commercial UX (CON-247)

- **Real Daemon Execution & Rich Activity Telemetry (`chat_send`, `chat_stop`, `chat_answer`, `chat_poll_events`, `authorized_models`, `live_sessions`, `project_session_messages`):**
  - New chats and closed/historical project sessions open directly in Ultimatool's persistent `multitool-daemon` conversation window with live streaming of `thinking`, `text`, `tool_call`, `hook`, `callback`, `ask`, `error`, and `turn_finished` events.
  - Sessions already open in a live `multitool` TUI window automatically route messages through `/conversations` `deliver_user` (with `agent_send` fallback for older daemons) and live-tail the session transcript + live `activity` telemetry (`Thinking…`, `Running <tool>…`, `Typing…`, token usage) while preserving optimistic `u-opt-*` user sends so messages never disappear.
- **Full Harness Communication Visuals (`apps/ultimatool/src/components/ChatCards.tsx`):**
  - **Expandable Commercial Tool Call Cards:** show every tool call with status (`running`/`done`/`error`/`denied`), compact summary, expandable JSON `Input` / `Output` panes, approval source (`once`/`always`), and quick jump to Mind Maps / Flowcharts for map-mutating tools.
  - **Framed Hook & Callback Cards:** color-coded cards for `HOOK` (`pre_send`/`post_turn`), `CALLBACK`, `MONITOR`, `AGENT`, `TELEGRAM`, `VOICE`, `PIPELINE`, `NOTICE`, `VERIFICATION PASS`, `COMPACTION`, and `ERROR`.
  - **Collapsible `Thought process` & Live Activity Bar:** animated pulse strip for active `Thinking…` / `Running <tool>…` / `Typing…` phases plus expandable reasoning blocks.
- **Image & File Attachments:** attach via Paperclip picker (`pick_attachments`), `Ctrl+V` clipboard screenshot paste (`save_clipboard_image`), or drag-and-drop; preview thumbnails with full-screen Lightbox and forward file paths directly to the agent.
- **Commercial Sidebar & Export UX:** date-grouped sidebar (`Pinned`, `Today`, `Yesterday`, `Last 7 days`, `Older`), live search, Pin/Unpin, inline Rename, collapsible sidebar, per-message Copy & `.md` export, and multi-select batch `.md` export.
- **Full `multitool` Dashboard & Settings Parity + CLI Visual QA:** all 6 live dashboard tabs (`Updates` 3D helix graph, `Journal`, `Mind maps` 3D galaxy, `Flowcharts` live SVG, `Games`, `Agents`) via same-origin `embed=shell` proxy (zero duplicate navbars), all 16 Settings tabs with custom `<SelectMenu />` (0 native `<select>`), and an interactive headless Chrome CLI visual QA suite (`cd apps/ultimatool && npm run qa:screenshots` -> `target/qa/desktop/`).

## Harness Ultimatool v2 — AGY Engineering UI, Inline Visual Maps & CLI Self-Debugging (CON-248)

- **Approved v2 Visual Reference Library (`docs/design/desktop-v2/`):** 7 owner-approved concepts (`01-chat-workspace-dark.jpg` through `07-settings-control-center.jpg`) establishing the Matte Graphite Dark (`#0d0f12` / `#12151a` / `#161a21` / `#6366f1`) & Daylight Alabaster Light (`#f8f9fb` / `#f1f3f6` / `#ffffff` / `#4f46e5`) design system with the signature engineering dot grid (`.dot-canvas`).
- **AGY Shell, `⌘K` Command Palette & Grouped 16-Tab Settings Control Center:** 44px top bar with centered `⌘K` fuzzy Command Palette (`CommandPalette.tsx`), single 48px far-left icon rail, and grouped Settings sidebar (`CORE`, `INTERFACE`, `WORKSPACE`) with toggle switches and zero native `<select>` elements.
- **Inline Live Flowcharts & Radial Mind Maps in Chat:** `project_map_preview` streams live map nodes/edges from `multitool-daemon` into `InlineMapCard.tsx` right inside the chat stream, with one-click `Open Full Canvas ↗` / `Open 3D Galaxy ↗` jumps to the seamlessly themed (`body.embed-shell`) live Dashboard canvases.
- **CLI Visual Self-Debugging & Live State Control:**
  ```bash
  # Render PNG screenshots of every v2 screen (or a specific view/theme/state)
  multitool desktop screenshot --view all --theme both --out target/qa/desktop-v2

  # Query or mutate a live Ultimatool window started with MULTITOOL_DEBUG_MODE=1
  multitool desktop state --port 40729
  multitool desktop state --port 40729 --set '{"action":"switch_tab","tab":"flowcharts","theme":"light"}'
  ```

## Simultaneous Bidirectional Co-Editing (`multitool` TUI + Harness Ultimatool, CON-249)

- **Open the Same Conversation in Both Windows Simultaneously:** Open any conversation in `multitool` (TUI) and **Harness Ultimatool** (Desktop) in either order. `DaemonHost` keeps a single `Session` writer (preserving `CON-77` monotonic log numbering) and attaches the second window as a live shared mirror (`op: "resume"` with `"shared": true`, `chat_attach`).
- **Real-Time Two-Way Sync:** Messages sent from either `multitool` or Ultimatool run as real `Event::UserMessage` turns and stream token-by-token (`thinking`, `text`, `tool_call`, `hook`, `callback`, `ask`, `ask_withdrawn`, `ended`) to both windows simultaneously (`Live · Shared`). Answering a permission/plan/protocol card or clicking Stop on one side immediately updates the other, and closing the original owner window seamlessly promotes the surviving window.

## Native Cross-Platform Computer Use (`computer_*`, CON-250)

- **Default Across `multitool` & Harness Ultimatool:** Six compact MCP tools (`computer_displays`, `computer_windows`, `computer_read`, `computer_screenshot`, `computer_act`, `computer_wait`) are built in by default across all 5 adapters and the own loop, backed by `crates/computer-use` inside `multitool-daemon`.
- **Hybrid Accessibility + Annotated Vision:** `computer_read` yields semantic OS Accessibility refs `[u1]..[uN]` (`AXUIElement` on macOS, `UIAutomation` on Windows, `AT-SPI2` on Linux), while `computer_screenshot` renders logical-coordinate PNGs (default width 1280) with subtle x/y coordinate ruler grids, Set-of-Mark `[u1]..[uN]` overlays, region crop zoom, and a red last-click crosshair.
- **Safety, Window Lock & Emergency Kill-Switch:** `computer_act` is gated by `Capability::Command`, supports optional `window_lock` boundaries and `auto_screenshot: true`, and can be halted instantly via `multitool computer stop` or **Settings > Tools → Emergency Stop** in Harness Ultimatool.

## Local Self-Rebuild & Auto-Resume Hot-Reload (CON-251)

Agents iterating on **Harness Ultimatool** can rebuild and hot-swap the desktop binary locally without restarting `multitool-daemon` or disrupting other open `multitool` sessions:

- **One-Shot Relaunch Handoff (`<data_dir>/ultimatool-relaunch.json`):** `harness_desktop_bridge::{write_relaunch_state, take_relaunch_state, notify_relaunch_callback}` writes and atomically consumes (delete-on-read, 120 s TTL) `{ project_root, session_id, active_tab, theme, callback_url, created_at_ms }`. On startup, Ultimatool auto-opens `project_root`, restores `theme`/`active_tab`, selects & attaches `session_id` via CON-249 shared mirroring, and posts `[callback:ultimatool-reload]` to `callback_url`. Normal cold starts with no handoff file remain 100% zero-auto-scan (CON-246).
- **CLI Runner (`multitool desktop reload`):** Rebuilds `apps/ultimatool` (`npm run build` + `cargo build --release`, or `--install-deb` for `.deb` packaging, or `--no-build` for instant relaunch). Build failures leave the running Ultimatool window untouched and report the error to `callback_url`; successful builds write the handoff, stop only `harness-ultimatool`, and launch the fresh binary detached.
- **MCP Tool (`ultimatool_reload`):** Exposed eagerly on the `harness` MCP server (gated by `Capability::Command`) so an agent running inside Ultimatool or TUI can trigger a full local rebuild, hot-swap, and automatic session re-attach in one call.
