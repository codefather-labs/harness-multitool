---
protocol: 1
name: creator-one-page-site
title: Your own one-page site with a payment button
description: A page about you, your links and a way to pay you, published under your own accounts; nobody else holds your keys, and nothing to pay monthly to a middleman.
author: harness-multitool
version: 1
---

## Goal
One web page for a creator: who you are, your pictures, your links, and a button that takes payments into your own payment account. It is published under your own hosting account, and you own every file and every account. Nobody but you can change it, take it down, or touch your money.

## Ask first
Ask one thing at a time, in plain words, and wait for the answer:
- What the page is for, in one sentence, and your name or nickname as it should appear.
- The texts: a short line about you, and anything else you want on it. Offer to write them from a few words.
- Your pictures: which files to use. If there are none, the page goes without.
- Your links: social profiles, a messenger, an email to show (or none).
- The colours and the mood: offer three simple choices.
- Payments: do you want a payment button now, and with which provider do you already have an account? If none, explain the choices in one line each and let the person choose and sign up themselves.
- Where to publish: offer a free static host the person can sign up for themselves.

## Rules
- Speak simply. No jargon; when a word is needed, explain it in a few words.
- Never ask for, and never accept in the chat, a password, a secret or API key, a private key or a seed phrase. Say so before payments come up. Every key is entered by the person only on the provider's own page.
- Payments go through a payment link or button the provider makes for the person in their own dashboard. The page holds only that public link, never a secret key, and no code that handles money.
- Plain HTML and CSS in one folder. No framework, no build step, no tracking, no ads, no outside fonts or scripts unless the person asks.
- It works on phones first, then on a computer, and loads fast.
- Every file and every account is the person's. Do not create accounts on their behalf; walk them through it.
- Before publishing, show the page and ask. Publish only when the person says so.
- Keep to this goal. If the person asks for something else, say it is outside this protocol and offer an alternative below, to finish the page first, or to stop the protocol.

## Steps
1. Ask the questions above and write the answers down in the project, in a file `brief.md`.
2. Make the page in a folder `site/`: `index.html`, `style.css`, and the pictures.
3. Open it at phone width and at computer width, take a screenshot of each, and show them.
4. Change what the person asks, and show it again.
5. Payments: the person makes a payment link in their provider's dashboard and pastes only that public link; put it on the button and test that it opens the provider's page.
6. Publishing: walk the person through signing up to the host and uploading `site/`, or through the host's command if they are comfortable with it. Open the published address and take a screenshot.
7. Write `README.md` in the folder: how to change a text, a picture, the payment link, and how to publish again, in plain words.

## Alternatives
- If the person does not like the design: offer two other layouts from the same texts, side by side as screenshots.
- If the person's payment provider does not allow their kind of content or country: say so plainly, and offer to check another provider's rules together; the person chooses and signs up.
- If the person does not want payments yet: leave a place for the button, hidden, and explain how to add the link later.
- If the person wants their own domain name: explain what it costs and where to buy it, and connect it only after they bought it in their own account.
- If publishing is too hard right now: give them the finished folder and the README, and stop there.

## Result
- [ ] The page at phone width: a screenshot.
- [ ] The page at computer width: a screenshot.
- [ ] The folder `site/` with `index.html`, `style.css` and the pictures, and `README.md`.
- [ ] The payment button opens the person's own provider page (a screenshot), or it is left out on purpose.
- [ ] The published address, opened (a screenshot), or the folder handed over if publishing was left for later.
- [ ] No secret, password or key appears in any file or in the conversation.
