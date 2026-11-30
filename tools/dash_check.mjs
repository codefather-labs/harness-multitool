#!/usr/bin/env node
// Checks the project dashboard (CON-206) in a headless Chrome of its own, over the DevTools
// protocol, against the live demo of crates/daemon/tests/project_feed.rs:
//   MT_PROJECT_DASH_LIVE=900 MT_PROJECT_DASH_URL=/tmp/u cargo test -p harness-daemon --test project_feed project_dashboard_live_demo
//   node tools/dash_check.mjs /tmp/u <proof dir>
// It takes screenshots of every tab, counts with a MutationObserver what one change touches,
// clicks into the 3D graph, zooms and pans a flowchart, and counts HTTP requests while idle.
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync, existsSync, mkdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [urlFile, proofDir] = process.argv.slice(2);
mkdirSync(proofDir, { recursive: true });
const url = readFileSync(urlFile, "utf8").trim();
const changes = urlFile.replace(/(\.[^./]*)?$/, ".changes");
const profile = mkdtempSync(join(tmpdir(), "mt-dash-chrome"));
const port = 9300 + Math.floor(Math.random() * 500);
const chrome = spawn("google-chrome", ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, "--window-size=1440,900", "--no-first-run", "--disable-gpu", "about:blank"], { stdio: "ignore" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = [];
const say = (s) => { console.log(s); log.push(s); };
let results = {};

async function target() {
  for (let i = 0; i < 50; i++) {
    try { const list = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json(); const page = list.find((t) => t.type === "page"); if (page) return page.webSocketDebuggerUrl; } catch {}
    await sleep(200);
  }
  throw new Error("no Chrome");
}
const ws = new WebSocket(await target());
await new Promise((r) => ws.addEventListener("open", r));
let next = 1; const waiting = new Map(); const consoleErrors = []; const requests = [];
ws.addEventListener("message", (ev) => {
  const m = JSON.parse(ev.data);
  if (m.id && waiting.has(m.id)) { waiting.get(m.id)(m); waiting.delete(m.id); return; }
  if (m.method === "Runtime.exceptionThrown") consoleErrors.push(m.params.exceptionDetails.exception?.description || m.params.exceptionDetails.text);
  if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") consoleErrors.push(m.params.args.map((a) => a.value ?? a.description).join(" "));
  if (m.method === "Network.requestWillBeSent") requests.push({ at: Date.now(), url: m.params.request.url, type: m.params.type });
  if (m.method === "Network.webSocketCreated") requests.push({ at: Date.now(), url: m.params.url, type: "WebSocket" });
});
const send = (method, params = {}) => new Promise((resolve) => { const id = next++; waiting.set(id, resolve); ws.send(JSON.stringify({ id, method, params })); });
const js = async (expr) => { const r = await send("Runtime.evaluate", { expression: expr, returnByValue: true, awaitPromise: true }); if (r.result.exceptionDetails) throw new Error(JSON.stringify(r.result.exceptionDetails)); return r.result.result.value; };
const shot = async (name) => { const r = await send("Page.captureScreenshot", { format: "png" }); writeFileSync(join(proofDir, name), Buffer.from(r.result.data, "base64")); say(`screenshot ${name}`); };
const mouse = (type, x, y, extra = {}) => send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1, ...extra });

await send("Runtime.enable"); await send("Network.enable"); await send("Page.enable");
// Dark first, as the site and the window are; the light theme is shot at the end.
await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "dark" }] });
await send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
await send("Page.navigate", { url: url + "#journal" });
await sleep(2500);

