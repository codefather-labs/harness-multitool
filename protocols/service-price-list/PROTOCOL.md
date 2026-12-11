---
protocol: 1
name: service-price-list
title: Service menu, price list and booking page
description: A clear list of your services, prices, common questions and a direct booking button for a tutor, studio, consultant or craftsperson.
author: harness-multitool
version: 1
---

## Goal
One straightforward web page for an independent service provider — tutor, coach, barber, repair master, designer, photographer, or consultant — showing what you offer, what each package includes and costs, answers to frequent questions, and a button that opens direct booking via your calendar link or messenger. You keep full ownership of the files and hosting.

## Ask first
Ask one thing at a time, in plain words, and wait for the answer:
- What service you provide, your name or business name, and your city or whether you work online.
- Your services or packages (3 to 8 items): name, what is included, duration, and price (fixed, "from X", or "by quote").
- How a client books you right now: a public booking calendar link (Calendly, Cal.com, etc.), Telegram, WhatsApp, or phone/email.
- Three to five questions clients ask you most often before booking (cancellation, preparation, payment methods, location); offer to suggest common ones for their field.
- Optional photos of your work or workspace in this folder.
- Style and colours (offer three clear moods) and whether to publish online now.

## Rules
- Use everyday language. Never use developer jargon without a plain explanation.
- Never ask for or accept passwords, API keys, payment secrets, or account tokens in chat. Only public booking or payment links go on the page.
- Build with plain HTML and CSS in `site/` — no frameworks, no monthly SaaS lock-in, no hidden scripts or trackers.
- Prices and booking action must be readable on a small phone screen without pinching or horizontal scrolling.
- Do not invent reviews, certificates, or guarantees the person did not give.
- Show phone and desktop screenshots and wait for explicit approval before publishing anywhere.
- Keep strictly to this goal; if asked for a custom database backend or multi-staff CRM, explain it is outside this protocol and offer the nearest alternative below, finishing this page first, or stopping.

## Steps
1. Collect the answers one by one and write them into `brief.md`.
2. Build `site/index.html` and `site/style.css` with clear service cards, transparent pricing, FAQ items (`<details>`), and prominent booking buttons.
3. Open the page at phone width and desktop width, take screenshots of both, and verify every booking link target.
4. Refine copy, prices, or colours based on the person's feedback and show updated screenshots.
5. Guide the person step by step to publish `site/` on their own static hosting account, or package `site/` for later upload if they prefer.
6. Write `README.md` in plain words showing how to edit a price, add a new service card, or change the booking link.

## Alternatives
- If prices depend on project scope: present clear starting tiers ("Small / Standard / Custom") with concrete examples of what fits each tier.
- If the person wants a pre-filled booking message on WhatsApp or Telegram: use a public deep link (`https://t.me/...` or `https://wa.me/...?text=...`) so clients tap once to message the chosen service name.
- If the person also wants deposit payments: add a public payment link from their own payment provider dashboard alongside the booking button, with zero secret keys in code.
- If the person wants a printable counter sheet or QR code poster: include a clean print layout in `style.css` so the price list prints neatly on one page.

## Result
- [ ] Phone-width screenshot showing services, prices, FAQ, and booking button without overflow.
- [ ] Desktop-width screenshot of the complete page.
- [ ] Every booking link tested and pointing to the person's chosen public booking channel.
- [ ] `site/` folder with `index.html`, `style.css`, assets, and plain-language `README.md`.
- [ ] Published URL opened and screenshotted, or finished folder handed over by choice.
- [ ] Zero passwords, API keys, or secrets in any file or in the chat.
