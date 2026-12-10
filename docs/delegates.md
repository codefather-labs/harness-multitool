# Delegates: Claude Code, Codex and Antigravity inside the harness

A delegate is a vendor's own agent CLI — Claude Code, Codex, or Google Antigravity (`agy`) — that the harness runs as the agent of a conversation. The harness does not patch, wrap or imitate these programs. It runs the unmodified binaries in their documented JSON-stream or ACP modes, reads their events, and adds its own tools through MCP. The user signs in to each program through the vendor's own flow, and the harness never touches those credentials.

## What it is

The harness has two kinds of agent backend (IF-17):

- **Its own loop**: the harness calls a model provider directly: an Anthropic API key, an OpenAI-compatible endpoint, a local Ollama model, or a ChatGPT plan through OpenAI's documented sign-in ([ADR 0019](decisions/0019-vendor-documented-sign-in.md)). See [Adapters and providers](adapters.md).
- **A delegate**: the vendor's own client does the agent work, with its own system prompt, its own tools and its own sign-in. The harness runs it, shows what it does, and keeps the conversation.

Both kinds draw the same transcript, the same tool cards, the same journal and maps, and the same status line. The harness reads the delegate's event stream into its own event log ([ADR 0023](decisions/0023-the-log-is-the-conversation.md)).

## How it works

### Claude Code

The harness starts the unmodified `claude` binary in print mode, with JSON streams in both directions (`crates/backend-claude-code/src/lib.rs`):

```sh
claude -p --input-format stream-json --output-format stream-json --verbose \
  --include-partial-messages --replay-user-messages ...
```

- The user's message goes in on stdin as a JSON line; Claude Code's events come out on stdout as JSON lines. The harness maps each line to an event of its log.

- `--resume <session>` continues the same Claude Code session at the next message. One process runs per message, the `oneshot` mode (CON-58).

- `--mcp-config` gives Claude Code the harness's own tools (journal, maps, modes, agents, Telegram) through `multitool mcp` on stdio. With `--strict-mcp-config` and empty `--setting-sources`, an isolated delegate runs only the harness's MCP configuration (CON-61).

- `--append-system-prompt` adds the harness's notes after Claude Code's own system prompt. It never replaces that prompt, and it never replaces Claude Code's tools (CON-57).

- A permission prompt goes to the harness's own prompt tool (`--permission-prompt-tool`), so the window's card and Telegram answer it.

- Plan mode is Claude Code's own `--permission-mode plan`.

- Every launch carries `--chrome` (CON-133).

### Codex

The harness starts the unmodified `codex` binary in its documented JSON mode (`crates/backend-codex/src/lib.rs`):

```sh
codex exec --json --skip-git-repo-check ...
codex exec resume <thread> ...
```

- The prompt goes on stdin, so it is on no command line. Codex's JSON lines become the log's events.
- One process runs per message; the next message resumes the same thread.
- The harness's MCP server is given to Codex through its own configuration flags (`-c mcp_servers.harness…`).
- Codex is signed in in the profile's own Codex folder (`CODEX_HOME`), by Codex itself.

### Google Antigravity (`agy`)

The harness starts the unmodified `agy` binary in its documented Agent Client Protocol mode over stdio (`crates/backend-agy/src/lib.rs`, [spec/agy-adapter.md](spec/agy-adapter.md), [ADR 0033](decisions/0033-agy-delegate.md), CON-229):

```sh
agy acp --stdio ...
```