// Journal.
results.journal_rows = await js(`document.querySelectorAll("#entries .entry").length`);
results.state_applied_ms = await js(`Math.round(window.stateAt || -1)`);
results.project_name = await js(`document.getElementById("project").textContent`);
results.live = await js(`document.getElementById("conn").textContent`);
await js(`document.querySelector("#entries .entry .head").click()`);
await sleep(200);
await shot("journal.png");
// Count what the coming changes touch.
await js(`window.touched = { added: 0, removed: 0, entryRows: 0, charts: 0, chartSvgs: 0 };
  new MutationObserver((list) => { for (const m of list) { touched.added += m.addedNodes.length; touched.removed += m.removedNodes.length;
    for (const n of m.addedNodes) if (n.classList && n.classList.contains("entry")) { touched.entryRows++; touched.entryAt = Date.now(); } } }).observe(document.getElementById("entries"), { childList: true });
  new MutationObserver((list) => { for (const m of list) for (const n of m.addedNodes) { if (n.classList?.contains("viewport")) touched.chartSvgs++; if (n.classList?.contains("card")) touched.charts++; } }).observe(document.getElementById("charts"), { childList: true, subtree: true });
  window.rowsBefore = [...document.querySelectorAll("#entries .entry")]; true`);

// Mind maps.
await js(`showTab("mindmaps"); true`);
await sleep(4000);
await shot("mindmaps.png");
results.graph_nodes = await js(`graph.nodes.size`);
results.graph_frame_ms = await js(`Math.round(graph.frameMs * 10) / 10`);
// Rotate and zoom.
const before = await js(`JSON.stringify([...graph.lastProjection.values()].slice(0, 5).map((p) => [Math.round(p.x), Math.round(p.y)]))`);
await mouse("mousePressed", 700, 450); await mouse("mouseMoved", 820, 500); await mouse("mouseReleased", 820, 500);
await send("Input.dispatchMouseEvent", { type: "mouseWheel", x: 700, y: 450, deltaX: 0, deltaY: -400 });
await sleep(600);
const after = await js(`JSON.stringify([...graph.lastProjection.values()].slice(0, 5).map((p) => [Math.round(p.x), Math.round(p.y)]))`);
results.rotated = before !== after;
await shot("mindmaps-rotated.png");
// A click on the decision node that links to a flowchart.
// The decision that links to a flowchart, brought to the middle of the canvas first.
await js(`(() => { for (const [n, p] of graph.lastProjection) if (n.text === "A decision" && n.map === Math.min(...store.maps.keys())) { const r = document.getElementById("graph").getBoundingClientRect(); graph.cam.px += r.width / 2 - p.x; graph.cam.py += r.height / 2 - p.y; graph.wake(); } return true; })()`);
await sleep(400);
const target_ = await js(`(() => { const r = document.getElementById("graph").getBoundingClientRect(); for (const [n, p] of graph.lastProjection) if (n.text === "A decision" && n.map === Math.min(...store.maps.keys())) return [r.left + p.x, r.top + p.y]; return null; })()`);
results.click_at = target_;
if (target_) { await mouse("mousePressed", target_[0], target_[1]); await mouse("mouseReleased", target_[0], target_[1]); }
await sleep(500);
results.panel_entries = await js(`document.querySelectorAll("#panel .entry").length`);
results.panel_charts = await js(`document.querySelectorAll("#panel .charts svg").length`);
results.panel_title = await js(`document.querySelector("#panel h3")?.textContent || ""`);
await shot("mindmaps-panel.png");
// A click on an edge with refs (the arrow 'leads to').
results.maps_debug = await js(`({ maps: store.maps.size, edges: [...store.maps.values()].reduce((a, m) => a + m.edges.length, 0), graphNodes: graph.nodes.size })`);
results.edge_panel = await js(`(() => { for (const m of store.maps.values()) for (const x of m.edges) { const a = graph.nodes.get("m" + m.id + ":" + x.from), b = graph.nodes.get("m" + m.id + ":" + x.to); if (a && b) { showPanel({ edge: { a, b, kind: "edge", label: x.label, refs: x.refs, map: m.id } }); return document.querySelectorAll("#panel .entry").length; } } return -1; })()`);
await shot("mindmaps-edge-panel.png");
await js(`document.getElementById("closepanel")?.click(); true`);

