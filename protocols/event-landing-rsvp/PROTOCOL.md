---
protocol: 1
name: event-landing-rsvp
title: Event page with schedule, map link, calendar file and RSVP
description: An invitation and landing page for a meetup, workshop, webinar or celebration, with a one-tap calendar `.ics` download and RSVP link.
author: harness-multitool
version: 1
---

## Goal
One clear event page for a workshop, meetup, open day, webinar, or private celebration: what it is, date and time (with timezone), venue or online join info, agenda, speaker or host notes, a downloadable `.ics` calendar file so guests add it to Apple/Google/Outlook Calendar in one tap, and an RSVP button linked to the host's own form or messenger.

## Ask first
Ask one thing at a time, in plain words, and wait for the answer:
- The event's title, one-sentence purpose, and who is invited.
- Exact date, start and end time, and city/timezone.
- Where it happens: street address (and a public Google/Apple/2GIS map link) for an in-person event, or how online guests receive the join link.
- The schedule or agenda (3 to 6 time slots or highlights) and who is hosting or speaking.
- Whether attendance is free or ticketed, and where guests should RSVP (a public Google Form / Tally / Luma link, email `mailto:`, or Telegram/WhatsApp link).
- Visual mood (offer three fitting styles) and any cover image in this folder.
- Where the person wants to publish the page.

## Rules
- Speak simply and avoid technical jargon.
- Never ask for or accept passwords, secret API tokens, or private meeting admin links in chat. If the online meeting link should stay private to registered guests, put it only inside the host's RSVP confirmation, never on the public HTML page.
- Plain HTML, CSS, and a valid standard `event.ics` (RFC 5545 `VCALENDAR` / `VEVENT` with accurate UTC or `TZID` timestamps) in `site/`.
- No JavaScript framework, no third-party tracking scripts, and mobile-first readability.
- Double-check date, weekday, time, and timezone consistency between the visible text and `site/event.ics`.
- Show mobile and desktop screenshots and get approval before publishing.
- Stay within this goal; if asked for a custom ticketing payment processor or seat-map database, state it is outside this protocol and offer the closest alternative below, finishing this page first, or stopping.

## Steps
1. Ask the questions above one by one and record the confirmed event details in `brief.md`.
2. Generate `site/event.ics` matching the exact start/end date, timezone, title, location, and summary, and verify its lines and date math.
3. Build `site/index.html` and `site/style.css` featuring the hero details, RSVP button, "Add to Calendar (.ics)" link, schedule, location/map button, and host FAQ.
4. Open the page at phone width and desktop width, take screenshots of both, and verify `event.ics` downloads cleanly.
5. Apply any changes the host asks for and re-verify screenshots and `event.ics`.
6. Guide the host through publishing `site/` under their own static hosting account (or hand over the folder for private sharing).
7. Write `README.md` explaining in plain words how to change the time, room, agenda, or RSVP link and update `event.ics`.

## Alternatives
- If the host does not have an RSVP form yet: walk them in four plain steps through creating a free form in their own Google Forms or Tally account and pasting only its public share link.
- If the event is private and should not be indexed by search engines: add `<meta name="robots" content="noindex, nofollow">` and suggest sharing via an unguessable path or private messenger.
- If the event is sold out or over: show how to switch the RSVP button to "Waitlist" or "Event ended — slides & recap" in one edit.
- If publishing online is skipped: hand over `site/` (with `event.ics`) and `README.md`.

## Result
- [ ] Phone-width screenshot of the event page.
- [ ] Desktop-width screenshot of the event page.
- [ ] Valid `site/event.ics` matching the displayed date, weekday, start/end time, and location.
- [ ] RSVP and map/calendar links verified.
- [ ] `site/` folder with `index.html`, `style.css`, `event.ics`, and plain-language `README.md`, plus live URL screenshot if published.
- [ ] No password, secret key, or private host credential in any file or in the chat.