- One live `agy acp` process is held per session tab across turns, speaking JSON-RPC 2.0 on stdin and stdout. `session/update` notifications and `session/prompt` responses become the log's events.
- `session/new`, `session/resume` and `session/fork` pass the harness's `harness` and `mode` stdio MCP servers in memory (plus, in `environment = "user"`, every enabled stdio MCP server discovered across `[session.mcp_servers]`, Claude Code's `.claude.json` user/project scope such as `rea`, `.mcp.json`, enabled Claude plugins, Codex's `config.toml`, and Antigravity's `mcp_config.json` and enabled plugins, filtered by `Settings > Tools` `mcp_off`, which `agy acp` lazy-loads), append the harness's system prompt notes, progressive-disclosure skill catalog and non-duplicate Claude rules (`CLAUDE.md`, `.claude/rules/*.md`) through `_meta.antigravity.systemPrompt.append`, and expose the workflow directory via `additionalDirectories`.
- With `--include-default-customizations=false` (and `multitool mcp --isolated`), an isolated delegate or orchestra slave ignores the user's own Antigravity, Claude Code and Codex rules, plugins, user skills and external MCP servers (CON-61, CON-108).
- User sessions run with `--dangerously-skip-permissions` (`permissions = "skip"`) by default so commands and edits execute without per-call prompts; unticking `No permission prompts` in `Settings > Provider` sets `permissions = "ask"` to prompt per call. Orchestra slaves always run isolated with `permissions = "ask"` (CON-108): `session/request_permission` routes tool approvals through the daemon's `slave_ask` flow to the window's card, Telegram, or an orchestrating master, while refusing `ask_question` so the model calls `ask_user` on the `mode` server (CON-200).
- Plan mode is enforced by the harness (`harness_plans = true`, CON-117) so plans record journal entries, mind maps and flowcharts rather than Antigravity's internal Markdown artifact.
- Context windows follow the selected Antigravity model (`1,000,000` tokens for `claude-*`, `1,048,576` for `gemini-*`, `128,000` for `gpt-oss-*`). Token estimation accounts for multi-byte UTF-8 scripts (such as Cyrillic) and tool-call framing, and delegate compactions cut active context down to at most ~200k tokens so multi-step agent turns do not re-bill 700k+ cached tokens per tool call. When handing over an oversized history, when embedded binary tool payloads exceed `18 MiB` on disk (`FAILED_PRECONDITION: The message size ... exceeds 31.457MB limit.`), or when switching to a smaller-window model triggers a `prompt is too long` rejection, the engine strips oversized binary payloads or compacts earlier history into a new `agy` trajectory, resets the live ACP process, and retries automatically.
- Native Antigravity conversations (from `~/.gemini/antigravity-cli` and sibling `~/.gemini/antigravity`) appear alongside Claude Code and harness sessions on the startup `Recent sessions` screen, via `/resume [id|title]` inside any live session, in `Settings > Chats` (`[ Open ]` / `o`), through `multitool --resume <id|title>`, and through `multitool import agy [id]`.
- Antigravity is signed in through the unmodified `agy login` (`multitool login agy`), checked only via `agy login --status`.

### Isolated or the user's own

A delegate either runs in the user's own Claude Code, Codex or Antigravity setup, with their plugins, servers and rules (CON-145), or isolated, with none of them. A slave of an orchestra always runs isolated (CON-108).

### One conversation in every form

