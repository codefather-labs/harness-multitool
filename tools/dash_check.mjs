#!/usr/bin/env node
// Checks the project dashboard (CON-206) in a headless Chrome of its own, over the DevTools
// protocol, against the live demo of crates/daemon/tests/project_feed.rs:
//   MT_PROJECT_DASH_LIVE=900 MT_PROJECT_DASH_URL=/tmp/u cargo test -p harness-daemon --test project_feed project_dashboard_live_demo
//   node tools/dash_check.mjs /tmp/u <proof dir>
// It takes screenshots of every tab, counts with a MutationObserver what one change touches,
// clicks into the 3D graph, zooms and pans a flowchart, and counts HTTP requests while idle.
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync, existsSync, mkdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [urlFile, proofDir] = process.argv.slice(2);
mkdirSync(proofDir, { recursive: true });
const url = readFileSync(urlFile, "utf8").trim();
const changes = urlFile.replace(/(\.[^./]*)?$/, ".changes");
const profile = mkdtempSync(join(tmpdir(), "mt-dash-chrome"));
const port = 9300 + Math.floor(Math.random() * 500);
const chrome = spawn("google-chrome", ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, "--window-size=1440,900", "--no-first-run", "--disable-gpu", "about:blank"], { stdio: "ignore", detached: true });
// Chrome runs in a process group of its own, ended whole however this script ends: a browser left
// behind keeps its GPU process rendering in software at full CPU (journal#2037).
const killChrome = () => { try { process.kill(-chrome.pid, "SIGKILL"); } catch {} };
process.on("exit", killChrome);
for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(sig, () => process.exit(1));
process.on("uncaughtException", (e) => { console.error(e); process.exit(1); });
process.on("unhandledRejection", (e) => { console.error(e); process.exit(1); });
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
// A node of a map opens that map in place, with the node's sheet (CON-210 as amended).
results.panel_entries = await js(`document.querySelectorAll("#mv-sheet .entry").length`);
results.panel_charts = await js(`[...document.querySelectorAll("#mv-sheet a.ref[data-map]")].filter((a) => store.flows.has(+a.dataset.map)).length`);
results.panel_title = await js(`document.querySelector("#mv-sheet h3")?.textContent || ""`);
await shot("mindmaps-panel.png");
await js(`closeMap(); true`);
const settle = async () => { for (let i = 0; i < 80 && await js(`graph.busy`); i++) await sleep(150); };
await settle();
// A click on an edge with refs (the arrow 'leads to').
results.maps_debug = await js(`({ maps: store.maps.size, edges: [...store.maps.values()].reduce((a, m) => a + m.edges.length, 0), graphNodes: graph.nodes.size })`);
results.edge_panel = await js(`(() => { for (const m of store.maps.values()) for (const x of m.edges) { const a = graph.nodes.get("m" + m.id + ":" + x.from), b = graph.nodes.get("m" + m.id + ":" + x.to); if (a && b) { showPanel({ edge: { a, b, kind: "edge", label: x.label, refs: x.refs, map: m.id } }); return document.querySelectorAll("#panel .entry").length; } } return -1; })()`);
await shot("mindmaps-edge-panel.png");
await js(`document.getElementById("closepanel")?.click(); true`);
// Mind maps (CON-210 as amended, journal#1825): every root named; a map opened unfolds in place in
// the 3D graph, every node of it named, the rest held still and faded; a node's sheet; Back.
results.mm_root_labels = await js(`[graph.rootLabels, store.maps.size]`);
const camKeys = `JSON.stringify(Object.fromEntries(["px", "py", "dist", "yaw", "pitch", "tx", "ty", "tz"].map((k) => [k, Math.round(graph.cam[k] * 100) / 100])))`;
const camBefore = await js(camKeys);
const firstMap = await js(`Math.min(...store.maps.keys())`);
const othersBefore = await js(`JSON.stringify([...graph.nodes.values()].filter((n) => n.map && n.map !== ${firstMap}).map((n) => [n.key, Math.round(n.x), Math.round(n.y), Math.round(n.z)]))`);
await js(`[...document.querySelectorAll("#maprows .maprow")].find((r) => r.querySelector(".mid").textContent === "#${firstMap}").click(); true`);
await settle();
results.mm_view_open = await js(`!$("mapview").hidden && graph.focus === ${firstMap}`);
results.mm_target_at_root = await js(`(() => { const r = [...graph.nodes.values()].find((n) => n.map === ${firstMap} && n.root); return Math.hypot(graph.cam.tx - r.x, graph.cam.ty - r.y, graph.cam.tz - r.z) < 2; })()`);
results.mm_nodes = await js(`[graph.labelsDrawn, store.maps.get(${firstMap}).nodes.length]`);
results.mm_others_drawn_still = await js(`(() => { let other = 0; for (const n of graph.lastProjection.keys()) if (n.map && n.map !== ${firstMap}) other++; return [other > 0, JSON.stringify([...graph.nodes.values()].filter((n) => n.map && n.map !== ${firstMap}).map((n) => [n.key, Math.round(n.x), Math.round(n.y), Math.round(n.z)])) === ${JSON.stringify(othersBefore)}]; })()`);
// Labels: no two pills cover more than half of the smaller one.
results.mm_label_overlaps = await js(`(() => { const r = graph.labelRects; let bad = 0; for (let i = 0; i < r.length; i++) for (let j = i + 1; j < r.length; j++) { const a = r[i], b = r[j]; const ox = Math.max(0, Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x)), oy = Math.max(0, Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y)); if (ox * oy > 0.5 * Math.min(a.w * a.h, b.w * b.h)) bad++; } return [bad, r.length]; })()`);
results.mm_all_in_view = await js(`(() => { const c = $("graph"); let out = 0; for (const [n, p] of graph.lastProjection) if (n.map === ${firstMap} && (p.x < 0 || p.y < 0 || p.x > c.clientWidth || p.y > c.clientHeight)) out++; return out; })()`);
await shot("mindmap-view.png");
// Drag rotates around the map: the root stays near the middle.
{
  const yaw0 = await js(`graph.cam.yaw`);
  const [gx, gy] = await js(`(() => { const r = $("graph").getBoundingClientRect(); return [r.left + 80, r.top + r.height - 80]; })()`);
  await mouse("mousePressed", gx, gy); for (let i = 1; i <= 5; i++) await mouse("mouseMoved", gx + i * 20, gy); await mouse("mouseReleased", gx + 100, gy);
  await sleep(300);
  results.mm_rotates_around_map = await js(`(() => { const r = [...graph.lastProjection.entries()].find(([n]) => n.map === ${firstMap} && n.root)[1]; const c = $("graph"); return [graph.cam.yaw !== ${yaw0}, Math.round(Math.hypot(r.x - c.clientWidth / 2, r.y - c.clientHeight / 2))]; })()`);
  const d0 = await js(`graph.cam.dist`);
  await js(`document.querySelector("#mapview button[data-z='in']").click(); true`);
  results.mm_zoom_button = await js(`graph.cam.dist < ${d0}`);
  await js(`document.querySelector("#mapview button[data-z='fit']").click(); true`);
  await settle();
}
const withRefs = await js(`store.maps.get(${firstMap}).nodes.find((n) => (n.refs || []).length && n.parent != null)?.id`);
const mmNodeAt = await js(`(() => { const e = [...graph.lastProjection.entries()].find(([n]) => n.map === ${firstMap} && n.id === ${withRefs}); const r = $("graph").getBoundingClientRect(); return [r.left + e[1].x, r.top + e[1].y]; })()`);
await mouse("mousePressed", mmNodeAt[0], mmNodeAt[1]); await mouse("mouseReleased", mmNodeAt[0], mmNodeAt[1]);
await sleep(300);
results.mm_node_sheet = await js(`[document.querySelectorAll("#mv-sheet .entry").length, store.maps.get(${firstMap}).nodes.find((n) => n.id === ${withRefs}).refs.length]`);
await shot("mindmap-node.png");
await js(`$("mv-back").click(); true`);
await settle();
results.mm_back = await js(`$("mapview").hidden && graph.focus === null && ${camKeys} === ${JSON.stringify(camBefore)}`);
// Map 4, which the demo changes at 28 s, is left open to see it change in place.
await js(`openMap(4); true`);
await settle();
results.mm_live_cam_before = await js(camKeys);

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
// CON-211 (a)-(d): hover, the sheet, the full view, the plain wheel.
const flowMap = await js(`[...store.flows.values()].find((f) => f.map.title.startsWith("How a change")).map.id`);
const decision = await js(`store.flows.get(${flowMap}).map.nodes.find((n) => n.kind === "decision").id`);
const card = `cards.get(${flowMap})`;
await js(`${card}.scrollIntoView({ block: "start" }); ${card}.children[1].zoom.reset(); true`);
await sleep(200);
const nodeAt = (scope, id) => js(`(() => { const r = ${scope}.querySelector('svg g[data-id="${id}"]').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
const [hx, hy] = await nodeAt(card, decision);
await mouse("mouseMoved", hx, hy, { button: "none" });
await sleep(250);
results.fc_hover = await js(`(() => { const svg = ${card}.querySelector("svg"), m = store.flows.get(${flowMap}).map, id = ${decision};
  const near = new Set([id]); const arrows = m.edges.filter((e) => e.from === id || e.to === id); for (const e of arrows) { near.add(e.from); near.add(e.to); }
  return { dimmed: svg.classList.contains("dimmed"), litNodes: svg.querySelectorAll("g[data-id].lit").length, expectedNodes: near.size, litArrows: svg.querySelectorAll("path.arrow.lit").length, expectedArrows: arrows.length,
    litRightNodes: [...svg.querySelectorAll("g[data-id].lit")].every((g) => near.has(+g.dataset.id)) }; })()`);
await shot("flowchart-hover.png");
await mouse("mousePressed", hx, hy); await mouse("mouseReleased", hx, hy);
await sleep(250);
results.fc_sheet = await js(`(() => { const m = store.flows.get(${flowMap}).map, id = ${decision}; const s = $("fc-sheet");
  return { open: !s.hidden, arrows: s.querySelectorAll("a.ref[data-node]").length, expectedArrows: m.edges.filter((e) => e.from === id || e.to === id).length,
    entries: s.querySelectorAll(".entry").length, refs: m.nodes.find((n) => n.id === id).refs.length, selected: !!${card}.querySelector('g[data-id="${decision}"].sel') }; })()`);
await shot("flowchart-sheet.png");
const refId = await js(`+$("fc-sheet").querySelector(".entry .id")?.textContent.slice(1) || +store.flows.get(${flowMap}).map.nodes.find((n) => n.id === ${decision}).refs[0]`);
await js(`(() => { const a = $("fc-sheet").querySelector("a.ref[data-ref]"); if (a) a.click(); else openEntry(${refId}); return true; })()`);
await sleep(300);
results.fc_ref_opens_journal = await js(`tab === "journal" && !!document.querySelector('#entries .entry.expanded')`);
await js(`showTab("flowcharts"); closeFlowSheet(); true`);
const listScroll = await js(`$("charts").scrollTop`);
await js(`${card}.querySelector("button[data-a='open']").click(); true`);
await sleep(300);
const fvw0 = await js(`+document.querySelector("#fv-body svg").getAttribute("width")`);
await js(`document.querySelector("#flowview button[data-z='in']").click(); true`);
const fvw1 = await js(`+document.querySelector("#fv-body svg").getAttribute("width")`);
await js(`document.querySelector("#flowview button[data-z='fit']").click(); true`);
results.fc_full = await js(`({ open: !$("flowview").hidden, svgs: document.querySelectorAll("#fv-body svg").length, zoomed: ${fvw1} > ${fvw0},
  fits: +document.querySelector("#fv-body svg").getAttribute("width") <= document.querySelector("#fv-body .viewport").clientWidth && +document.querySelector("#fv-body svg").getAttribute("height") <= document.querySelector("#fv-body .viewport").clientHeight })`);
await shot("flowchart-full.png");
await js(`$("fv-back").click(); true`);
results.fc_back = await js(`$("flowview").hidden && $("charts").scrollTop === ${listScroll}`);
// Zoomed in, so the chart has room to scroll; the plain wheel must scroll it, not zoom it.
await js(`${card}.children[1].zoom.by(2); ${card}.children[1].scrollTop = 0; true`);
results.fc_wheel_room = await js(`[${card}.children[1].scrollHeight, ${card}.children[1].clientHeight, $("charts").scrollHeight, $("charts").clientHeight]`);
const wBefore = await js(`+${card}.querySelector("svg").getAttribute("width")`);
const scrollBefore = await js(`[$("charts").scrollTop, ${card}.children[1].scrollTop]`);
const [wx, wy] = await js(`(() => { const r = ${card}.children[1].getBoundingClientRect(); return [r.left + 40, r.top + 40]; })()`);
await send("Input.dispatchMouseEvent", { type: "mouseWheel", x: wx, y: wy, deltaX: 0, deltaY: 300 });
await sleep(300);
results.fc_plain_wheel_scrolls = await js(`({ scrolled: JSON.stringify([$("charts").scrollTop, ${card}.children[1].scrollTop]) !== ${JSON.stringify(JSON.stringify(scrollBefore))}, sameZoom: +${card}.querySelector("svg").getAttribute("width") === ${wBefore} })`);
await js(`${card}.children[1].zoom.reset(); true`);
// (f) set up: the second flow, which the demo changes at 34 s, open full screen, zoomed, a symbol's sheet open.
const flow2 = await js(`[...store.flows.values()].find((f) => f.map.title === "A second flow").map.id`);
await js(`openFlowView(${flow2}); document.querySelector("#flowview button[data-z='in']").click(); flowSheet(${flow2}, store.flows.get(${flow2}).map.nodes.find((n) => n.text === "Read").id); true`);
results.fc_live_zoom_before = await js(`$("fv-body").querySelector(".viewport").zoom.k()`);

// Games (CON-213): the demo's table of three, watched only.
await js(`showTab("games"); true`);
for (let i = 0; i < 60 && !(await js(`(() => { const m = games.tables.values().next().value; return !!(m && m.table.view); })()`)); i++) await sleep(500);
await sleep(800);
results.g_table = await js(`(() => { const r = games.root, m = [...games.tables.values()][0]; const v = m.table.view;
  return { seats: r.querySelectorAll(".seat").length, players: v.players.length, pot: v.pot, potShown: (r.querySelector(".pot")?.textContent || ""), board: r.querySelectorAll(".board .c").length, boardState: (v.board_cards || []).length }; })()`);
results.g_no_hole_faces = await js(`(() => { const r = games.root; const showdown = !r.querySelector(".banner")?.hidden; const faces = r.querySelectorAll(".seat .hole .c:not(.down)").length; return showdown || faces === 0; })()`);
results.g_watch_only = await js(`!games.root.querySelector("#create, #enabled, #pick, input, button.primary")`);
results.g_state_note = await js(`games.root.getElementById("gstate").textContent`);
// A move made while the tab is open changes the seats in place: the same nodes stay.
{
  const before = await js(`(() => { window.__seat = games.root.querySelector(".seat"); window.__stage = games.root.querySelector(".stage"); const m = [...games.tables.values()][0]; return m.feed.events.length + 1000 * m.table.view.hand; })()`);
  for (let i = 0; i < 40 && (await js(`(() => { const m = [...games.tables.values()][0]; return m.feed.events.length + 1000 * m.table.view.hand; })()`)) === before; i++) await sleep(300);
  await sleep(400);
  results.g_in_place = await js(`(() => { const m = [...games.tables.values()][0]; return [m.feed.events.length + 1000 * m.table.view.hand !== ${before}, window.__seat.isConnected, window.__stage.isConnected]; })()`);
}
await shot("games.png");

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

// Export (CON-210): SVG, then each video preset and a GIF, each 3 s, read back with ffprobe.
const downloads = join(proofDir, "exports");
mkdirSync(downloads, { recursive: true });
await send("Page.setDownloadBehavior", { behavior: "allow", downloadPath: downloads });
const svgText = await js(`updates.svg(projectWeb)`);
writeFileSync(join(downloads, "updates.svg"), svgText);
results.svg_check = await js(`(() => { const d = new DOMParser().parseFromString(${JSON.stringify(svgText)}, "image/svg+xml"); const links = [...d.querySelectorAll("a")]; return { error: !!d.querySelector("parsererror"), circles: d.querySelectorAll("circle").length, visible: [...updates.lastProjection.keys()].length, titled: [...d.querySelectorAll("circle")].every((c) => c.querySelector("title")), commitLinks: links.filter((a) => (a.getAttribute("href") || "").includes("/commit/")).length, githubLinks: links.filter((a) => (a.getAttribute("href") || "").startsWith("https://github.com/demo-owner/demo-project/commit/")).length, web: projectWeb }; })()`);
results.svg_bytes = svgText.length;
await js(`$("u-len").insertAdjacentHTML("afterbegin", '<option value="3">3 s</option>'); $("u-len").value = "3"; true`);
const probe = (file) => {
  const out = spawnSync("ffprobe", ["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=codec_name,width,height,r_frame_rate:format=duration", "-of", "json", file], { encoding: "utf8" });
  try { const j = JSON.parse(out.stdout); const st = j.streams[0]; return { codec: st.codec_name, w: st.width, h: st.height, fps: st.r_frame_rate, duration: Math.round(+j.format.duration * 10) / 10 }; } catch { return { error: out.stderr }; }
};
results.exports = {};
for (const kind of ["1080x1920", "1080x1350", "1080x1080", "1920x1080", "gif"]) {
  await js(`window.lastExport = null; exportAs(${JSON.stringify(kind)}); true`);
  let done = null;
  for (let i = 0; i < 120 && !done; i++) { await sleep(250); done = await js(`window.lastExport`); }
  await sleep(800);
  const file = done && join(downloads, done.name);
  results.exports[kind] = done ? { name: done.name, bytes: done.size, ...(existsSync(file) ? probe(file) : { missing: true }) } : { timeout: true };
}
// CON-211 (e): a chart's ⤓ SVG downloads a file that parses and holds its symbols.
await js(`window.lastExport = null; ${card}.querySelector("button[data-a='svg']").click(); true`);
await sleep(800);
{
  const done = await js(`window.lastExport`);
  const file = done && join(downloads, done.name);
  const text = file && existsSync(file) ? readFileSync(file, "utf8") : "";
  results.fc_svg_download = { name: done?.name, ...(await js(`(() => { const d = new DOMParser().parseFromString(${JSON.stringify(text)}, "image/svg+xml"); const m = store.flows.get(${flowMap}).map;
    return { error: !!d.querySelector("parsererror"), symbols: d.querySelectorAll("g[data-id]").length, expected: m.nodes.filter((n) => n.kind !== "topic").length }; })()`)) };
}

for (let i = 0; i < 120; i++) { if (existsSync(changes) && readFileSync(changes, "utf8").includes("commit live")) break; await sleep(500); }
await sleep(3000);
results.u_commits_after_live = await js(`updates.order.length`);
results.u_live_commit = await js(`updates.order[updates.order.length - 1]?.subject`);
results.fc_live_redrawn = await js(`({ full: !$("flowview").hidden, added: $("fv-body").querySelector("svg").textContent.includes("Added live"), zoom: $("fv-body").querySelector(".viewport").zoom.k(), sheet: !$("fc-sheet").hidden && $("fc-sheet").querySelector("h3").textContent === "Read" })`);
await js(`closeFlowView(); closeFlowSheet(); true`);
await js(`showTab("mindmaps"); graph.wake(); true`); await sleep(500); await settle();
results.mm_live_redrawn = await js(`[!$("mapview").hidden && graph.focus === 4, [...graph.nodes.values()].some((n) => n.map === 4 && n.text === "A node added live"), graph.labelsDrawn === store.maps.get(4).nodes.length, ${camKeys} === ${JSON.stringify(results.mm_live_cam_before)}]`);
await js(`closeMap(); true`);
await js(`closeMap(); true`);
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
for (const t of ["updates", "journal", "mindmaps", "flowcharts", "games", "agents"]) {
  const [x, y] = await center(`nav button[data-tab="${t}"]`);
  await tapAt(x, y);
  await sleep(t === "updates" || t === "mindmaps" ? 1500 : 400);
  results.phone_overflow[t] = { tab: await js(`tab`), scroll: await js(`document.documentElement.scrollWidth`), view: await js(`window.innerWidth`) };
  await shot(`phone-${t}.png`);
}
// CON-211 (g): on the phone a chart opens full screen, two fingers pinch it, a tap opens a symbol's sheet.
{
  const [x, y] = await center(`nav button[data-tab="flowcharts"]`); await tapAt(x, y); await sleep(400);
  await js(`${card}.scrollIntoView({ block: "start" }); true`);
  const [ox, oy] = await js(`(() => { const r = ${card}.querySelector("button[data-a='open']").getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
  await tapAt(ox, oy); await sleep(400);
  const k0 = await js(`$("fv-body").querySelector(".viewport").zoom.k()`);
  const [vx, vy] = await center("#fv-body .viewport");
  await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: vx - 30, y: vy, id: 1 }, { x: vx + 30, y: vy, id: 2 }] });
  for (let i = 1; i <= 6; i++) await send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: vx - 30 - i * 12, y: vy, id: 1 }, { x: vx + 30 + i * 12, y: vy, id: 2 }] });
  await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  const k1 = await js(`$("fv-body").querySelector(".viewport").zoom.k()`);
  await js(`$("fv-body").querySelector(".viewport").zoom.fit(); true`);
  await sleep(200);
  const [nx, ny] = await nodeAt(`$("fv-body")`, decision);
  await tapAt(nx, ny); await sleep(400);
  results.fc_phone = { full: !(await js(`$("flowview").hidden`)), pinch: k1 > k0, tapSheet: await js(`!$("fc-sheet").hidden && $("fc-sheet").querySelector("h3")?.textContent === store.flows.get(${flowMap}).map.nodes.find((n) => n.id === ${decision}).text`), overflow: await js(`document.documentElement.scrollWidth <= window.innerWidth`) };
  await shot("phone-flowchart.png");
  await js(`closeFlowView(); closeFlowSheet(); true`);
  // Back to Agents, where the checks below go on (they found the tab left on Flowcharts).
  { const [x, y] = await center(`nav button[data-tab="agents"]`); await tapAt(x, y); await sleep(400); }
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
results.phone_back_target = await js(`(() => { const e = document.elementFromPoint(${bx}, ${by}); return [${Math.round(bx)}, ${Math.round(by)}, e ? e.outerHTML.slice(0, 120) : null]; })()`);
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