// Flowcharts.
await js(`showTab("flowcharts"); true`);
await sleep(300);
results.charts = await js(`document.querySelectorAll("#charts .card").length`);
const w0 = await js(`+document.querySelector("#charts .card svg").getAttribute("width")`);
const box = await js(`(() => { const r = document.querySelector("#charts .card .viewport").getBoundingClientRect(); return [r.left + 60, r.top + 60]; })()`);
await send("Input.dispatchMouseEvent", { type: "mouseWheel", x: box[0], y: box[1], deltaX: 0, deltaY: -300, modifiers: 2 });
await sleep(200);
const w1 = await js(`+document.querySelector("#charts .card svg").getAttribute("width")`);
results.chart_zoomed = w1 > w0;
await js(`document.querySelector("#charts .card button[data-z='in']").click(); document.querySelector("#charts .card button[data-z='in']").click(); true`);
const tall = `[...document.querySelectorAll("#charts .card")].find((c) => c.textContent.includes("How a change")).children[1]`;
const box2 = await js(`(() => { const r = ${tall}.getBoundingClientRect(); return [r.left + 100, r.top + 100]; })()`);
await js(`(() => { const z = ${tall}.zoom; z.by(1.6); return true; })()`);
const s0 = await js(`${tall}.scrollTop`);
await mouse("mousePressed", box2[0], box2[1] + 200); await mouse("mouseMoved", box2[0], box2[1] + 40); await mouse("mouseReleased", box2[0], box2[1] + 40);
const s1 = await js(`${tall}.scrollTop`);
results.chart_panned = s1 !== s0;
await shot("flowcharts.png");
await js(`document.querySelector("#charts .card button[data-z='1']").click(); true`);

// Agents.
await js(`showTab("agents"); true`);
await sleep(200);
results.sessions = await js(`document.querySelectorAll("#sessions .session").length`);
await js(`[...document.querySelectorAll("#sessions .session")].find((s) => s.textContent.includes("Build the project"))?.click(); true`);
await sleep(1200);
results.conversation_items = await js(`document.querySelectorAll("#conversation > *").length`);
await shot("agents.png");

// Wait for the demo's four changes.
// Updates (CON-209), before the live changes.
await js(`showTab("updates"); true`);
await sleep(5000);
results.u_commits = await js(`updates.order.length`);
results.u_nodes = await js(`updates.nodes.size`);
results.u_updates_named = await js(`[...updates.nodes.values()].filter((n) => n.kind === "update" && (n.ref.commits || []).length).length`);
await shot("updates.png");
// A click on the newest commit: its card with its update.
await js(`(() => { const n = updates.nodes.get("c:" + updates.order[updates.order.length - 1].hash); const p = updates.lastProjection.get(n); const r = document.getElementById("ugraph").getBoundingClientRect(); updates.cam.px += r.width / 2 - p.x; updates.cam.py += r.height / 2 - p.y; updates.wake(); return true; })()`);
await sleep(400);
const ctarget = await js(`(() => { const n = updates.nodes.get("c:" + updates.order[updates.order.length - 1].hash); const p = updates.lastProjection.get(n); const r = document.getElementById("ugraph").getBoundingClientRect(); return [r.left + p.x, r.top + p.y]; })()`);
await mouse("mousePressed", ctarget[0], ctarget[1]); await mouse("mouseReleased", ctarget[0], ctarget[1]);
await sleep(400);
results.u_card_title = await js(`document.querySelector("#upanel h3")?.textContent || ""`);
results.u_card_updates = await js(`document.querySelectorAll("#upanel .entry").length`);
await shot("updates-commit-card.png");
await js(`document.getElementById("uclose")?.click(); true`);
// Play: the visible count rises to the whole; frames kept for a video.
await js(`document.getElementById("u-speed").value = "8"; document.getElementById("u-speed").onchange(); document.getElementById("u-play").click(); true`);
const counts = [];
mkdirSync(join(proofDir, "play"), { recursive: true });
for (let i = 0; i < 24; i++) {
  await sleep(120);
  counts.push(await js(`updates.visible()`));
  const r = await send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(proofDir, "play", `frame-${String(i).padStart(3, "0")}.png`), Buffer.from(r.result.data, "base64"));
}
for (let i = 0; i < 60 && await js(`updates.play.on`); i++) await sleep(100);
counts.push(await js(`updates.visible()`));
results.u_play_counts = counts;
results.u_play_monotonic = counts.every((c, i) => i === 0 || c >= counts[i - 1]);
results.u_play_reached_all = counts[counts.length - 1] === await js(`updates.nodes.size`);
results.u_play_first_date = await js(`document.getElementById("u-date").textContent`);
// Scrub to the middle: about half.
results.u_scrub_half = await js(`(() => { const s = document.getElementById("u-scrub"); s.value = String(Math.floor(updates.order.length / 2)); s.oninput(); return [updates.visible(), updates.nodes.size]; })()`);
await shot("updates-scrubbed.png");
await js(`(() => { const s = document.getElementById("u-scrub"); s.value = s.max; s.oninput(); return true; })()`);
// Presentation and the 9:16 frame.
await js(`document.getElementById("u-present").click(); document.getElementById("u-916").click(); true`);
await sleep(300);
results.u_present_hides = await js(`getComputedStyle(document.querySelector("nav")).visibility === "hidden" && getComputedStyle(document.querySelector("header")).visibility === "hidden"`);
results.u_frame_aspect = await js(`(() => { const r = document.getElementById("u-frame").getBoundingClientRect(); return Math.round(r.width / r.height * 1000) / 1000; })()`);
await shot("updates-present-916.png");
await js(`document.getElementById("u-916").click(); document.getElementById("u-present").click(); true`);
await sleep(300);
results.u_commits_before_live = await js(`updates.order.length`);

