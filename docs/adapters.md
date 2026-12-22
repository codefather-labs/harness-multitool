# Adapters and providers: Claude Code, Codex, Antigravity, OpenCode, Ollama and APIs

The harness runs an agent in one of two ways: its own agent loop on a model provider, or an unmodified agent program (Claude Code, Codex CLI, Google Antigravity CLI `agy`, OpenCode CLI `opencode`) as a delegate. One conversation can move between them at any moment and stays the same conversation.

## What it is

An adapter is what runs a session's turns (`AgentBackend`, IF-17). There are two kinds:

- **The harness's own loop on a provider.** The harness sends the history to a model API, runs the tools itself and holds the modes. Providers are the Anthropic API, any OpenAI-compatible API, local models on such an endpoint, and a ChatGPT plan.
- **A delegate.** The harness runs an agent program as it ships, signed in by the user through the program's own flow. The program keeps its own system prompt and tools; the harness adds its tools and shows what the program does.

Every adapter writes the same events to the same log, so the transcript, a resume and the status line work the same way on each ([ADR 0020](decisions/0020-claude-code-delegate.md)).

## How it works

### The harness's own loop

| Provider row | What it reaches | How it signs in |
|---|---|---|
| `anthropic` (the default, model `claude-opus-5-5`) | the Anthropic API | `ANTHROPIC_API_KEY`, or a key saved on the Provider page |
| kind `openai` | OpenAI, Azure, Groq, OpenRouter and other OpenAI-compatible APIs | `<PROVIDER>_API_KEY`, or `[session.auth.<name>]` |
| `ollama` (CON-190) | Ollama on its own API: this machine's at `http://127.0.0.1:11434`, another machine's, or Ollama Cloud (point 12) | none for its own; `OLLAMA_API_KEY` or a saved key for a server that asks for one |
| `local` | vLLM, LM Studio and other local OpenAI-compatible servers, at `http://127.0.0.1:11434/v1` by default; a `local` row pointing at Ollama works as before | none needed |
| `gpt-subscription` | your ChatGPT plan | OpenAI's own sign-in page |

The ChatGPT plan is shipped because OpenAI documents a sign-in flow for open-source and locally hosted apps. The harness registers its own client under its own name ([ADR 0019](decisions/0019-vendor-documented-sign-in.md)).

A Claude subscription is not offered on this loop. Anthropic's terms do not permit third-party apps to offer Claude.ai login or to collect, store or route its tokens, so Anthropic models here take a Console API key (CON-56).

On this loop the MCP servers that Claude Code and Codex run here are tools too, under the names Claude Code gives them, `mcp__<server>__<tool>`, and so are their skills (CON-201). A server's tools are deferred and found with `tool_search`, so a small local model is not handed hundreds of schemas ([tools.md](tools.md#other-programs-mcp-servers)).

