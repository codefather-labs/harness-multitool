<p align="center">
  <img alt="Harness Multitool × Harness Ultimatool — Terminal TUI, Native Desktop App, and Multi-Agent Knowledge Graph" src="docs/design/readme/hero-unified.jpg" width="900">
</p>

<h1 align="center">Harness Multitool × Harness Ultimatool</h1>

<p align="center">
  <strong>One Rust-powered harness for every coding agent — in your Terminal TUI and Native Desktop App.</strong><br>
  Orchestrate Claude Code, Codex, Google Antigravity (<code>agy</code>), OpenCode, and Ollama over a shared Knowledge Graph, Built-In Project Dashboard, Failover Mesh, and harness-enforced Verifier-Subagent Gates.
</p>

<p align="center">
  <a href="https://github.com/codefather-labs/harness-multitool/releases/latest"><img alt="Latest Release" src="https://img.shields.io/github/v/release/codefather-labs/harness-multitool?style=flat-square&color=f59e0b&label=release"></a>
  <a href="https://github.com/codefather-labs/harness-multitool/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/codefather-labs/harness-multitool/ci.yml?branch=main&style=flat-square&label=CI"></a>
  <a href="https://ultimatool.dev"><img alt="Harness Ultimatool Desktop" src="https://img.shields.io/badge/Desktop-ultimatool.dev-38bdf8?style=flat-square"></a>
  <a href="https://harness-multitool.dev"><img alt="Browser TUI Demo" src="https://img.shields.io/badge/Terminal%20TUI-harness--multitool.dev-10b981?style=flat-square"></a>
  <img alt="Platforms" src="https://img.shields.io/badge/platforms-Linux%20%7C%20macOS%20%7C%20Windows-64748b?style=flat-square">
  <img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?style=flat-square">
</p>

<p align="center">
  <a href="#install">Install CLI &amp; Desktop</a> ·
  <a href="#why-harness-multitool">Why Multitool</a> ·
  <a href="#adapters">Adapters</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#documentation">Documentation</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

---

## Why Harness Multitool

Most coding agents lose context on compaction, lock you into a single vendor CLI, and let the same model grade its own homework. **Harness Multitool** (Terminal TUI) and **Harness Ultimatool** (Native Tauri v2 Desktop) solve this with a plugin-first Rust daemon that owns memory, orchestration, and verification boundaries:

- **One Conversation, Five Adapters** — Run unmodified **Claude Code**, **Codex**, **Google Antigravity (`agy`)**, **OpenCode**, and local **Ollama** / API models inside one unified workspace. Switch models mid-session without losing history or project memory ([Adapters](docs/adapters.md), [Delegates](docs/delegates.md)).
- **Pipelines by Design + Verifier-Subagent Gates (CON-226, CON-244)** — Every non-trivial change plans into a linked Knowledge Graph flowchart (`Planning Pipeline`) and executes task-by-task (`Debug Pipeline`). Attach an optional terminal **Verifier-Subagent Gate**: the daemon spawns an independent Verifier in a sibling tab, blocks Implementer self-close with **HTTP 403**, runs a structured A2A rework loop (`pipeline_verify_reject` / `pipeline_verify_resubmit`), and grants exclusive approval (`pipeline_verify_approve`) only to the Verifier ([Pipelines](docs/pipelines.md)).
- **Persistent Knowledge Graph** — Decisions, findings, constraints, todos, mind maps, and live flowcharts live in a structured project journal (`journal_*`, `mindmap_*`, `flowchart_*`) shared across every session and checkout ([Journal](docs/journal.md), [Maps](docs/maps.md)).
- **Native Desktop App (`Harness Ultimatool`)** — Zero-Electron Tauri v2 desktop shell (`macOS`, `Windows`, `Linux`) with Obsidian Starlight Dark & Daylight Alabaster Light themes, **Built-In Native Project Dashboard** (Kanban + KPIs + live activity), Interactive Knowledge Graph, and live Verifier Gate cards ([Desktop](docs/desktop.md), [ultimatool.dev](https://ultimatool.dev)).
- **Behavioral Protocol Message Hooks (CON-242)** — Attach portable behavioral protocols or inline standing rules to `pre-message` and `post-message` hooks across `session`, `project`, and `global` scopes.
- **Native Chrome Extension Bridge (CON-233)** — Control your live authenticated Chrome browser (`chrome_tabs`, `chrome_read`, `chrome_act`, `chrome_eval`, `chrome_screenshot`, `chrome_observe`) from any adapter without headless Playwright flakiness.
- **Self-Healing Telegram & Cross-Machine Agent Mesh (CON-240, CON-241)** — Drive agents and approve plans from Telegram, message agents across Linux/macOS/Windows machines (`agent_send`), and fail over automatically if the Master node goes offline ([Telegram](docs/telegram.md), [Agents](docs/agents.md)).

---

## Install

Every unified GitHub Release (`v<version>`) atomically publishes **CLI binaries**, **Harness Ultimatool Desktop installers**, and the **Chrome Extension** with SHA-256 checksums.

### 1. Terminal TUI & Daemon (`multitool`)

**Linux & macOS:**
```bash
curl --proto '=https' --tlsv1.2 -sSf https://harness-multitool.dev/install.sh | sh
```

**Windows (PowerShell):**
```powershell
irm https://harness-multitool.dev/install.ps1 | iex
```

> No Rust toolchain required. Downloads the prebuilt binary from the [latest Release](https://github.com/codefather-labs/harness-multitool/releases/latest), verifies SHA-256, installs `multitool` to `PATH`, and configures the background daemon service.

### 2. Native Desktop App (`Harness Ultimatool`)

Download the native installer for your OS from the [latest Release](https://github.com/codefather-labs/harness-multitool/releases/latest) or [ultimatool.dev](https://ultimatool.dev):

| Platform | Installer | Notes |
|---|---|---|
| **macOS (Apple Silicon)** | `Harness.Ultimatool_*_aarch64.dmg` | Native WebKit + Tauri v2 shell |
| **Windows (x64)** | `Harness.Ultimatool_*_x64_en-US.msi` / `*-setup.exe` | Native WebView2 + Windows Service daemon |
| **Linux (x86_64)** | `Harness.Ultimatool_*_amd64.AppImage` / `*.deb` | Portable AppImage & Debian/Ubuntu package |

### 3. Quick Start from Source

```bash
git clone https://github.com/codefather-labs/harness-multitool.git
cd harness-multitool
./run.sh            # builds and opens the Terminal TUI (Windows: .\run.ps1)
```

Press `Ctrl+,` inside the TUI to pick your adapter, connect Telegram, configure Message Hooks, or install the Chrome Extension bridge.

---

## Adapters

| Adapter | Mode | Auth & Subscription | Full MCP & Pipelines |
|---|---|---|---|
| **Claude Code** | Native CLI delegate | Vendor CLI sign-in | Yes (`harness` + `mode` MCP) |
| **Codex** | Native CLI delegate | Vendor CLI sign-in | Yes (`harness` + `mode` MCP) |
| **Google Antigravity (`agy`)** | Native CLI delegate (ACP) | Vendor CLI sign-in | Yes (`harness` + `mode` MCP + sibling tabs) |
| **OpenCode** | Native CLI delegate (ACP) | Provider keys / local | Yes (`harness` + `mode` MCP) |
| **Ollama / OpenAI / Anthropic / ChatGPT** | Harness own loop | Local / API keys / OpenAI OAuth | Yes (native own-loop tools) |

---

## Architecture

```mermaid
flowchart LR
    TUI["multitool TUI\n(Terminal / WASM)"] --> Daemon
    Desktop["Harness Ultimatool\n(Tauri v2 Desktop)"] --> Bridge["crates/desktop-bridge"] --> Daemon
    TG["Telegram & Mesh\n(Master-Slave Failover)"] <--> Daemon

    subgraph Daemon["multitool-daemon (Rust)"]
        Sessions["Session Host & Pipelines\n(CON-226 + Verifier Gate CON-244)"]
        Graph["Knowledge Graph\n(Journal + Mind Maps + Flowcharts)"]
        Hooks["Message Hooks & Protocols\n(CON-223 / CON-242)"]
        Chrome["Chrome Bridge & Monitors\n(CON-233 / CON-235)"]
    end

    Daemon --> Delegates["Claude Code · Codex · Antigravity · OpenCode · Ollama"]
```

---

## Authentication & Subscriptions

The harness never collects, proxies, or stores vendor credentials outside your machine:

- **Claude Code, Codex, Google Antigravity (`agy`), and OpenCode** run as unmodified vendor binaries; you sign in through each vendor's own flow ([Delegates](docs/delegates.md), [ADR 0020](docs/decisions/0020-claude-code-delegate.md), [ADR 0033](docs/decisions/0033-agy-delegate.md)).
- **The harness's own loop** uses API keys, local Ollama servers, or vendor-documented open-source OAuth flows ([ADR 0019](docs/decisions/0019-vendor-documented-sign-in.md)).

---

## Documentation

Every specification, invariant, and constraint has a stable ID (`P-…`, `INV-…`, `CON-…`, `IF-…`), checked against the project journal by `multitool docs check`.

| Area | Documents |
|---|---|
| **Core Specs** | [Principles](docs/spec/principles.md) · [Invariants](docs/spec/invariants.md) · [Constraints](docs/spec/constraints.md) · [Interfaces](docs/spec/interfaces.md) · [Roadmap](docs/spec/roadmap.md) |
| **Interfaces** | [Terminal UI](docs/tui.md) · [Harness Ultimatool Desktop](docs/desktop.md) · [Design System](docs/design/README.md) |
| **Workflows & Memory** | [Pipelines & Verifier Gates](docs/pipelines.md) · [Journal](docs/journal.md) · [Maps](docs/maps.md) · [Modes](docs/modes.md) · [Orchestration](docs/orchestration.md) · [Agent Workflow](docs/agent-workflow.md) |
| **Adapters & Runtime** | [Architecture](docs/architecture/overview.md) · [Adapters](docs/adapters.md) · [Delegates](docs/delegates.md) · [Antigravity Spec](docs/spec/agy-adapter.md) · [Tools](docs/tools.md) |
| **Automation & Mesh** | [Daemon](docs/daemon.md) · [Agents (A2A)](docs/agents.md) · [Callbacks](docs/callbacks.md) · [Telegram](docs/telegram.md) · [ADRs](docs/decisions/) |

---

## Contributing & Security

- Read [CONTRIBUTING.md](CONTRIBUTING.md) for workspace structure, running tests, and submitting pull requests.
- Read [SECURITY.md](SECURITY.md) for our trust-boundary model and responsible vulnerability disclosure.
- Licensed under the **Apache-2.0 License**.
