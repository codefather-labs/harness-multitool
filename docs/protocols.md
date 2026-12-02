# Protocols (planned, CON-223)

A **protocol** is one Markdown file you hand to an agent to get one concrete result, done the right way: one action, for one person, with its end result written down. It is written once, for a case, and anyone with the same case can run it again: a person who is not an engineer or a prompt engineer gets the result from their own agent subscription, without a middleman, and without drifting on the way.

Status: specified and planned (journal entries 2087 to 2094), not built yet.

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

- `.harness/protocols/<name>.protocol.md` in a project, and `~/.harness/protocols/` for every project; the project's wins on a name.
- Agents list, read, write, change and delete them with `protocol_list`, `protocol_show`, `protocol_create`, `protocol_edit`, `protocol_delete`.

## Running one

- In the window: `/protocol <name or file>`; `/protocol off` stops it.
- From the command line: `multitool --protocol <name or file>`.
- On Telegram: send the `.protocol.md` file to the bot.

You see the protocol first and approve it, in the window or on Telegram. Then the agent asks what it needs, one thing at a time, works by the protocol's rules, and shows you each result item with its evidence. It ends when you accept.

The protocol holds against drift. When something you ask is not in its goal, rules or alternatives, the agent says so plainly and offers the nearest alternative, finishing the result first, or stopping the protocol; it does not quietly follow, nor lower the quality the rules set.

## Safety

A protocol from someone else is only text until you approve it. It cannot give the agent any permission, and the harness's own rules still hold. Under a protocol the agent never asks for your keys, passwords or seed phrases.