Ollama and other local models are a provider of this loop: a row of kind `openai` with a `base_url`, as in the example under [Provider, model and keys](tui.md#provider-model-and-keys). The provider reads the reasoning that Ollama streams apart from the answer (`crates/provider-openai/src/lib.rs`).

#### Ollama on its own API (CON-190)

The `ollama` row reaches Ollama on its native `/api/chat`, not on its OpenAI-compatible `/v1`. The reason: `/v1` cannot set the context size. Ollama 0.33.3 loads a model there with 32 768 tokens, while the harness counted on 128 000, so it compacted late and Ollama kept only part of the prompt (journal#1532).

- **The context.** Every request sends `options.num_ctx` equal to the row's `context_window`: 65 536 by default, never more than the model's own length from `/api/show`. The window the status line shows is the one Ollama loads.
- **Capabilities.** Read from `/api/show` once per model. Tools go only to a model that has `tools`; a model without them talks only, which the model list in Settings says (`no tools: talks only`). A model with `thinking` gets `think: true`, and both native `message.thinking` and any `<think>...</think>` embedded in `message.content` (even split across chunks) are separated incrementally into reasoning, folded as 'Thought for Ns'. Vision-capable models (`vision`) receive base64 images via `images`.
- **Daemon FIFO GPU Queue.** `multitool-daemon` serializes concurrent `/api/chat` turns per Ollama `base_url` through a strict FIFO GPU queue (`/ollama/queue/acquire`, `/ollama/queue/release`, `/ollama/queue/status`, default `max_concurrent = 1`, TTL lease safety) wired automatically into every `ollama` session with a process-local FIFO fallback when running standalone (journal#3007).
- **Automatic Local Quantization & Environment Tuning.** When targeting a local Ollama server with `auto_tune = true` (default), the adapter automatically ensures `OLLAMA_FLASH_ATTENTION=1`, `OLLAMA_KV_CACHE_TYPE=q8_0` (configurable via `kv_cache_type = "q8_0" | "q4_0" | "f16"`), `OLLAMA_NUM_PARALLEL=1`, `OLLAMA_MAX_LOADED_MODELS=2`, and `OLLAMA_KEEP_ALIVE=-1` — auto-starting `ollama serve` if stopped, persisting user env on Windows/macOS, and managing Linux systemd drop-ins (`/etc/systemd/system/ollama.service.d/multitool-tuning.conf`, or via `multitool ollama tune` when sudo is required) (journal#3023). Remote servers are never touched.
- **Small-Model Resilience & RAW Prompt Audit.** Optional `[providers.ollama] think = false` disables verbose thinking on 8 GB GPUs. `Engine` auto-resolves unique deferred MCP tool suffixes (e.g. `list_architectures` → `mcp__rea__list_architectures`), guides skill names to `skill_load`, lists allowed/required parameters on argument errors, breaks identical retry loops, and summarizes large (>40 tool) MCP servers concisely in `tool_search` (journal#3034). Every own-loop turn logs `Event::TurnPrompt`, inspectable verbatim via **RAW Mode** and editable via the **Prompts** tab in both Multitool Project Dashboard and Harness Ultimatool Desktop (journal#3035).
- **No-Prompt / Always-Allow Permissions Policy.** Setting `permissions = "skip"` under `[session.providers.ollama]` (or toggling **No permission prompts** in TUI `Settings > Provider` or Ultimatool Desktop, which keeps `[session].delegate_skip` and `[session.providers.<active>].permissions` in sync) enables `DefaultPolicy::allow_all(true)` so own-loop tool calls and MCP tools execute with zero confirmation dialogs. When prompts are enabled, clicking **Always allow** on any tool from an MCP server (`mcp:<server>/<tool>`) approves the entire MCP server for the rest of the session while keeping `shell` exact-command scoped (journal#3054).
- **KV-Cache Stability & Weak-Model Autonomy Pack v2.** Dynamic hook reminders (`hook_context`, `reminders`) are injected at the tail of `messages` instead of `system` so Ollama's KV-cache prefix stays byte-identical across turns. Compaction evicts stale `tool_search` MCP schemas (`&messages[compacted_upto..]`) and preserves the user's language. Local Ollama models `<=12B` (`:e2b`, `:e4b`, `:7b`, `:8b`, `:12b`) automatically use `PromptLoad::Weak` when `prompt_load` is default `Medium`, folding old large `ToolResult` outputs (>2,400 chars) in the request view while keeping the log intact (INV-5). Builtin `write_file {path, content}`, Windows `cmd /S /C` `raw_arg` quoting, platform-aware `tool_search` ranking, and `agent_send` stop-hints keep small models autonomous (journal#3072).
- **The model stays loaded while it is used.** Ollama would drop a model after 5 idle minutes, and a big one would then make the next answer wait for a reload (journal#1678). Instead, the process that runs the sessions, the daemon, counts the sessions using each model of each Ollama server:
  - a session holds a model from its first request on it, and every request then sends `keep_alive: -1`;
  - when the last session holding it ends (its tab is closed with Ctrl+W, which ends the session at once, or its window closes, or the conversation moves to another adapter or model), the harness asks Ollama to unload it (`/api/chat` with no messages and `keep_alive: 0`);
  - a daemon that stops unloads what it held. One that died without stopping does so at its next start, from `<data dir>/ollama-held.json`.

  A row's own `keep_alive` (`"30m"`, a number of seconds, or `0`) leaves the timing to Ollama, and the harness then unloads nothing for that row. The `Local` `/v1` row cannot send it: its model follows Ollama's own `OLLAMA_KEEP_ALIVE` (CON-190 point 11, journal#1686).
- **Compaction** counts the whole prompt (Cyrillic/CJK-aware system prompt, tool schemas, and messages) plus the provider's real reported input tokens from the previous turn (`max(estimated, last_input_tokens + delta)`), preserving P-5 deterministic cut when a project journal exists and running one safe `<conversation_transcript>` summarization call with extractive fallback on ad-hoc chats without a journal (journal#1536, journal#3007).
- **Usage.** From the last line of the stream: the prompt's count less its cached part, the cached part, and the answer's count. A local model costs nothing.
- **Another machine's server, or Ollama Cloud** (point 12, journal#2325).
  - The row's `base_url` may name any host. Settings > Provider sets it on the Server line, Enter.
  - A key, for Ollama Cloud (`https://ollama.com`, whose docs give it as `Authorization: Bearer $OLLAMA_API_KEY`) or a proxy that asks for one, comes from `OLLAMA_API_KEY` or `[session.auth.ollama] key` (the Server line, `k`). It is sent on every request of the row: chat, show and the model list.
  - A self-hosted `ollama serve` has no key of its own. It is reached once it listens beyond loopback (`OLLAMA_HOST=0.0.0.0:11434`) or through a proxy.
  - On a server that is not this machine, the harness neither holds nor unloads a model, and sends no keep_alive of its own: others may be using it (the owner's choice, journal#2330).
- **When it fails:**
  - nothing is listening on this machine: "Ollama is not running at <url>: start it with ollama serve, or systemctl start ollama";
  - another machine's server does not answer: "Ollama at <url> is not reachable: …";
  - a 401 or 403: "Ollama at <url> wants a key, or this one is wrong";
  - a model is not pulled: "the model <m> is not pulled here: ollama pull <m>".
- **Models.** Settings > Provider lists the pulled ones from `/api/tags`, with size, context and capabilities. Choosing one sets its window.
- **Moving a conversation** to and from it works as for every provider of this loop: the history is built from the log for each request (CON-134).

### Delegates

How the harness runs the vendors' own CLIs, unmodified, over their JSON streams, and how that stays within their terms: [Delegates](delegates.md).

| Delegate | How it runs | How it signs in |
|---|---|---|
| Claude Code (`claude-code`) | the unmodified `claude`: `claude -p` with stream-json per message and `--resume` for the next (CON-58); always with `--chrome` (CON-133) | only by the unmodified `claude auth login`, in the profile's own folder (CON-123) |
| Codex CLI (`codex`) | the unmodified `codex`: one `codex exec --json` per message and `resume <thread>` for the next, the prompt on stdin (CON-137) | only by its own `codex login`, in the profile's own Codex folder |
| Google Antigravity (`agy`) | the unmodified `agy`: `agy acp --stdio` held per session tab across turns, resuming by `sessionId`, forwarding stdio & HTTP/SSE MCP servers, redirecting native subagent/swarm tools to Multitool sibling-tab orchestration, and exposing built-in `DEFAULT_MODELS` to `mode__agent_models` ([ADR 0033](decisions/0033-agy-delegate.md), [spec/agy-adapter.md](spec/agy-adapter.md), CON-229) | only by its own `agy login`, in the user's OS keyring |
| OpenCode CLI (`opencode`) | the unmodified `opencode`: `opencode acp` over stdio JSON-RPC held per session tab across turns, passing `harness` and `mode` stdio MCP servers without `"type"`, selecting models via `session/set_config_option` (`crates/backend-opencode`, CON-236) | zero-auth OpenCode Zen free models out of the box, or any provider configured via `opencode auth login` (note: some OpenCode Zen free models retain and train on prompt data during their free period) |

The harness never reads, stores or passes on a delegate's credentials (CON-57, CON-137).

A delegate gets the harness's own tools over MCP: `multitool mcp` serves the journal, maps and flowcharts, the Telegram channel and the reload as `mcp__harness__*`, and the modes as `mcp__mode__*` ([tools.md](tools.md)).

What the user set up in Claude Code and Codex reaches a delegate on every profile: MCP servers, plugins, skills, agents, commands, hooks (`.harness/hooks.toml`, `~/.harness/hooks.toml`, plus bridged Claude Code `settings.json` hooks on `agy`, `codex`, `opencode` and the own loop, journal#3086), rules and instructions. Every delegate turn also emits `Event::TurnPrompt` so Project Dashboard and Ultimatool RAW Mode show verbatim system prompts, hook injections, and turn prompts across all adapters. A sign-in is never shared between profiles (CON-145).

MCP servers that sign in with OAuth (an HTTP server such as djinni) keep their tokens in Claude Code's `.credentials.json`, which is each profile's own. Before a Claude Code delegate starts on a profile, the harness copies the user's MCP authorizations there (CON-205). Only the `mcpOAuth` entries move, each where the profile has none, has an unfinished one, or has one that expires sooner. The profile's own Claude login is kept as it is, and the user's is never copied. So a server authorized once in the user's own `claude` works in every profile. The user's servers go to each delegate in a file of its own project (`harness-user-mcp-<hash>.json` in the profile's folder). macOS keeps credentials in the Keychain, so nothing is copied there: authorize a server in the profile itself.

Each delegate process runs in a systemd user scope of its own under `multitool-agents.slice` on Linux, so its memory is counted apart from the daemon's (CON-166).

Codex runs in Codex's own sandbox, `workspace-write` unless its row sets another, and `read-only` while plan mode is on (`crates/backend-codex/src/lib.rs`).

### Profiles

A profile is a whole set of settings and sign-ins in its own folder, `~/.harness/profiles/<name>/`: `profile.toml`, and its own `claude/`, `chatgpt/` and `codex/` folders ([ADR 0026](decisions/0026-profiles.md)).

So one window can work under one Claude account, another under a second account, and a third on a ChatGPT plan, at the same time. Claude Code supports this by design: each account has its own `CLAUDE_CONFIG_DIR`, and a profile names that folder.

Profiles do not own conversations. Every conversation belongs to the daemon, and every profile sees the same ones (CON-126). A fresh install has `default`, which runs on the user's own Claude Code and Codex folders until its own are signed in (CON-120, CON-137).

### One conversation in every form

A conversation is the harness's own log, which depends on no provider (INV-17). Each provider has its own form of it ([conversations.md](spec/conversations.md)):

| Provider | Its form |
|---|---|
| Claude Code | a transcript file it keeps per folder; lines are appended on its chain |
| Codex CLI | its own session files under `$CODEX_HOME/sessions/` (`crates/backend-codex/src/conversations.rs`) |
| Google Antigravity (`agy`) | SQLite + Protobuf trajectory databases under `~/.gemini/antigravity-cli/conversations/` (and sibling `~/.gemini/antigravity/conversations/`) and `conversation_summaries.db` (`crates/backend-agy/src/conversations.rs`, [spec/agy-adapter.md](spec/agy-adapter.md), CON-229) |
| ChatGPT plan, OpenAI-compatible, Ollama, Anthropic API | the history in each request, built from the log every time |

Before each step the daemon pulls what a form gained into the log and pushes what the log gained to the form (INV-20). A conversation is linked, never copied or forked, and keeps its id ([ADR 0025](decisions/0025-one-conversation-in-every-form.md)).

When a conversation moves to another adapter or profile, the daemon writes it in the form the target reads, and the target goes on with the whole history. When it moves back, the daemon compares a hash of the form with a hash of the log, and writes only what the form lacks, or nothing (CON-134, CON-138).

What a provider receives is always valid for it: two user messages in a row become one, a tool call with no result gets "no result in the record", and a block another model signed goes only to the model that made it (CON-73).

#### Tool names across adapters (CON-191)

Each program names its tools its own way: Claude Code's `Read {file_path}`, `Bash`, `mcp__harness__journal_add` are Antigravity's `read_file {Path}`, `run_command {CommandLine}`, `mcp_harness_journal_add` (and `call_mcp_tool {ServerName, ToolName, Arguments}` for lazy external MCP servers) and the own loop's `read {path}`, `shell`, `journal_add`. A model imitates the history it is given, so a moved conversation is given in the names of the program it is now in. One table maps a past call and its arguments:

| Claude Code | Google Antigravity (`agy`) | the own loop |
|---|---|---|
| `Read {file_path}` | `read_file {Path}` | `read {path}` |
| `Edit {file_path, old_string, new_string}` | `edit_file {Path, Target, Replacement}` | `edit {path, old_text, new_text}` |
| `Write {file_path, content}` | `write_file {Path, Content}` | `edit {path, old_text: "", new_text}` (one way) |
| `Bash {command}` | `run_command {CommandLine}` | `shell {command}` |
| `Grep {pattern, path}` | `grep_search {Query, SearchPath}` | `search {text, path}` |
| `WebFetch {url}` | `view_url_content {Url}` | `fetch {url}` |
| `mcp__harness__<name>` | `mcp_harness_<name>` | `<name>` |
| `mcp__mode__<name>` | `mcp_mode_<name>` | `mode__<name>` (`ask_user` for `mcp__mode__ask_user`) |
| `ToolSearch {query, max_results}` | — | `tool_search {query, max_results}` |
| `mcp__<server>__<tool>` of another server | `call_mcp_tool {ServerName: "<server>", ToolName: "<tool>", Arguments}` | the same name (CON-201) |

On the own loop the mapping is made on each request, and the log keeps what was said. In Claude Code's and Antigravity's forms the calls are written under each program's native names. A call to a tool the session does not have is answered with the one meant: "no tool named Read; this session's tool for it is read {path}". Codex names the harness's tools `harness__<name>`, which the own loop takes as `<name>`; its shell calls keep their own names, and the own loop's names going into Codex's form are to come.

You can also leave the harness: `claude --resume <id>` or `agy --conversation <id>` opens the same conversation in the vendor's own CLI, with every turn made in the harness already in its transcript or SQLite trajectory. While that CLI has it open, the harness shows it but refuses to send (CON-78).

## Using it

- **Settings > Provider** chooses the provider and the model. The button under the list signs in: Login for `gpt-subscription`, a masked key for an API provider, Sign in for Claude Code and Codex. The model row lists what the provider's API lists, with the price per 1M tokens where known.
- **Ctrl+S** saves the choice. Every open conversation of the window moves onto it at once, with its history.
- **Settings > Profiles** lists, adds, edits, deletes and uses profiles. Use (or Enter) moves the window and its tabs onto that profile (CON-125, CON-127).

From the command line:

```bash
multitool login chatgpt|claude-code|codex|agy # sign the current profile in; logout signs it out
multitool profile list
multitool profile add work                    # a clean profile: defaults, no key, no sign-in
multitool --profile work                      # this run only
multitool import claude-code|agy [id]         # list or link this folder's Claude Code or Antigravity conversations
multitool --resume <id|title>                 # resume a harness, Claude Code or Antigravity conversation directly
```

In the configuration, a provider row looks like this (`config.toml`, see `multitool setup`):

```toml
[session]
provider = "local"

[session.providers.local]
kind = "openai"
base_url = "http://127.0.0.1:11434/v1"
context_window = 32000

[session.auth.local]
none = true
```

While the daemon writes a conversation's form for another adapter or profile, that tab shows a toast with a progress bar: what is being done, messages (or MB) done out of the total, and the share. Only that tab is held (CON-136, CON-144).

## Limits and status

- **Claude Code as a delegate is in the default build** (CON-57, Q-33 settled 2026-11-19). `--no-default-features`, or `--no-claude-code` in `run.sh` and `install.sh`, builds without it.

- **Ollama is a provider of the harness's own loop, not a delegate.** Ollama has no agent program of its own. The owner chose the own loop on Ollama's native API for now (CON-190, journal#1533). Codex or Claude Code run against a local Ollama server stays open (journal#1222).

- The adapter, model and context window cannot be changed mid-turn: the controls are disabled, and the daemon refuses (CON-79). When the user asks an agent to switch models, `model_switch` schedules the switch to run automatically once the current turn finishes, transfers the conversation, updates the status line, and wakes the newly connected model via `[callback:model_switch]` (CON-232).

- Native Chrome browser control (`chrome_tabs`, `chrome_navigate`, `chrome_read`, `chrome_act`, `chrome_eval`, `chrome_screenshot`, `chrome_observe`) is available on every adapter via `multitool chrome install` and the bundled MV3 extension (CON-233, IF-29).

- Two programs cannot write one conversation at once. A resume started in Claude Code during a harness run makes a branch; the file keeps both ([ADR 0025](decisions/0025-one-conversation-in-every-form.md)).

- Claude Code's and Codex's file formats are their own and undocumented, and can change with a version. A form that cannot be read or written is an error on screen, never a silent loss.

- A delegate runs as `claude -p` or `codex exec`, so a program's interactive-only tools (asking with options, its own plan mode) are the harness's own there, or absent.

- Background tasks shown above the composer come from the Claude Code and Antigravity (`agy`) delegates today; the remaining adapters are a deferred todo (journal#402).

## Specs and decisions

- [ADR 0006](decisions/0006-providers.md) providers from v1; [ADR 0019](decisions/0019-vendor-documented-sign-in.md) subscription sign-in only where the vendor documents it.

- [ADR 0020](decisions/0020-claude-code-delegate.md) Claude Code as a delegate; [ADR 0022](decisions/0022-claude-code-conversations.md) moving a Claude Code conversation onto the harness; [ADR 0033](decisions/0033-agy-delegate.md) and [spec/agy-adapter.md](spec/agy-adapter.md) Google Antigravity (`agy`) as a delegate.

- [ADR 0024](decisions/0024-conversations-live-in-the-daemon.md) conversations live in the daemon; [ADR 0025](decisions/0025-one-conversation-in-every-form.md) one conversation in every form; [ADR 0026](decisions/0026-profiles.md) profiles.

- [Conversations](spec/conversations.md): INV-15 to INV-21.

- [Constraints](spec/constraints.md): CON-56, CON-57, CON-58, CON-73, CON-78, CON-79, CON-120, CON-123, CON-126, CON-133, CON-134, CON-136, CON-137, CON-138, CON-144, CON-145, CON-166, CON-191, CON-201, CON-204, CON-229, CON-232, CON-233, CON-236.

- [Terminal UI](tui.md): [Profiles](tui.md#profiles), [Provider, model and keys](tui.md#provider-model-and-keys), [Claude Code, Codex and Antigravity as delegates](tui.md#claude-code-codex-and-antigravity-as-delegates).