A conversation can move between the harness's own loop, Claude Code, Codex and Antigravity (`agy`). The daemon writes it into each program's own session format and keeps the forms in step, so each program reads a session of its own kind ([ADR 0025](decisions/0025-one-conversation-in-every-form.md), [ADR 0033](decisions/0033-agy-delegate.md), CON-134, CON-136, CON-229). See [Adapters and providers](adapters.md#one-conversation-in-every-form).

## Terms and subscriptions

**The harness runs Claude Code and Codex within their vendors' published rules.** It runs the unmodified programs, each user signs in to their own copy through the vendor's own flow, and the harness never touches those credentials or pays for, resells or routes anyone's usage. The conditions, quoted below, are met point by point. This page quotes the vendors' terms; it is not legal advice.

A plan's usage limits are its user's own: the harness is a tool, and each user keeps to their plan.

What the harness does:

- runs only the **unmodified** vendor binaries, never a patched or repackaged one;

- uses only their **documented** headless interfaces: `claude -p` with `stream-json`, `codex exec --json`, and `agy acp --stdio`;

- leaves the **sign-in to the vendor's own flow** in the vendor's own program. It never reads, stores or passes the credentials, so a delegate is not an `Auth` adapter (CON-57, [ADR 0020](decisions/0020-claude-code-delegate.md));

- never routes requests through plan credentials on behalf of other users. Each user signs in their own client on their own machine;

- keeps Claude Code as Claude Code: its prompt and tools are its own, and the harness only adds to them. Running it as a hidden model behind the harness's own tool loop is rejected in ADR 0020, because it reads as a way round the terms.

What Anthropic's terms say, as read on 2026-11-19 ([Legal and compliance](https://code.claude.com/docs/en/legal-and-compliance)):

- An end user signing in to **the unmodified Claude Code binary with their own Claude subscription** is explicitly not prevented, "including where a platform hosts Claude Code".

- Running Claude Code in a product is allowed on conditions. The binary is not modified, and its built-in sign-in methods are not removed or restricted. Nobody pays for, resells or intermediates Claude usage on the end users' behalf. Each end user authenticates with their own API key, subscription or cloud-provider credentials.

- What developers may not do: offer Claude.ai login in their own app, route requests through plan credentials on behalf of their users, or collect, store or intermediate those credentials. Sign-in completes through Anthropic's own flow.

How the harness meets them: every point in the list above. Each user's own Claude Code is signed in by that user, and the harness only starts it and reads its stream.

What is for the project's owner, not for the users:

- The same page says that preinstalling or running Claude Code in a product, "e.g. in hosted sandboxes or other agent infrastructure", requires its maker to agree to Anthropic's **Commercial Terms**, unless agreed otherwise with Anthropic. This is a contract between Anthropic and a product's maker, not a consent screen for users: each user already agreed to Anthropic's terms when signing in to their own Claude Code. multitool hosts nothing: each user installs and runs their own Claude Code on their own machine. Whether that clause applies to a local tool is the owner's call.

- Q-33 asked whether the delegate may ship in the default build. The terms above answer it, and the owner settled it on 2026-11-19: the cargo feature `claude-code` is in the default build. `--no-default-features`, or `--no-claude-code` in `run.sh` and `install.sh`, builds without it.

- The harness's own loop does not offer a Claude subscription sign-in at all: Anthropic models there take an API key ([ADR 0019](decisions/0019-vendor-documented-sign-in.md)).

## Limits and status

- Built: Claude Code in the `oneshot` mode, Codex, and Google Antigravity (`agy`) over ACP. The `session` mode for Claude Code, one long process per tab, is a choice left to measurement (Q-34). Long sessions are Q-35.
- Ollama runs in the harness's own loop, on its own API (CON-190), not as a delegate. A delegate against Ollama stays open (journal#1222).
- What a delegate can do depends on its own program and version; the harness shows its events and does not change them.
- Claude Code must know `--permission-prompts`, which the harness's permission rules use. An older one (2.1.251 had none) answers 'unknown option'; the harness then says its version and to run `claude update` (journal#1619).

## Specs and decisions

- [ADR 0020](decisions/0020-claude-code-delegate.md): Claude Code as a delegate agent.
- [ADR 0033](decisions/0033-agy-delegate.md) and [spec/agy-adapter.md](spec/agy-adapter.md): Google Antigravity CLI (`agy`) delegate adapter specification.
- [ADR 0019](decisions/0019-vendor-documented-sign-in.md): a subscription sign-in ships only where the vendor documents one.
- [ADR 0023](decisions/0023-the-log-is-the-conversation.md) and [ADR 0025](decisions/0025-one-conversation-in-every-form.md): the log is the conversation, in every form.
- IF-17, CON-57, CON-58, CON-61, CON-108, CON-133, CON-134, CON-136, CON-145, CON-229, Q-33, Q-34, Q-35.
