#!/usr/bin/env node
// CON-218 (journal#1982): the agent's search on the dashboard's Mind maps tab, in a headless Chrome
// of its own, against the live demo of crates/daemon/tests/project_feed.rs:
//   MT_PROJECT_DASH_LIVE=300 MT_PROJECT_DASH_URL=/tmp/u cargo test -p harness-daemon --test project_feed project_dashboard_live_demo
//   node tools/dash_search.mjs /tmp/u <proof dir> [word]
// The page's answer must be the daemon's own GET …/search for the same words: the same entries in
// the same order and the same linked; the lit nodes exactly those whose refs meet them; the raw
// answer the same JSON; Esc clears; a hostile query stays text.
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync, mkdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [urlFile, proofDir, wordArg] = process.argv.slice(2);
mkdirSync(proofDir, { recursive: true });
const url = readFileSync(urlFile, "utf8").trim();
const port = 9200 + Math.floor(Math.random() * 400);
const profile = mkdtempSync(join(tmpdir(), "dsearch"));
const chrome = spawn("google-chrome", ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, "--hide-scrollbars", "--enable-unsafe-swiftshader", "about:blank"], { stdio: "ignore", detached: true });
// Chrome runs in a process group of its own, ended whole however this script ends: a browser left
// behind keeps its GPU process rendering in software at full CPU (journal#2037).
const killChrome = () => { try { process.kill(-chrome.pid, "SIGKILL"); } catch {} try { rmSync(profile, { recursive: true, force: true }); } catch {} };
process.on("exit", killChrome);
for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(sig, () => process.exit(1));
process.on("uncaughtException", (e) => { console.error(e); process.exit(1); });
process.on("unhandledRejection", (e) => { console.error(e); process.exit(1); });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let t;
for (let i = 0; i < 50 && !t; i++) { try { t = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((x) => x.type === "page"); } catch {} if (!t) await sleep(200); }
const ws = new WebSocket(t.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let id = 0; const waiting = new Map(); const errors = [];
ws.onmessage = (e) => { const m = JSON.parse(e.data); if (m.id) waiting.get(m.id)?.(m); if (m.method === "Runtime.exceptionThrown") errors.push(m.params.exceptionDetails.exception?.description || m.params.exceptionDetails.text); };
const send = (method, params = {}) => new Promise((r) => { const i = ++id; waiting.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
const js = async (e) => { const r = await send("Runtime.evaluate", { expression: e, returnByValue: true, awaitPromise: true }); if (r.result?.exceptionDetails) throw new Error(JSON.stringify(r.result.exceptionDetails).slice(0, 400)); return r.result?.result?.value; };
const shot = async (name) => { const r = await send("Page.captureScreenshot", { format: "png" }); writeFileSync(join(proofDir, name), Buffer.from(r.result.data, "base64")); };
await send("Runtime.enable"); await send("Page.enable");
const res = {};
async function open(width, height, mobile, theme) {
  await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile });
  const u = new URL(url); u.hash = "mindmaps";
  await send("Page.navigate", { url: u.toString() });
  await sleep(500);
  await js(`localStorage.setItem("mt-theme", "${theme}"); true`);
  await send("Page.reload");
  for (let i = 0; i < 60 && !(await js(`store.entries.size > 0 && store.maps.size > 0 && graph.nodes.size > 1`).catch(() => false)); i++) await sleep(250);
  await sleep(1500);
}
await open(1440, 900, false, "dark");
// A word that is in some entry that a map node refers to.
const word = wordArg || await js(`(() => { for (const n of graph.nodes.values()) for (const r of n.refs || []) { const e = store.entries.get(r); const w = e && (e.body.match(/[A-Za-z]{6,}/) || [])[0]; if (w) return w; } return "dashboard"; })()`);
res.word = word;
res.box_shown = await js(`!document.getElementById("gsearch").hidden`);
await js(`(() => { const q = document.getElementById("gq"); q.value = ${JSON.stringify(word)}; document.getElementById("gsearch").requestSubmit(); return true; })()`);
for (let i = 0; i < 40 && !(await js(`!!searchState`)); i++) await sleep(150);
await sleep(1500);
const direct = await js(`(async () => { const p = new URLSearchParams(location.search); p.set("q", ${JSON.stringify(word)}); p.set("depth", "2"); return await (await fetch(location.pathname.replace(/\\/$/, "") + "/search?" + p)).json(); })()`);
const page = await js(`({ found: [...document.querySelectorAll("#gresults .gr-item:not(.linked)")].map((e) => +e.dataset.id), linked: [...document.querySelectorAll("#gresults .gr-item.linked")].map((e) => +e.dataset.id), raw: document.querySelector("#gresults pre").textContent })`);
res.direct = { entries: (direct.entries || []).map((e) => e.id), linked: (direct.linked || []).map((e) => e.id) };
res.page = { found: page.found, linked: page.linked };
res.same_entries = JSON.stringify(page.found) === JSON.stringify(res.direct.entries);
res.same_linked = JSON.stringify(page.linked) === JSON.stringify(res.direct.linked);
res.raw_same = JSON.stringify(JSON.parse(page.raw)) === JSON.stringify(direct);
res.lit = await js(`(() => { const f = new Set(searchState.found), l = new Set(searchState.linked); let want = 0, got = 0; for (const n of graph.nodes.values()) { const k = n.kind !== "project" && (n.refs || []).some((r) => f.has(r) || l.has(r)); if (k) want++; if (graph.searchRank(n)) got++; } return { want, got }; })()`);
await shot("search-dark.png");
await js(`(() => { document.querySelector("#gresults pre").hidden = false; return true; })()`);
await shot("search-raw-dark.png");
// Esc clears.
await js(`(() => { document.getElementById("gq").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); return true; })()`);
await sleep(300);
res.esc_clears = await js(`document.getElementById("gresults").hidden && graph.search === null`);
// A hostile query: shown as text, nothing runs.
await js(`(() => { window.__pwned = false; const q = document.getElementById("gq"); q.value = "<img src=x onerror=window.__pwned=1> \\" OR 1=1 --"; document.getElementById("gsearch").requestSubmit(); return true; })()`);
await sleep(1500);
res.hostile = { pwned: await js(`window.__pwned`), shown: await js(`!document.getElementById("gresults").hidden`) };
// Light, and a phone.
await open(1440, 900, false, "light");
await js(`(() => { const q = document.getElementById("gq"); q.value = ${JSON.stringify(word)}; document.getElementById("gsearch").requestSubmit(); return true; })()`);
await sleep(2500); await shot("search-light.png");
await open(390, 844, true, "dark");
await js(`(() => { const q = document.getElementById("gq"); q.value = ${JSON.stringify(word)}; document.getElementById("gsearch").requestSubmit(); return true; })()`);
await sleep(2500); await shot("search-phone.png");
res.phone_sheet = await js(`(() => { const r = document.getElementById("gresults").getBoundingClientRect(); // A sheet across the page, above the bottom tab bar.
  return r.left <= 2 && r.right >= innerWidth - 2 && r.top > innerHeight * 0.3; })()`);
// The embed mode has no search box.
const e = new URL(url); e.searchParams.set("embed", "graph");
await send("Page.navigate", { url: e.toString() }); await sleep(2500);
res.embed_has_no_box = await js(`document.getElementById("gsearch").hidden`);
res.errors = errors;
res.ok = res.box_shown && res.direct.entries.length > 0 && res.same_entries && res.same_linked && res.raw_same && res.lit.want === res.lit.got && res.lit.got > 0 && res.esc_clears && res.hostile.pwned === false && res.phone_sheet && res.embed_has_no_box && errors.length === 0;
writeFileSync(join(proofDir, "search.json"), JSON.stringify(res, null, 1));
console.log(JSON.stringify(res, null, 1));
killChrome(); process.exit(res.ok ? 0 : 1);
