# Protocols (CON-223)

A **protocol** is one Markdown file, `PROTOCOL.md` in a folder named after it, that you hand to an agent to get one concrete result, done the right way: one action, for one person, with its end result written down. It is written once, for a case, and anyone with the same case can run it again: a person who is not an engineer or a prompt engineer gets the result from their own agent subscription, without a middleman, and without drifting on the way.

Status: built (journal entries 2087 to 2102): the format, the library, the tools, binding a session with its cards in the window and on Telegram, and the site's Protocols tab with a link per protocol.

## Not a skill

A skill is know-how an agent picks up by itself when a task matches it, reused from project to project. A protocol is chosen by you for one action, binds the whole session to its goal, and ends only when its result is shown to you, item by item.

## The file

```markdown
---
protocol: 1
name: creator-one-page-site
title: A one-page site with a payment button, that you own
description: Your page, your hosting account, your payment account; no one else holds your keys.
---

## Goal
One page about you, with your links and a payment button, published under your own accounts.

## Ask first
- What the page is for, your texts and pictures, your colours.
- Where you want it published.

## Rules
- Plain HTML and CSS; works on phones; no tracking.
- Never ask for a secret key, a password or a seed phrase: you enter them only in the provider's own page.
- You own every file and every account.

## Steps
1. ...

## Alternatives
- If you do not like the design, offer two other layouts from the same texts.
- If the payment provider is not available in your country, offer another and say what differs.

## Result
- [ ] The page, as a phone screenshot and a desktop one.
- [ ] Its files in one folder.
- [ ] How to publish it, in three steps, done once with you.
```

## Where protocols live

- `.harness/protocols/<name>/PROTOCOL.md` in a project, and `~/.harness/protocols/<name>/PROTOCOL.md` for every project, then the live public catalogue from `protocols/index.json` in `codefather-labs/harness-multitool` (`https://raw.githubusercontent.com/codefather-labs/harness-multitool/main/protocols/index.json`, also served at `https://harness-multitool.dev/protocols/index.json`; overridable via `MULTITOOL_PROTOCOLS_URL`, falling back to multitool's embedded `BUILT_IN` list when offline); precedence is `project > user > site > multitool`. The folder is the protocol, as a skill's folder holds its SKILL.md.
- The public starter catalogue lives in harness-multitool's repository under `protocols/<name>/PROTOCOL.md` (`creator-one-page-site`, `personal-cv-portfolio`, `reverse-engineering`, `service-price-list`, `event-landing-rsvp`, `telegram-faq-intake-bot`), embedded in `multitool` and served on the site: `https://harness-multitool.dev/protocols/<name>` is a protocol's link to share, its raw file is at `<link>/PROTOCOL.md`, `https://harness-multitool.dev/protocols/index.json` lists the live catalogue for `protocol_list`, and each card offers a one-click `multitool --protocol https://harness-multitool.dev/protocols/<name>` launch line.
- **Publishing a protocol:** additions to the public catalogue on `harness-multitool.dev/protocols/` go through reviewed pull requests adding `protocols/<name>/PROTOCOL.md` (validated by `multitool protocol check`, containing zero secrets or middleman lock-in). Anyone may also host a `PROTOCOL.md` at their own `https://` URL (at most 64 KB) — including browser-copied GitHub (`https://github.com/<owner>/<repo>/blob/<ref>/<path>.md`) or GitLab (`/-/blob/`) `.md` links, which `multitool` rewrites to raw Markdown automatically — and share that URL directly: `multitool --protocol <https-url>` fetches, validates, and displays it on the approval card before binding.
- Agents list, read, write, change and delete them with `protocol_list`, `protocol_show`, `protocol_create`, `protocol_edit`, `protocol_delete`.

## Running one

- In the window: `/protocol <name, file or link>`; `/protocol off` stops it; `/protocols` lists them.
- From the command line: `multitool --protocol <name, file or link>` opens a new session tab and proposes that protocol on the first frame; `multitool protocol list`, `show`, `new <name>`, `check <file>`, `get <link>`.
- In a PASM pipeline (optional, CON-216, [pipelines.md](pipelines.md)): attach `protocol = "<name or path>"` or `[protocols]` `<state> = "<name or path>"` in `.harness/pasm/<pipeline>/pipeline.toml` (or via `pasm_create`) to augment those states' instructions automatically with the protocol's rules.
- On Telegram: send its link, or the `PROTOCOL.md` file, to the bot.
- Give the agent a protocol's link: it downloads it into `.harness/protocols/<name>/PROTOCOL.md` (`protocol_get`, or `multitool protocol get <link>`), and shows it to you.

You see the protocol first, as a card: its goal, what it will ask you, what you get, and where it came from. You approve it in the window or with its Telegram buttons; the first answer decides. Then the agent asks what it needs, one thing at a time, works by the protocol's rules, and shows you each result item with its evidence. It ends when you accept that result, on its own card. While it runs, the status line says PROTOCOL and its title, and each step shows in the conversation as a card.

The protocol holds against drift. When something you ask is not in its goal, rules or alternatives, the agent says so plainly and offers the nearest alternative, finishing the result first, or stopping the protocol; it does not quietly follow, nor lower the quality the rules set.

## Behavioral protocol & text-instruction message hooks (CON-242)

In addition to binding a single goal-driven protocol with `mode__protocol`, any behavioral protocol `.md` file or inline text instruction can be attached to **`pre-message`** (`UserPromptSubmit`) or **`post-message`** (`Stop`) hooks across three scopes:

- `session` (`<data_dir>/session_hooks/<session_id>.json`) — applies to this conversation only.
- `project` (`<project>/.harness/message_hooks.json`) — applies to every session in this project.
- `global` (`~/.harness/message_hooks.json`) — applies to every Multitool session for this user.

Agents on every adapter (own loop, Claude Code, Codex, Antigravity, OpenCode) have `hook_list`, `hook_create`, and `hook_delete` (`hook_create` and `hook_delete` ask for user approval). When you give a standing behavioral preference (for example, how to address you or a recurring check), the agent offers to save it as a behavioral protocol (`protocol_create`) and attach it via `hook_create`. Every firing hook is shown in the conversation inside a framed `HOOK` card labelled `<name> [<scope>]`.

## Safety

A protocol from someone else is only text until you approve it. It cannot give the agent any permission, and the harness's own rules still hold. Under a protocol the agent never asks for your keys, passwords or seed phrases.
