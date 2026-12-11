---
protocol: 1
name: personal-cv-portfolio
title: Personal CV and printable portfolio page
description: A clean CV and portfolio site that reads well on phones and prints cleanly to PDF, published under your own hosting account.
author: harness-multitool
version: 1
---

## Goal
One fast personal CV and portfolio page for a specialist, freelancer, or job seeker: who you are, your work samples, your experience, and how to reach you — plus a print stylesheet so "Save as PDF" in any browser produces a crisp one- or two-page resume. Every file and hosting account stays yours alone.

## Ask first
Ask one thing at a time, in plain words, and wait for the answer:
- Your full name (or professional name) and the role or headline you want at the top.
- A short summary (two or three sentences) of what you do and who you help; offer to draft it from rough notes.
- Three to five projects, case studies, or roles you want to feature (what you did and what changed).
- Your skills, education, or languages, if you want them shown.
- Optional portrait or project screenshots: which files in this folder to include (or none).
- How people should contact you: public email, LinkedIn, Telegram, GitHub, or a calendar link.
- Visual style: offer three simple looks (clean editorial, dark studio, or warm paper) and where to publish.

## Rules
- Speak plainly with zero jargon; explain any technical step in one short sentence.
- Never ask for, and never accept in the chat, any password, login code, API key, or secret token. The person logs into their hosting account in their own browser window.
- Plain HTML and CSS in one folder (`site/`), with `@media print` rules so printing to PDF hides navigation buttons, keeps clean page breaks, and fits A4 / Letter paper neatly.
- No JavaScript framework, no build step, no tracking scripts, no cookie banners, and no third-party analytics unless explicitly requested.
- Mobile-first layout that loads immediately and keeps high text contrast.
- Show desktop, mobile, and print-preview screenshots before publishing, and publish only when the person approves.
- Stay within this goal. If asked for something outside it, state that clearly and offer the closest alternative below, finishing this CV first, or stopping the protocol.

## Steps
1. Ask the questions above one by one and save the agreed brief in `brief.md`.
2. Build `site/index.html`, `site/style.css` (including `@media print`), and copy any approved images into `site/`.
3. Render the page at mobile width (`390px`), desktop width (`1440px`), and print layout, capture screenshots (and a sample `cv.pdf` if Chrome/Chromium headless is available), and show them to the person.
4. Apply any wording or layout revisions the person requests and re-check the screenshots.
5. Walk the person through publishing `site/` on their own free static host (such as GitHub Pages, Cloudflare Pages, or Netlify Drop) without ever touching their credentials, or leave the ready-to-upload folder if they prefer to publish later.
6. Write `README.md` explaining in plain words how to update a job entry, swap a photo, export a fresh PDF, and re-upload.

## Alternatives
- If the person already has an old PDF or text resume: offer to read it from the project folder and draft all sections from it first so they only confirm or tweak.
- If the person wants two language versions (for example English and Russian): create `site/index.html` and `site/ru/index.html` with a simple language switch link between them.
- If the person does not want their email or phone public on the web: show only a messenger/LinkedIn button on the web page while keeping contact details easy to fill in before printing a private PDF.
- If publishing online is not wanted yet: deliver the finished `site/` folder, `cv.pdf` (when available), and `README.md`.

## Result
- [ ] Mobile screenshot of the CV and portfolio page.
- [ ] Desktop screenshot of the CV and portfolio page.
- [ ] Print-ready layout verified (print screenshot or generated `cv.pdf`).
- [ ] `site/` folder with `index.html`, `style.css`, assets, and plain-language `README.md`.
- [ ] Live published URL verified with a screenshot, or local folder handed over by choice.
- [ ] No password, token, or secret appears anywhere in the files or conversation.
