# Google Antigravity (`agy`) Delegate Adapter

Specification of the Google Antigravity CLI (`agy`) delegate adapter (`kind = "agy"`, crate `crates/backend-agy`): its ACP wire transport, vendor-owned authentication, isolation and permission gates, MCP and skill parity with `claude-code`, SQLite + Protobuf trajectory synthesis, native conversation discovery and import, and context/payload overflow recovery.

- **Governing decision:** [ADR 0033](../decisions/0033-agy-delegate.md)
- **Specs:** [IF-17](interfaces.md), [IF-18](interfaces.md), [INV-1](invariants.md), [INV-4](invariants.md), [INV-5](invariants.md), [INV-6](invariants.md), [INV-18..21](conversations.md), [CON-57](constraints.md), [CON-61](constraints.md), [CON-73](constraints.md), [CON-78](constraints.md), [CON-108](constraints.md), [CON-117](constraints.md), [CON-126](constraints.md), [CON-134](constraints.md), [CON-138](constraints.md), [CON-145](constraints.md), [CON-166](constraints.md), [CON-191](constraints.md), [CON-200](constraints.md), [CON-201](constraints.md), [CON-204](constraints.md), [CON-229](constraints.md)

## 1. Architecture and boundary

`harness-backend-agy` implements both delegate interfaces without introducing native dependencies into `harness-api` or `harness-core` (INV-1):

1. **`AgentBackend` (IF-17, `crates/backend-agy/src/lib.rs`)**: runs the unmodified `agy` binary over its documented Agent Client Protocol mode (`agy acp --stdio`), keeping one warm child process (`Live`) per session tab across turns.
2. **`ConversationFormat` (IF-18, `crates/backend-agy/src/conversations.rs`, `src/proto.rs`)**: lists, reads, synthesizes and appends Antigravity's local SQLite + Protobuf trajectory databases and NDJSON transcript mirrors so any conversation moves seamlessly between `agy`, `claude-code`, `codex` and the harness's own loop (INV-18, INV-20, INV-21).

```mermaid
sequenceDiagram
    participant W as Window / Telegram
    participant D as Daemon (Engine)
    participant A as Agy (crates/backend-agy)
    participant P as agy acp --stdio
    participant DB as ~/.gemini/antigravity-cli/conversations/<id>.db

    W->>D: User message (or /resume <id>)
    D->>A: pull() / hand_over() / compact_for_delegate()
    A->>DB: Read or synthesize SQLite + Protobuf steps (14, 15, 132)
    D->>A: BackendRequest (prompt, session, system, plan_mode, protocol)
    A->>P: initialize -> session/new | session/resume | session/fork
    A->>P: session/set_model -> session/prompt
    P-->>A: session/update (thoughts, text, tool calls, usage)
    P->>A: session/request_permission (when permissions = "ask" or slave)
    A-->>P: selected optionId (allow / deny via Policy & slave_ask)
    P->>DB: Appends native trajectory steps
    P-->>A: JSON-RPC result (stopReason, usage)
    A-->>D: Folded log events + record_tip()
```

## 2. ACP transport and process lifecycle

- **Command line (`Agy::args`)**:
  - Always passes `acp --stdio`. Prompts, system instructions and MCP server definitions never appear on `argv`; they travel over stdio JSON-RPC 2.0.
  - Passes `--dangerously-skip-permissions` when `skip_permissions` is active (the default for interactive user sessions; never set on orchestra slaves, CON-108).
  - Passes `--include-default-customizations=false` when running isolated (`environment = "isolated"` or any orchestra slave, CON-61, CON-108).
  - Passes `--gemini-dir <abs_path>` when `MULTITOOL_AGY_GEMINI_DIR` overrides the Gemini configuration root, `--sandbox` when `sandbox = true`, and `--add-dir <dir>` when the harness exposes its workflow specification directory.
- **Environment hygiene**:
  - On Linux each `agy acp` child spawns in its own systemd user scope under `multitool-agents.slice` (`scope::agent_command`, CON-166).
  - Outer Antigravity session variables (`ANTIGRAVITY_CONVERSATION_ID`, `ANTIGRAVITY_LS_ADDRESS`, `ANTIGRAVITY_CSRF_TOKEN`, `ANTIGRAVITY_PROJECT_ID`) are scrubbed from the child environment so running `multitool` inside an Antigravity terminal never collides with the host session.