// Mind maps on the phone: the list is a drawer, a map opens full screen, a tap on a node works.
await send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
await send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
await js(`showTab("mindmaps"); true`);
await sleep(800);
{ const [x, y] = await center("#maps-toggle"); await tapAt(x, y); }
await sleep(300);
results.phone_maps_drawer = await js(`getComputedStyle($("maplist")).display !== "none"`);
{ const [x, y] = await center("#maprows .maprow"); await tapAt(x, y); }
await sleep(1100);
results.phone_map_open = await js(`!$("mapview").hidden && $("mapview").getBoundingClientRect().width >= 389`);
await sleep(2500);
const pm = await js(`graph.focus`);
const d0p = await js(`graph.cam.dist`), yaw0p = await js(`graph.cam.yaw`);
{ const [vx, vy] = await center("#graph");
  await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: vx - 20, y: vy + 150, id: 1 }] });
  for (let i = 1; i <= 6; i++) await send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: vx - 20 + i * 12, y: vy + 150, id: 1 }] });
  await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: vx - 30, y: vy + 150, id: 1 }, { x: vx + 30, y: vy + 150, id: 2 }] });
  for (let i = 1; i <= 6; i++) await send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: vx - 30 - i * 10, y: vy + 150, id: 1 }, { x: vx + 30 + i * 10, y: vy + 150, id: 2 }] });
  await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }); }
