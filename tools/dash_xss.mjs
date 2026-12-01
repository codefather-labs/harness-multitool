#!/usr/bin/env node
// CON-215 (journal#1866): the project dashboard shows hostile data as text, everywhere. Against the
// hostile demo of crates/daemon/tests/project_feed.rs, served on the daemon's main port (no CSP,
// so it is the page's own escaping that is tested):
//   MT_PROJECT_DASH_HOSTILE=300 MT_PROJECT_DASH_URL=/tmp/x cargo test -p harness-daemon --test project_feed project_dashboard_hostile_demo
//   node tools/dash_xss.mjs /tmp/x <proof dir>
// Every payload would set window.__pwned (or a frame's parent's) if it ran. Each tab, each opened
// view and each sheet is visited; the payloads' text must show literally.
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync, mkdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [urlFile, proofDir] = process.argv.slice(2);
mkdirSync(proofDir, { recursive: true });
const url = readFileSync(urlFile, "utf8").trim();
const port = 9100 + Math.floor(Math.random() * 400);
const profile = mkdtempSync(join(tmpdir(), "mt-xss"));
const chrome = spawn("google-chrome", ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, "--window-size=1440,900", "about:blank"], { stdio: "ignore", detached: true });
// Chrome runs in a process group of its own, ended whole however this script ends: a browser left
// behind keeps its GPU process rendering in software at full CPU (journal#2037).
const killChrome = () => { try { process.kill(-chrome.pid, "SIGKILL"); } catch {} try { rmSync(profile, { recursive: true, force: true }); } catch {} };
process.on("exit", killChrome);
for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(sig, () => process.exit(1));
process.on("uncaughtException", (e) => { console.error(e); process.exit(1); });
process.on("unhandledRejection", (e) => { console.error(e); process.exit(1); });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let target;
for (let i = 0; i < 50 && !target; i++) { try { target = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((x) => x.type === "page"); } catch {} await sleep(200); }
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let id = 0;
const waiting = new Map();
const dialogs = [];
ws.onmessage = (e) => {
  const m = JSON.parse(e.data);
  if (m.id) waiting.get(m.id)?.(m);
  if (m.method === "Page.javascriptDialogOpening") dialogs.push(m.params.message);
};
const send = (method, params = {}) => new Promise((r) => { const i = ++id; waiting.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
const js = async (expr) => { const r = await send("Runtime.evaluate", { expression: expr, returnByValue: true, awaitPromise: true }); if (r.result.exceptionDetails) throw new Error(JSON.stringify(r.result.exceptionDetails).slice(0, 400)); return r.result.result.value; };
const mouse = (type, x, y) => send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
await send("Page.enable");
await send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
await send("Page.navigate", { url: url + "#journal" });
await sleep(4000);

const results = { steps: [] };
const pwned = () => js(`(() => { const f = [...document.querySelectorAll("iframe")].length; return { pwned: window.__pwned ?? null, iframes: f, imgs: [...document.querySelectorAll("img")].filter((i) => i.getAttribute("src") === "x").length, svgOnload: [...document.querySelectorAll("svg[onload]")].length, scripts: document.scripts.length, shadowImgs: (() => { const r = window.games && games.root; return r ? r.querySelectorAll("img, iframe, script, svg[onload]").length : 0; })() }; })()`);
const step = async (name) => { results.steps.push([name, await pwned()]); };
const baselineScripts = await js(`document.scripts.length`);

// Journal: every entry opened.
await js(`showTab("journal"); for (const h of document.querySelectorAll("#entries .entry .head")) h.click(); true`);
await sleep(500);
results.journal_text = await js(`document.getElementById("entries").textContent.includes("<img src=x onerror")`);
await step("journal");
// Updates: the graph's cards, by clicks on its nodes.
await js(`showTab("updates"); true`);
await sleep(2500);
const spots = await js(`(() => { const r = document.getElementById("ugraph").getBoundingClientRect(); return [...(updates.lastProjection || new Map()).values()].filter((p) => p.x > 5 && p.y > 5 && p.x < r.width - 5 && p.y < r.height - 5).map((p) => [r.left + p.x, r.top + p.y]); })()`);
for (const [x, y] of spots.slice(0, 30)) { await mouse("mousePressed", x, y); await mouse("mouseReleased", x, y); await sleep(120); }
results.updates_cards = spots.length;
// The exported SVG, parsed as the XML it is: no element or handler from the data, one script.
const svgCheck = (expr) => js(`(() => { const s = ${expr}; const d = new DOMParser().parseFromString(s, "image/svg+xml"); const all = [...d.querySelectorAll("*")];
  return { parseError: !!d.querySelector("parsererror"), foreign: all.filter((e) => /^(img|iframe|foreignObject|object|embed|image)$/i.test(e.localName)).length,
    handlers: all.filter((e) => [...e.attributes].some((a) => /^on/i.test(a.name))).length, jsLinks: all.filter((e) => /^\\s*javascript:/i.test(e.getAttribute("href") || e.getAttribute("xlink:href") || "")).length,
    scriptTags: d.querySelectorAll("script").length }; })()`);
results.updates_svg = await svgCheck("updates.svg(projectWeb)");
writeFileSync(join(proofDir, "hostile-updates.svg"), await js(`updates.svg(projectWeb)`));
await step("updates");
// Mind maps: the map opened, every node's sheet.
await js(`showTab("mindmaps"); true`);
await sleep(1500);
await js(`openMap([...store.maps.keys()][0]); true`);
for (let i = 0; i < 80 && (await js(`graph.busy`)); i++) await sleep(150);
await js(`(() => { const m = store.maps.get(graph.focus); for (const n of m.nodes) mapNodeSheet(m, n.id); return true; })()`);
await step("mindmaps");
await js(`closeMap(); true`);
// Flowcharts: the card, hover, every symbol's sheet, the full view.
await js(`showTab("flowcharts"); true`);
await sleep(500);
await js(`(() => { const id = [...store.flows.keys()][0]; for (const n of store.flows.get(id).map.nodes) flowSheet(id, n.id); openFlowView(id); return true; })()`);
results.flow_svg = await svgCheck("[...store.flows.values()][0].svg");
await step("flowcharts");
await js(`closeFlowView(); closeFlowSheet(); true`);
// Games: the table.
await js(`showTab("games"); true`);
await sleep(1500);
results.games_text = await js(`games.root.textContent.includes("<img src=x onerror")`);
await step("games");
// Agents: the conversation.
await js(`showTab("agents"); true`);
await sleep(500);
await js(`(() => { const s = document.querySelector("#sessions .session"); if (s) s.click(); return true; })()`);
await sleep(1500);
results.agents_text = await js(`document.getElementById("conversation").textContent.includes("<img src=x onerror")`);
await step("agents");

await sleep(1000);
results.final = await pwned();
results.dialogs = dialogs;
results.baseline_scripts = baselineScripts;
results.ok = results.steps.every(([, s]) => s.pwned === null && s.iframes === 0 && s.imgs === 0 && s.svgOnload === 0 && s.shadowImgs === 0 && s.scripts === baselineScripts)
  && results.final.pwned === null && dialogs.length === 0 && results.journal_text && results.games_text && results.agents_text
  && results.updates_svg.foreign === 0 && results.updates_svg.handlers === 0 && results.updates_svg.jsLinks === 0 && results.updates_svg.scriptTags === 1 && !results.updates_svg.parseError
  && results.flow_svg.foreign === 0 && results.flow_svg.handlers === 0 && results.flow_svg.jsLinks === 0 && results.flow_svg.scriptTags === 0 && !results.flow_svg.parseError;
writeFileSync(join(proofDir, "xss-results-page.json"), JSON.stringify(results, null, 2));
// The exported SVG opened as the file it is, every node clicked: its card shows the text, nothing runs.
await send("Page.navigate", { url: "file://" + join(proofDir, "hostile-updates.svg") });
await sleep(1500);
results.svg_file = await js(`(() => { let cards = 0; for (const a of document.querySelectorAll("a")) { a.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true })); if (document.getElementById("card").getAttribute("visibility") === "visible") cards++; } return { pwned: window.__pwned ?? null, cards, text: document.getElementById("cardtext").textContent.slice(0, 80) }; })()`);
results.ok = results.ok && results.svg_file.pwned === null && results.svg_file.cards > 0;
await send("Page.navigate", { url: url + "#journal" }); await sleep(3000);
const shot = async (name) => { const r = await send("Page.captureScreenshot", { format: "png" }); writeFileSync(join(proofDir, name), Buffer.from(r.result.data, "base64")); };
await js(`showTab("journal"); true`); await sleep(300); await shot("xss-journal.png");
writeFileSync(join(proofDir, "xss-results.json"), JSON.stringify(results, null, 2));
console.log(JSON.stringify(results, null, 1));
killChrome();
process.exit(results.ok ? 0 : 1);