- **Handshake and replay suppression**:
  1. `initialize` (`protocolVersion: 1`, `clientCapabilities: {fs: false, terminal: false}`).
  2. `session/new`, `session/resume` (when `request.session` is present and `fork == false`), or `session/fork` (falling back to `session/new` only when forking an unknown ID; surfacing an explicit error if `session/resume` fails). `params` carry `cwd`, `mcpServers`, `additionalDirectories`, and `_meta.antigravity` (`eagerMcpServers: ["harness", "mode"]`, plus `systemPrompt.append` when non-empty).
  3. `session/set_model` when a model ID is configured, and `session/set_mode` when native mode switching is requested.
  4. Historical `session/update` notifications replayed by `agy acp` during `session/resume` or `session/fork` are discarded during `Live::rpc_call` (only server-initiated requests with non-null `id` are buffered) so resumed sessions never duplicate prior turn output onto the screen.
- **Streaming mapping (`Mapper`)**:
  - `agent_thought_chunk` → `Event::ThinkingDelta`.
  - `agent_message_chunk` → `Event::TextDelta` (after holding initial `⚠` / `request failed` / `FAILED_PRECONDITION` prefixes in `error_probe` to intercept context/payload 400 rejections cleanly before emitting `TurnStarted`).
  - `usage_update` → `Event::ContextWindow { tokens: size }` and exact final-call context fill (`used`), combined with `result.usage` (`inputTokens`, `outputTokens`, `thoughtTokens`, `cachedReadTokens`, `cachedWriteTokens`) in `Event::TurnFinished`.
  - `tool_call` / `tool_call_update` → `Event::ModelToolCall`, `Event::ToolRequested`, and (on `completed` / `failed` / `error` / `cancelled`) `Event::ToolResult`. Long-running background commands (`WaitMsBeforeAsync` / `IsDaemon`) and subagent invocations (`invoke_subagent`, `run_workflow`, `schedule`) emit `Event::BackgroundTasks` and `Event::BackgroundDone`.
  - Cancellation (`Esc` / `Ctrl+C`) sends `session/cancel` and waits up to 2 seconds before terminating the child cleanly (`SIGTERM` then `SIGKILL`).

## 3. Authentication and profiles

- **Vendor-owned sign-in (INV-6, CON-57)**: `multitool login agy`, `multitool logout agy`, and the `Sign in` / `Sign out` action in `Settings > Provider` hand the terminal directly to the unmodified `agy login` and `agy logout`.
- **Zero credential handling**: `agy` stores Google OAuth credentials in the operating system's keyring. The harness never reads, copies, intermediates or stores `jetski_state.pbtxt`, `plugin-secrets.json` or keyring secrets; sign-in status and account email are read exclusively from `agy login --status`, and the model catalog from `agy models` (fetched asynchronously on startup, hot-reload handoff, profile switches, sign-in and opening `Settings`, with a built-in Antigravity model catalog fallback so the `Default model` dropdown unfolds immediately on mouse click or `Enter` and scrolls by mouse wheel or arrow keys).
- **Profile sharing (CON-126)**: Because `agy` authenticates through the OS keyring rather than per-directory credential files, profiles share `~/.gemini/antigravity-cli` by default unless isolated via `MULTITOOL_AGY_GEMINI_DIR` / `MULTITOOL_AGY_DIR`, while keeping each profile's provider row (`environment`, `permissions`, `model`) independent in `profile.toml`.

## 4. Permissions, modes and orchestration slaves

| Session role | `environment` | `permissions` | Effective behavior |
|---|---|---|---|
| Interactive user session (default) | `"user"` (`[x] Your environment`) | `"skip"` (`[x] No permission prompts`) | Passes `--dangerously-skip-permissions` and auto-approves tool requests (except `ask_question` and non-read-only tools during plan mode). |
| Interactive user session (prompts enabled) | `"user"` or `"isolated"` | `"ask"` (`[ ] No permission prompts`) | Routes non-read-only `session/request_permission` calls through the daemon's `PermissionGate` to the TUI card or Telegram. |
| Orchestra slave (`CON-108`) | Forced `"isolated"` | Forced `"ask"` (never `"skip"`) | Passes `--include-default-customizations=false`, passes `--isolated` to `multitool mcp`, denies `mcp__harness__telegram_send`, and routes non-basic permissions to the orchestrating master (`slave_ask`). |