await sleep(300);
results.phone_map_gestures = await js(`[graph.cam.yaw !== ${yaw0p}, graph.cam.dist < ${d0p}]`);
await js(`graph.fitFocus(); true`); await sleep(1500);
const gnode = await js(`(() => { const e = [...graph.lastProjection.entries()].find(([n]) => n.map === ${pm} && !n.root); const r = $("graph").getBoundingClientRect(); return [r.left + e[1].x, r.top + e[1].y]; })()`);
await tapAt(gnode[0], gnode[1]);
await sleep(300);
results.phone_map_node = await js(`!$("mv-sheet").hidden`);
await shot("phone-mindmap.png");
await js(`closeMap(); true`);
await send("Emulation.setTouchEmulationEnabled", { enabled: false });
await send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
await sleep(300);

// The header's theme switch (CON-214), with the system still dark.
{
  await js(`localStorage.removeItem("mt-theme"); delete document.documentElement.dataset.theme; showThemeSwitch(); showTab("flowcharts"); true`);
  await sleep(400);
  const look = `(() => { const tx = document.querySelector("#charts .viewport.chart svg text.tx"); return { theme: document.documentElement.dataset.theme || null, bg: getComputedStyle(document.documentElement).getPropertyValue("--bg").trim(), chartText: tx ? getComputedStyle(tx).fill : null, gamesCard: getComputedStyle(games.root.querySelector(".card")).backgroundColor, icon: document.getElementById("theme").textContent }; })()`;
  const start = await js(look);
  const [tx, ty] = await center("#theme");
  await mouse("mousePressed", tx, ty); await mouse("mouseReleased", tx, ty);
  await sleep(400);
  const switched = await js(look);
  await shot("theme-switched-light.png");
  await send("Page.reload", {}); await sleep(4000);
  await js(`showTab("flowcharts"); true`); await sleep(400);
  const reloaded = await js(look);
  await js(`document.getElementById("theme").click(); true`); await sleep(400);
  const back = await js(look);
  await shot("theme-switched-dark.png");
  results.theme_switch = { start, switched, reloaded, back };
  results.theme_ok = start.icon === "☀" && switched.theme === "light" && switched.bg === "#FBFAF8" && switched.chartText !== start.chartText && switched.gamesCard !== start.gamesCard
    && reloaded.theme === "light" && back.theme === "dark" && back.bg === "#0B0E14" && back.chartText === start.chartText;
  await js(`localStorage.removeItem("mt-theme"); true`);
  await send("Page.reload", {}); await sleep(3000);
}
// The light theme: every tab once.
await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "light" }] });
await sleep(500);
results.theme_follows_system = await js(`!document.documentElement.dataset.theme && getComputedStyle(document.documentElement).getPropertyValue("--bg").trim() === "#FBFAF8" && document.getElementById("theme").textContent === "☾"`);
for (const t of ["updates", "journal", "mindmaps", "flowcharts", "games", "agents"]) { await js(`showTab("${t}"); true`); await sleep(t === "updates" || t === "mindmaps" ? 1500 : 300); await shot(`light-${t}.png`); }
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
// The exported SVG opened as a file: a click on a node shows its card, by its own script.
// Shown, not downloaded again: the downloads were allowed into the proof folder above.
await send("Browser.setDownloadBehavior", { behavior: "default" }).catch(() => {});
await send("Page.setDownloadBehavior", { behavior: "default" }).catch(() => {});
// From a blank page: Chrome shows an error page for a file opened straight from an http page.
await send("Page.navigate", { url: "about:blank" });
await sleep(300);
await send("Page.navigate", { url: "file://" + join(downloads, "updates.svg") });
// The file, not the dashboard still there: a navigation can take longer than a fixed wait.
for (let i = 0; i < 50 && (await js(`document.contentType`).catch(() => "")) !== "image/svg+xml"; i++) await sleep(200);
await sleep(300);
say("svg file page: " + JSON.stringify(await js(`[document.URL, document.contentType, document.querySelectorAll("a").length]`)));
const svgDot = await js(`(() => { const a = [...document.querySelectorAll("a")].find((x) => !x.getAttribute("target")); const r = a.querySelector("circle").getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
await mouse("mousePressed", svgDot[0], svgDot[1]); await mouse("mouseReleased", svgDot[0], svgDot[1]);
await sleep(300);
results.svg_file_card = await js(`document.getElementById("card").getAttribute("visibility") === "visible" && document.getElementById("cardtext").textContent.length > 0`);
await shot("svg-file-card.png");
results.console_errors = consoleErrors;
writeFileSync(join(proofDir, "results.json"), JSON.stringify(results, null, 2));
say(JSON.stringify({ svg_file_card: results.svg_file_card }));
ws.close(); killChrome(); await sleep(500);
rmSync(profile, { recursive: true, force: true });
