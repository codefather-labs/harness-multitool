#!/usr/bin/env node
// CON-219 (journal#2042, journal#2043): branches as soft cells, and a camera that never steps back.
//   node tools/dash_cells.mjs crates/daemon/src/project.html <proof dir>
// The page is fed by a same-origin parent (feed=parent). Maps 1 and 2 are put on top of each other
// and a new map 3 arrives inside them; map 4 stands far off. Frame by frame it records each body's
// centre: the overlap must be gone by 4 s, no centre may jump, map 4 must not move, the camera's
// distance must not change, and drawing must go idle after.
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync, mkdirSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [pagePath, proofDir] = process.argv.slice(2);
mkdirSync(proofDir, { recursive: true });
const page = readFileSync(pagePath, "utf8");
const parent = `<!doctype html><body style="margin:0;background:#000"><iframe id="d" src="/index.html?feed=parent#mindmaps" style="width:1200px;height:800px;border:0"></iframe></body>`;
const server = createServer((req, res) => {
  const path = req.url.split("?")[0];
  const body = path === "/index.html" ? page : path === "/" ? parent : null;
  if (!body) { res.writeHead(404); return res.end(); }
  res.writeHead(200, { "content-type": "text/html" }); res.end(body);
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const base = `http://127.0.0.1:${server.address().port}`;
const port = 9200 + Math.floor(Math.random() * 500);
const profile = mkdtempSync(join(tmpdir(), "mt-cells-chrome"));
const chrome = spawn("google-chrome", ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, "--window-size=1200,800", "--enable-unsafe-swiftshader", "about:blank"], { stdio: "ignore", detached: true });
// Chrome runs in a process group of its own, ended whole however this script ends (journal#2037).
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
await send("Page.navigate", { url: base + "/" });
await sleep(2500);
const map = (mid, n) => ({ t: "map", map: { id: mid, title: `Map ${mid}`, state: "open", direction: "right", edges: [], links: [], node_count: n,
  nodes: Array.from({ length: n }, (_, i) => ({ id: mid * 100 + i, parent: i === 0 ? null : mid * 100 + Math.floor((i - 1) / 3), kind: i === 0 ? "topic" : "task", text: `node ${i}`, state: "open", refs: [] })) } });
const W = `document.getElementById("d").contentWindow`;
await js(`${W}.postMessage({ t: "hello", project: { name: "cells", root: "", web: null } }, location.origin); ${W}.postMessage({ t: "state", items: ${JSON.stringify([map(1, 9), map(2, 9), map(4, 6)])} }, location.origin); true`);
// Let the first layout settle.
await sleep(9000);
const dist0 = await js(`${W}.eval("graph.cam.dist")`);
// Map 2 is put on map 1, and map 4 far off; then map 3 arrives and is put there too.
await js(`${W}.eval(\`(() => {
  const at = (m) => [...graph.nodes.values()].filter((n) => n.map === m);
  const c = (m) => { const l = at(m); return l.reduce((s, n) => [s[0] + n.x / l.length, s[1] + n.y / l.length, s[2] + n.z / l.length], [0, 0, 0]); };
  const [x1, y1, z1] = c(1), [x2, y2, z2] = c(2);
  for (const n of at(2)) { n.x += x1 - x2 + 20; n.y += y1 - y2; n.z += z1 - z2; n.heat = 1; n.bud = true; }
  const [x4, y4, z4] = c(4);
  for (const n of at(4)) { n.x += -x4 + 2500; n.y += -y4; n.z += -z4; }
  graph.wake(); return true; })()\`)`);
await js(`${W}.postMessage({ t: "delta", items: ${JSON.stringify([map(3, 7)])} }, location.origin); true`);
await sleep(50);
await js(`${W}.eval(\`(() => {
  const at = (m) => [...graph.nodes.values()].filter((n) => n.map === m);
  const one = at(1)[0];
  for (const n of at(3)) { n.x = one.x + (Math.random() - .5) * 30; n.y = one.y + (Math.random() - .5) * 30; n.z = one.z + (Math.random() - .5) * 30; n.heat = 1; n.bud = true; }
  window.__track = [];
  const body = (m) => { const l = at(m); const c = l.reduce((s, n) => [s[0] + n.x / l.length, s[1] + n.y / l.length, s[2] + n.z / l.length], [0, 0, 0]);
    let r = 0; for (const n of l) r = Math.max(r, Math.hypot(n.x - c[0], n.y - c[1], n.z - c[2])); return { c, r }; };
  const t0 = performance.now();
  const loop = () => { const now = performance.now() - t0; window.__track.push({ t: now, b: [1, 2, 3, 4].map(body), dist: graph.cam.dist, hot: graph.hotCount });
    if (now < 8000) requestAnimationFrame(loop); };
  requestAnimationFrame(loop); graph.wake(); return true; })()\`)`);
await sleep(1500); await shot("cells-1500ms.png");
await sleep(2500); await shot("cells-4000ms.png");
await sleep(4500);
const track = await js(`${W}.eval("window.__track")`);
const pairs = [[0, 1], [0, 2], [1, 2]];
const overlapAt = (rec) => Math.max(...pairs.map(([i, j]) => { const a = rec.b[i], b = rec.b[j]; return a.r + b.r - Math.hypot(a.c[0] - b.c[0], a.c[1] - b.c[1], a.c[2] - b.c[2]); }));
const at4 = track.find((r) => r.t >= 4000) || track[track.length - 1];
let maxStep = 0, farMove = 0;
for (let i = 1; i < track.length; i++) {
  for (let k = 0; k < 3; k++) { const a = track[i - 1].b[k].c, b = track[i].b[k].c; maxStep = Math.max(maxStep, Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2])); }
  const a = track[0].b[3].c, b = track[i].b[3].c; farMove = Math.max(farMove, Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]));
}
const dists = new Set(track.map((r) => Math.round(r.dist)));
const last = track[track.length - 1];
// A world step of about 9 units is about 6 px on screen at this distance (900 / dist per unit).
const scale = 900 / last.dist;
const res = { frames: track.length, overlap_start: Math.round(overlapAt(track[0])), overlap_at_4s: Math.round(overlapAt(at4)), max_step_world: +maxStep.toFixed(2), max_step_px: +(maxStep * scale).toFixed(2), far_body_moved: +farMove.toFixed(2), camera_dist_before: Math.round(dist0), camera_dists_during: [...dists], hot_at_end: last.hot, errors };
res.ok = res.overlap_start > 0 && res.overlap_at_4s <= 0 && res.max_step_px < 6 && res.far_body_moved < 1 && dists.size === 1 && Math.round(dist0) === [...dists][0] && res.hot_at_end === 0 && errors.length === 0;
writeFileSync(join(proofDir, "cells.json"), JSON.stringify(res, null, 1));
console.log(JSON.stringify(res, null, 1));
server.close();
process.exit(res.ok ? 0 : 1);