- **Question routing (`CON-200`)**: `agy`'s native `ask_question` tool cannot render in the harness TUI or Telegram, so `handle_permission_request` always denies `ask_question`, prompting the model to call `ask_user` on the `mode` MCP server (`mcp_mode_ask_user`, normalized to `mcp__mode__ask_user`).
- **Plan mode (`CON-117`)**: `harness_plans` defaults to `true`. Instead of switching `agy` into its native Markdown artifact `plan` mode, the harness enforces read-only + `mcp__harness__*` / `mcp__mode__*` permissions (`read_file`, `grep_search`, `find_by_name`, `list_dir`, `update_steps`, journal, mind maps, flowcharts) and prepends `[from the harness] Plan mode is on/off` state transitions when resuming or toggling modes.

## 5. Parity with `claude-code`: MCP servers, skills, rules and tool names

In `environment = "user"` (CON-145, CON-201, CON-204, CON-229):

- **Native eager `harness` & `mode` tools + lazy external MCP forwarding**:
  - `multitool mcp` (`harness` and `mode`) is always registered eagerly in `agy` as first-class native tool declarations (`mcp_harness_<tool>` and `mcp_mode_<tool>`) via `_meta.antigravity.eagerMcpServers: ["harness", "mode"]` on ACP `session/new`, `session/resume`, and `session/fork`, `"_meta": {"forceAllToolsEager": true}` on `"harness"` and `"mode"` in `acp_mcp_servers`, and `"_meta": {"antigravity/alwaysLoad": true}` on each tool in `multitool mcp`'s `tools/list` response. The model calls `mcp_harness_*` and `mcp_mode_*` directly in one step without reading `~/.gemini/antigravity-cli/mcp/*.json` files or calling `call_mcp_tool`.
  - In `environment = "user"`, `agy acp` also receives every enabled external stdio MCP server discovered by `harness-tools-mcp` across `[session.mcp_servers]`, Claude Code's local and user `.claude.json` (e.g. `rea`), the project's approved `.mcp.json`, enabled Claude Code plugins, Codex's `config.toml`, and Antigravity's `config/mcp_config.json` and enabled plugins, filtered by `Settings > Tools` (`mcp_off`). Those external servers remain lazy-loaded (`Lazy: <toolName>` via `call_mcp_tool`) so large third-party servers stay within Antigravity's 20,000-token customization budget.
- **MCP call normalization**: `harness_api::tool_names::normalize_agy_mcp` normalizes both native eager calls (`mcp_harness_<tool>` → `mcp__harness__<tool>`, `mcp_mode_<tool>` → `mcp__mode__<tool>`) and lazy `call_mcp_tool {ServerName, ToolName, Arguments}` → `mcp__<ServerName>__<ToolName>` so TUI cards, plan verification, journal hooks, mind maps, flowcharts and `ask_user` behave identically to `claude-code`.
- **Skills and rules**:
  - `multitool mcp` exposes `skill_list` and `skill_load` over all harness, Claude Code, Codex and Antigravity skill directories (`.harness/skills`, `~/.harness/skills`, `.claude/skills`, `.agents/skills`, `<claude>/skills`, enabled plugins, `$CODEX_HOME/skills`, `<gemini>/config/skills`, enabled Antigravity plugins), and injects a progressive-disclosure skill catalog into non-`claude-code` system prompts.
  - `skill_create`, `skill_edit` and `skill_delete` mirror `.multitool-skill`-marked copies into `.agents/skills` (project scope) and `<gemini_dir>/config/skills` (user scope) alongside Claude Code and Codex folders (CON-204).
  - Non-duplicate `CLAUDE.md` and `.claude/rules/*.md` instructions are appended in memory through `_meta.antigravity.systemPrompt.append`.
- **Bidirectional tool-name mapping (`CON-191`, `crates/api/src/tool_names.rs`)**:

