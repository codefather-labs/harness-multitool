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
results.edge_panel = await js(`(() => { const e = [...graph.nodes.values()].length; showPanel({ edge: (function () { for (const m of store.maps.values()) for (const x of m.edges) { const a = graph.nodes.get("m" + m.id + ":" + x.from), b = graph.nodes.get("m" + m.id + ":" + x.to); if (a && b) return { a, b, kind: "edge", label: x.label, refs: x.refs, map: m.id }; } })() }); return document.querySelectorAll("#panel .entry").length; })()`);
await shot("mindmaps-edge-panel.png");
await js(`document.getElementById("closepanel").click(); true`);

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
for (let i = 0; i < 80; i++) { if (existsSync(changes) && readFileSync(changes, "utf8").includes("log")) break; await sleep(500); }
await sleep(2500);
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