for (let i = 0; i < 120; i++) { if (existsSync(changes) && readFileSync(changes, "utf8").includes("commit live")) break; await sleep(500); }
await sleep(3000);
results.u_commits_after_live = await js(`updates.order.length`);
results.u_live_commit = await js(`updates.order[updates.order.length - 1]?.subject`);
say("changes made: " + readFileSync(changes, "utf8").trim().replace(/\n/g, "; "));
results.touched = await js(`touched`);
const madeAt = +(/entry \d+ at (\d+)/.exec(readFileSync(changes, "utf8")) || [])[1];
results.entry_to_row_ms = results.touched.entryAt && madeAt ? results.touched.entryAt - madeAt : null;
results.old_rows_kept = await js(`rowsBefore.every((r) => r.isConnected)`);
results.journal_rows_after = await js(`document.querySelectorAll("#entries .entry").length`);
results.conversation_last = await js(`[...document.querySelectorAll("#conversation .msg.text .text")].pop()?.textContent || ""`);
results.graph_nodes_after = await js(`graph.nodes.size`);
await shot("agents-after-live-line.png");
await js(`showTab("journal"); true`);
await sleep(300);
await shot("journal-after-live-entry.png");
await js(`showTab("mindmaps"); true`);
await sleep(2500);
await shot("mindmaps-after-live-node.png");