| Antigravity (`agy`) | Claude Code (`claude-code`) | Harness own loop |
|---|---|---|
| `read_file {Path, StartLine?, EndLine?}` | `Read {file_path, offset?, limit?}` | `read {path, offset?, limit?}` |
| `edit_file {Path, Target, Replacement}` | `Edit {file_path, old_string, new_string}` | `edit {path, old_text, new_text}` |
| `write_file {Path, Content}` | `Write {file_path, content}` | `edit {path, old_text: "", new_text}` |
| `run_command {CommandLine}` | `Bash {command}` | `shell {command}` |
| `grep_search {Query, SearchPath}` | `Grep {pattern, path}` | `search {text, path}` |
| `find_by_name {Pattern, SearchDirectory}` | `Glob {pattern, path}` | `glob` / `search` |
| `list_dir {DirectoryPath}` | `LS {path}` | `read {path}` |
| `view_url_content {Url}` | `WebFetch {url}` | `fetch {url}` |
| `search_web {query}` | `WebSearch {query}` | `web_search` |
| `mcp_harness_<name>` | `mcp__harness__<name>` | `<name>` |
| `mcp_mode_<name>` | `mcp__mode__<name>` | `mode__<name>` (`ask_user` for `mcp_mode_ask_user`) |
| `call_mcp_tool {ServerName, ToolName, Arguments}` (external lazy MCPs) | `mcp__<ServerName>__<ToolName>` | `mcp__<ServerName>__<ToolName>` |

## 6. SQLite + Protobuf conversation storage and native import

### Storage layout (`~/.gemini/antigravity-cli/`, override `MULTITOOL_AGY_DIR`)

| File | Schema / Format | Role |
|---|---|---|
| `conversations/<id>.db` | SQLite (`PRAGMA user_version = 1`): `trajectory_meta`, `trajectory_metadata_blob`, `steps`, `gen_metadata`, `executor_metadata`, `parent_references`, `battle_mode_infos` | Authoritative trajectory step store read and written by `agy`'s Language Server. |
| `conversation_summaries.db` | SQLite (`PRAGMA user_version = 3`): `conversation_summaries` with Protobuf `raw_summary` blob | Workspace index, title, preview, step counts and RFC 3339 / Go nanosecond modification timestamps. |
| `annotations/<id>.pbtxt` | Textproto (`title:"..."`) | User-visible custom title override. |
| `brain/<id>/.system_generated/logs/transcript.jsonl` | NDJSON (`USER_INPUT`, `PLANNER_RESPONSE`, `GENERIC`) | Append-only step mirror and fallback reader when `.db` is absent. |
| `presence/<id>.lock` | `flock` exclusive lockfile | Single-writer detection (`held_by`, CON-78), supplemented by `ps` inspection for `--conversation` / `--resume`. |

### Wire codec and cursor (`crates/backend-agy/src/proto.rs`)

- Zero-dependency Protobuf wire encoder/decoder handling:
  - `step_type = 14` (`USER_INPUT`, payload field `19`): unwraps `<USER_REQUEST>…</USER_REQUEST>` envelopes and strips synthetic `<ADDITIONAL_METADATA>` / `<SYSTEM_MESSAGE>` blocks on import.
  - `step_type = 15` (`PLANNER_RESPONSE`, payload field `20`): assistant text and encoded `ToolCall` records (`{1: id, 2: agy_name, 3: args_json}`).
  - `step_type = 132` (`GENERIC`, payload field `140`) and `CORTEX_STEP_TYPE_MCP_TOOL` (`CortexStep` payload field `47` `CortexStepMcpTool` in `.db`, `"type": "MCP_TOOL"` in `transcript.jsonl`): tool execution arguments and output (`[error] …` mapped to `is_error = true`; outputs capped at 4 KiB in the harness log on import while the full payload remains in `.db`, CON-72).
- **Cursor (`bytes:next_idx`)**: `next_idx` (`SELECT COALESCE(MAX(idx) + 1, 0) FROM steps WHERE status = 3`) is authoritative whenever `<id>.db` exists. Asynchronous background flushes of `transcript.jsonl` without new SQLite steps keep the cursor stable and never block `append()`.

### Native `agy` discovery and resume entry points (INV-19, INV-21)

`AgyConversations::list` and `read` discover native Antigravity sessions from `~/.gemini/antigravity-cli` and any sibling Antigravity IDE directory (`~/.gemini/antigravity`, materializing `<id>.db` into `antigravity-cli` on import so `agy acp` can resume it), parsing Go nanosecond timestamps (`YYYY-MM-DD HH:MM:SS.nnnnnnnnn+00:00`), percent-encoded and canonicalized `file://` workspace URIs, and orphan `conversations/*.db` files via `trajectory_metadata_blob`.

