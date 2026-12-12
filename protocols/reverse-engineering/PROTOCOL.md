---
protocol: 1
name: reverse-engineering
title: Reverse engineering with REA in Multitool
description: Install REA and its open-source dependencies (Node.js, OpenJDK 21, Ghidra PUBLIC) into Multitool for every adapter, then run an evidence-backed reverse-engineering workflow.
author: harness-multitool
version: 1
---

## Goal
Prepare a clean, working Reverse Engineer Anything (REA) toolchain inside Multitool across every delegate adapter, then analyze a target binary, package, web/Electron app, or protocol and deliver an evidence-backed report where every claim cites concrete static or runtime proof.

## Ask first
Ask one thing at a time, in plain words, and wait for the answer:
- What do you want to reverse-engineer (file path, app, package, or setup-only)?
- Confirm that you own the target or have explicit authorization to analyze it.
- What questions should the analysis answer (e.g. protocol format, feature logic, vulnerability audit, diff between two versions, or REA setup only)?
- Do you already have a licensed disassembler (IDA, Binary Ninja, Hopper, JEB), or should we install the free open-source Ghidra PUBLIC backend?

## Rules
- Only analyze software the person owns or is explicitly authorized to analyze. If authorization is unclear, stop and ask.
- Never ask for, accept, or store passwords, API keys, license keys, or private credentials in files or chat.
- Every technical claim must cite direct evidence: file offset, virtual address, symbol name, string, decompiled function, or runtime trace. Label any hypothesis clearly as unverified.
- Prefer free, open-source backends (Ghidra PUBLIC + OpenJDK 21, Rizin, objdump, Frida, apktool, jadx, tshark) unless the person explicitly chooses a licensed backend they already own.
- On Windows, never configure `npx.cmd` directly as an MCP server command (Go-based delegates such as Antigravity `agy` cannot spawn `.cmd` wrappers). Always install `rea-agents` globally and point the MCP server at native `node.exe` with `scripts/rea.mjs mcp`, and write all JSON/TOML config files as UTF-8 without BOM.
- Ask before installing system packages, downloading large toolchains (Ghidra/JDK), or attaching dynamic instrumentation (Frida/debugger) to a live process.
- Keep to this goal. If the person asks for something outside reverse engineering or REA setup, note it and offer to finish this protocol or stop it.

## Steps
1. **Audit the current environment:**
   - Check whether `rea` MCP tools are already available in this Multitool session.
   - Detect OS (`linux`, `macos`, `windows`), Node.js (`node -v`, requires LTS >= 20), Java (`java -version`, requires OpenJDK 21 for Ghidra), and `GHIDRA_INSTALL_DIR`.
2. **Install REA and missing dependencies (with user confirmation):**
   - **Node.js LTS:** `winget install OpenJS.NodeJS.LTS` (Windows), `brew install node` (macOS), or distro/nvm (Linux).
   - **OpenJDK 21** (required for Ghidra): `winget install EclipseAdoptium.Temurin.21.JDK` (Windows), `brew install temurin@21` (macOS), or `apt install openjdk-21-jdk` (Linux).
   - **Free Ghidra PUBLIC** (for native binaries): download the latest release archive from `https://github.com/NationalSecurityAgency/ghidra/releases`, unpack it locally (e.g. `~/ghidra_*_PUBLIC` or `C:\Users\<user>\ghidra_*_PUBLIC`), and note the directory as `GHIDRA_INSTALL_DIR`.
   - **REA package:** install globally via `npm install -g rea-agents@latest` (`npm.cmd install -g rea-agents@latest` on Windows) and locate `scripts/rea.mjs` inside the global `node_modules/rea-agents/` directory.
   - Install target-specific optional tools only if needed (e.g. `rizin`, `frida-tools`, `jadx`/`apktool` for Android, `tshark` for packet captures).
3. **Wire REA into Multitool for every adapter:**
   - Configure the `rea` stdio MCP server using the native `node` executable (`node` / `C:\Program Files\nodejs\node.exe`), args `["<path-to-rea.mjs>", "mcp"]`, and env `GHIDRA_INSTALL_DIR` and `JAVA_HOME`:
     - Either add `mcpServers.rea` to a delegate config (e.g. `~/.claude.json`, UTF-8 without BOM) and run **`Settings > Tools -> Update (u)`** in Multitool so Multitool syncs `rea` into its unified profile for all delegates (`claude-code`, `codex`, `agy`, `opencode`, own loop);
     - Or write the `[[mcp_servers]]` entry directly into `~/.harness/profiles/default/profile.toml` (`name = "rea"`, `command = "<node-path>"`, `args = ["<rea.mjs-path>", "mcp"]`, `env = { GHIDRA_INSTALL_DIR = "...", JAVA_HOME = "..." }`).
   - Copy or link the `reverse-engineer-anything` skill from `rea-agents` into `.harness/skills/` or `~/.claude/skills/reverse-engineer-anything/` so any delegate can load it with `skill_load`.
   - Verify with `multitool profile list` (valid TOML) and, after reloading/opening a fresh session, confirm `rea` MCP tools respond.
4. **Triage the target artifact:**
   - Compute the SHA-256 hash and identify format, architecture, signatures, and protections using REA (`inspect_artifact`, `binary_overview`, `list_architectures`, `inspect_macho`, `inspect_pe_resources`, `inspect_android_package`, or `analyze_javascript_application`).
   - Record scope, artifact metadata, and open questions in `re-notes.md`.
5. **Analyze static and (if needed) runtime behavior:**
   - Map entry points, imports/exports, strings, cross-references, and call paths; decompile relevant routines.
   - If static analysis leaves unknowns and the user approves dynamic inspection, correlate with Frida, a debugger, or network captures (`correlate_static_and_runtime`).
6. **Write the evidence-backed report:**
   - Save `re-report.md` with artifact hash, architecture overview, key findings with exact addresses/symbols/snippets, reconstructed logic or protocol spec, and explicit unknowns.

## Alternatives
- **Setup-only run:** If the person only wants REA installed and verified in Multitool, complete Steps 1–3, run a quick REA smoke test on a local benign binary, and finish without Steps 4–6.
- **Web, Electron, JS, or mobile target:** Skip OpenJDK 21 and Ghidra PUBLIC; install only Node.js + `rea-agents` and use REA's JS/Electron/Android/Apple tools.
- **Existing commercial disassembler:** If the person already owns IDA, Binary Ninja, Hopper, or JEB, point REA to that backend instead of installing Ghidra.

## Result
- [ ] REA (`rea-agents`) and required dependencies are installed and configured with a native `node` entrypoint (no `.cmd` wrapper on Windows, UTF-8 without BOM).
- [ ] `rea` MCP server is synced into Multitool (`Settings > Tools -> Update` or `profile.toml`) and verified responding to a live tool call.
- [ ] `reverse-engineer-anything` skill is installed and discoverable.
- [ ] Target artifact SHA-256 hash, format, and scope are recorded (or smoke-test verification if setup-only).
- [ ] Evidence-backed report `re-report.md` is written with concrete addresses, symbols, strings, or traces for every claim (or setup verification summary if setup-only).
- [ ] No secrets, passwords, or private keys appear in any file or conversation.