// Responsive (CON-209 point 6): a medium width, then a phone with touch.
const tapAt = async (x, y) => {
  await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }] });
  await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
};
const center = async (sel) => js(`(() => { const r = document.querySelector(${JSON.stringify(sel)}).getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
await send("Emulation.setDeviceMetricsOverride", { width: 900, height: 1000, deviceScaleFactor: 1, mobile: false });
for (const t of ["updates", "journal", "agents"]) { await js(`showTab("${t}"); true`); await sleep(t === "updates" ? 1500 : 300); await shot(`w900-${t}.png`); }
results.w900_rail = await js(`document.querySelector("nav").getBoundingClientRect().width < 100 && getComputedStyle(document.querySelector("nav .label")).display === "none"`);
await send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
await send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
await sleep(500);
results.phone_overflow = {};
for (const t of ["updates", "journal", "mindmaps", "flowcharts", "agents"]) {
  const [x, y] = await center(`nav button[data-tab="${t}"]`);
  await tapAt(x, y);
  await sleep(t === "updates" || t === "mindmaps" ? 1500 : 400);
  results.phone_overflow[t] = { tab: await js(`tab`), scroll: await js(`document.documentElement.scrollWidth`), view: await js(`window.innerWidth`) };
  await shot(`phone-${t}.png`);
}
results.phone_tabbar = await js(`(() => { const r = document.querySelector("nav").getBoundingClientRect(); return r.top > 700 && r.height < 90; })()`);
results.phone_tabs_reached = Object.entries(results.phone_overflow).every(([t, v]) => v.tab === t && v.scroll <= v.view);
// Agents: a tap opens the conversation full screen; Back returns.
const [sx, sy] = await center("#sessions .session");
await tapAt(sx, sy);
await sleep(900);
results.phone_chat_open = await js(`$("agents").classList.contains("chat-open") && getComputedStyle($("sessions")).display === "none" && document.querySelectorAll("#conversation > *").length > 1`);
await shot("phone-agents-chat.png");
const [bx, by] = await center("#back");
await tapAt(bx, by);
await sleep(300);
results.phone_back = await js(`!$("agents").classList.contains("chat-open") && getComputedStyle($("sessions")).display !== "none"`);
// Touch on the Updates graph.
{ const [x, y] = await center(`nav button[data-tab="updates"]`); await tapAt(x, y); }
await sleep(1500);
const cam0 = await js(`JSON.stringify({ yaw: updates.cam.yaw, dist: updates.cam.dist, px: updates.cam.px })`);
await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: 150, y: 400, id: 1 }] });
for (let i = 1; i <= 6; i++) await send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: 150 + i * 15, y: 400, id: 1 }] });
await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
const cam1 = await js(`JSON.stringify({ yaw: updates.cam.yaw, dist: updates.cam.dist, px: updates.cam.px })`);
await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: 160, y: 400, id: 1 }, { x: 230, y: 400, id: 2 }] });
for (let i = 1; i <= 6; i++) await send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: 160 - i * 10 + i * 4, y: 400, id: 1 }, { x: 230 + i * 10 + i * 4, y: 400, id: 2 }] });
await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
const cam2 = await js(`JSON.stringify({ yaw: updates.cam.yaw, dist: updates.cam.dist, px: updates.cam.px })`);
const [c0, c1, c2] = [cam0, cam1, cam2].map((t) => JSON.parse(t));
results.touch_rotate = c1.yaw !== c0.yaw;
results.touch_pinch_zoom = c2.dist < c1.dist;
results.touch_two_finger_pan = c2.px !== c1.px;
// The newest commit brought to the middle of the phone's canvas, then tapped.
await js(`(() => { const n = updates.nodes.get("c:" + updates.order[updates.order.length - 1].hash); const p = updates.lastProjection.get(n); const r = document.getElementById("ugraph").getBoundingClientRect(); if (p) { updates.cam.px += r.width / 2 - p.x; updates.cam.py += r.height / 3 - p.y; updates.wake(); } return true; })()`);
await sleep(400);
const ctap = await js(`(() => { const n = updates.nodes.get("c:" + updates.order[updates.order.length - 1].hash); const p = updates.lastProjection.get(n); const r = document.getElementById("ugraph").getBoundingClientRect(); return p ? [r.left + p.x, r.top + p.y] : null; })()`);
results.touch_tap_at = ctap;
if (ctap) { await tapAt(ctap[0], ctap[1]); await sleep(400); }
results.touch_tap_card = await js(`!document.getElementById("upanel").hidden && !!document.querySelector("#upanel h3")`);
await shot("phone-updates-card.png");
await send("Emulation.setTouchEmulationEnabled", { enabled: false });
await send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
await sleep(300);

// The light theme: every tab once.
await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "light" }] });
for (const t of ["updates", "journal", "mindmaps", "flowcharts", "agents"]) { await js(`showTab("${t}"); true`); await sleep(t === "updates" || t === "mindmaps" ? 1500 : 300); await shot(`light-${t}.png`); }
await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "dark" }] });
await js(`showTab("journal"); true`);

// Idle: no request but the sockets.
const idleFrom = Date.now();
await sleep(15000);
results.requests_while_idle = requests.filter((r) => r.at >= idleFrom).map((r) => r.url);
results.sockets = requests.filter((r) => r.type === "WebSocket").map((r) => r.url.replace(/token=[^&]+/, "token=…"));
results.console_errors = consoleErrors;
say(JSON.stringify(results, null, 2));
writeFileSync(join(proofDir, "results.json"), JSON.stringify(results, null, 2));
writeFileSync(join(proofDir, "steps.txt"), log.join("\n") + "\n");
ws.close(); chrome.kill(); await sleep(500);
rmSync(profile, { recursive: true, force: true });