Unlinked native `agy` conversations can be connected and resumed in five ways:
1. **Startup `Recent sessions` screen**: listed with the `agy` badge; `Enter` or click imports and links the trajectory with a live progress bar.
2. **In-session `/resume [id|title]`**: `/resume` opens the `Recent sessions` picker focused on the session list while parking open tabs (`Esc` returns, `Enter` opens in a new tab); `/resume <id|title>` links and opens a matching conversation (or exact `agy` UUID across workspaces) directly.
3. **`Settings > Chats`**: lists unlinked native `agy` and `claude-code` conversations under their adapter headings with `[ Open ]` (`o`), `[ Dump ]` (`d`) and `[ Edit ]` (`e`).
4. **CLI `--resume`**: `multitool --resume <agy-id-or-title>` automatically imports/links the native `agy` conversation if needed and opens it in a tab.
5. **CLI `import`**: `multitool import agy` lists native conversations for the current directory; `multitool import agy <id>` links one explicitly.

## 7. Context windows, token estimation and overflow recovery

### Model context windows and quotas

| Model family | Context window (`model_context_window`) | Antigravity quota pool |
|---|---|---|
| `gemini-*` (e.g. `gemini-4-carbon`, `gemini-4-neon-high`, `gemini-3.1-pro-*`, `gemini-3-flash`) | `1,048,576` tokens | First-party Google pool |
| `claude-*` (e.g. `claude-opus-5-5-medium`, `claude-sonnet-4-6`) | `1,000,000` tokens (`1M`) | 5-hour rolling third-party pool |
| `gpt-oss-*` (e.g. `gpt-oss-120b-medium`) | `128,000` tokens | 5-hour rolling third-party pool |

### UTF-8 estimation, ~200k compaction cap and binary blob stripping

1. **Multi-byte UTF-8 and tool-framing estimation**: `Engine::estimate_tokens` and `JournalAware` count ~0.6 tokens per non-ASCII Unicode scalar (e.g. Cyrillic/CJK), `bytes / 3` for structured JSON tool payloads, and 36 tokens of framing per tool call/result block, adding `35,000` tokens of delegate schema overhead on large contexts (`> 120k`).
2. **Post-compaction cap (`DELEGATE_POST_COMPACT_CAP = 200,000`)**: Normal turns keep 100% of their prompt cache untouched until the model's context budget is exceeded. Once compaction triggers (proactively before synthesizing/running an oversized history, or reactively on `code 400: prompt is too long`), `compact_for_delegate` cuts retained history to `≤ 200,000` estimated tokens with a `[The earlier part of this conversation was compacted…]` summary note so multi-step tool loops do not re-bill 700k+ cached tokens per step.
3. **Non-destructive binary payload stripping (`MAX_TRAJECTORY_DB_BYTES = 18 MiB`)**: Reading multi-megabyte binary files (such as PNG renders) via `read_file` embeds raw binary bytes in `conversations/<id>.db`, which base64-encode past Google CCPA's 30 MiB (`31.457 MB`) gRPC message limit when switching models (`⚠ FAILED_PRECONDITION (code 400): The message size (…) exceeds 31.457MB limit.`). Because the harness log keeps all text analysis while storing compact binary markers, `compact_for_delegate` re-synthesizes a fresh blob-free `<new_id>.db` **without dropping recent text turns**, resets `agy acp`, and retries the turn transparently.

## 8. Verification

| Suite | What it verifies |
|---|---|
| `cargo test -p harness-backend-agy` | ACP stream mapping, overflow & `31.457MB` error probing, permission gates, isolation flags, SQLite + Protobuf round-trip, cursor `append`/`pull` stability, Go nanosecond timestamps, orphan `.db` & sibling `~/.gemini/antigravity` discovery, `flock` & `ps` `held_by` checks. |
| `cargo test -p harness-session --test e2e agy` | End-to-end orchestra slave isolation & permission routing (`CON-108`), seamless reactive compaction & turn retry on `claude-opus-5-5-medium` `prompt is too long`, and lossless binary-blob stripping on `31.457MB` `FAILED_PRECONDITION`, plus full `claude-code` ↔ `agy` ↔ `codex` ↔ own-loop conversation transfer. |
| `cargo test -p frontend-tui -p multitool` | `Settings > Provider` `agy` defaults (`skip` permissions, per-model context windows), `Settings > Chats` `[ Open ]`, `/resume` command, and profile sharing. |
| `cargo check -p harness-api -p harness-core --target wasm32-unknown-unknown` | Browser/Wasm build remains free of native dependencies (`INV-1`). |
