---
protocol: 1
name: telegram-faq-intake-bot
title: Telegram FAQ and client intake bot under your own token
description: A small Telegram bot that answers common questions with buttons and forwards new client requests straight to you, reading its token only from your local `.env`.
author: harness-multitool
version: 1
---

## Goal
One small, self-contained Telegram bot for a business owner, creator, or community host: visitors tap menu buttons to read instant answers to common questions, or answer 3 to 5 short intake questions whose summary the bot sends straight to the owner's own Telegram chat. You create the bot yourself in `@BotFather`, keep the token strictly in your own local `.env` file (never in chat and never in git), and own every file.

## Ask first
Ask one thing at a time, in plain words, and wait for the answer:
- What the bot is for, and the welcome message a visitor should see when they press Start.
- Three to six FAQ buttons and the short answer each button should give (prices, hours, delivery, rules, etc.); offer to draft them from rough points.
- The 3 to 5 intake questions the bot should ask when someone taps "Leave a request" (for example: name, what they need, preferred time, contact).
- Confirmation message shown to the visitor once their request is sent.
- Where the person plans to run the bot (their own computer while working, or a small VPS they already have).

## Rules
- Speak simply. Explain every step in plain everyday words.
- **Strict secret rule:** Say up front, before `@BotFather` is mentioned, that the person must **never paste their bot token or server password into the chat**. Create `.env.example` with `TELEGRAM_BOT_TOKEN=` and `OWNER_CHAT_ID=`, put `.env` in `.gitignore` first thing, and tell the person to paste their token directly into `.env` on their own machine using their text editor. Never read `.env` back into the conversation or print its token!
- Keep the code minimal, readable, and dependency-light in `bot/` (a single clean Python or Node.js script using the official Telegram Bot HTTP API over `https://api.telegram.org`, with long polling so no webhook domain or SSL setup is required to start).
- Include basic flood/length safety (trim overly long answers, ignore unknown group chatter unless configured) and store no visitor messages on third-party servers.
- Test the bot logic locally with an automated dry-run / mock API test so every FAQ button and intake flow is verified without exposing any real token in logs.
- Stay within this goal; if asked for in-bot card processing, crypto wallets, or multi-operator CRM dashboards, explain it is outside this protocol and offer the closest alternative below, finishing this bot first, or stopping.

## Steps
1. Ask the questions above one by one and write the agreed button tree and intake flow in `brief.md`.
2. Create `.gitignore` (ignoring `.env`, `__pycache__/`, `node_modules/`, `*.log`) and `.env.example` before any bot code is written.
3. Build the bot in `bot/` reading `TELEGRAM_BOT_TOKEN` and `OWNER_CHAT_ID` strictly from environment / `.env`, plus a `--check` or unit test mode that exercises `/start`, every FAQ button, and a full intake submission against a local fake Telegram API.
4. Run the automated check/test suite and show the passing output.
5. Walk the person in plain steps through:
   - getting a token from `@BotFather` and saving it in `.env` themselves (never in chat),
   - finding their own `OWNER_CHAT_ID` (the bot can print the incoming `chat.id` locally on `/whoami` when `OWNER_CHAT_ID` is empty, without ever printing the token), and
   - starting the bot and testing one real request on their phone.
6. Write `README.md` (and optional `systemd` / startup instructions if they run a Linux VPS) explaining in plain words how to edit FAQ answers, change intake questions, and restart the bot.

## Alternatives
- If the person does not want an intake questionnaire: keep only the FAQ button menu plus a direct link button (`https://t.me/<username>`) to message the owner personally.
- If the person wants requests saved to a local CSV file as well as forwarded in Telegram: append each completed intake to a git-ignored `requests.csv` on their machine.
- If keeping a bot process running 24/7 is inconvenient right now: explain that Telegram shows messages waiting until the bot starts on their computer, or offer `service-price-list` as a zero-server static web alternative.

## Result
- [ ] `.gitignore` (excluding `.env`) and `.env.example` created before any live run.
- [ ] `bot/` folder with the complete FAQ menu and intake forwarding bot plus plain-language `README.md`.
- [ ] Automated local dry-run / test of `/start`, every FAQ button, and full intake submission passing.
- [ ] Live phone check confirmed by the owner (or ready-to-run folder handed over if they prefer to enter `.env` later).
- [ ] No Telegram bot token, password, or secret appears in git, in logs, or anywhere in the conversation.
