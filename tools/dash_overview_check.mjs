#!/usr/bin/env node
// The Mind maps overview opens as wide as the site's first screen and its names do not pile up
// (CON-210 amended, journal#2158; the bug journal#2157), in a headless Chrome of its own:
//   node tools/dash_overview_check.mjs '<dashboard URL without tab>' <proof dir>
// e.g. the site's demo, which draws this project's whole graph:
//   node tools/dash_overview_check.mjs 'http://127.0.0.1:38412/demo/dashboard/?snapshot=/demo/graph.json&search=/demo/search' /tmp/ov
// (a) opened directly and from another tab, the middle 90% of the nodes spans >= 55% of the canvas's
//     width or >= 75% of its height, and the one from another tab is at least 0.85 of the direct one
//     (the bug gave 0.5; the layout's random start alone moves the fit by up to about 0.9);
// (b) no two drawn names overlap, none lies under the map list, and at least a third of the roots are named;
// (c) the pointer on an unnamed root names it;
// (d) after the layout settles, the camera is no farther than at its first fit (CON-219).
// The two openings are compared once each has settled.
// At 1800x1100 and 1440x900, dark and light.
import { spawn } from "node:child_process";
import { mkdtempSync, writeFileSync, mkdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [base, out] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const port = 9300 + Math.floor(Math.random() * 500);
const profile = mkdtempSync(join(tmpdir(), "mt-ov-chrome"));
const chrome = spawn("google-chrome", ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, "--hide-scrollbars", "--enable-unsafe-swiftshader", "about:blank"], { stdio: "ignore", detached: true });
// Chrome in a process group of its own, ended whole however this script ends (journal#2037).
const killChrome = () => { try { process.kill(-chrome.pid, "SIGKILL"); } catch {} try { rmSync(profile, { recursive: true, force: true }); } catch {} };
process.on("exit", killChrome);
for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(sig, () => process.exit(1));
process.on("uncaughtException", (e) => { console.error(e); process.exit(1); });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let t;
for (let i = 0; i < 50 && !t; i++) { try { t = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((x) => x.type === "page"); } catch {} if (!t) await sleep(200); }
const ws = new WebSocket(t.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let id = 0; const waiting = new Map(); const errors = [];
const send = (method, params = {}) => new Promise((r) => { const i = ++id; waiting.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
ws.onmessage = (e) => { const m = JSON.parse(e.data); if (m.id) waiting.get(m.id)?.(m); if (m.method === "Runtime.exceptionThrown") errors.push(m.params.exceptionDetails.exception?.description || m.params.exceptionDetails.text); };
const js = async (e) => (await send("Runtime.evaluate", { expression: e, returnByValue: true, awaitPromise: true })).result?.result?.value;
const shot = async (name) => { const r = await send("Page.captureScreenshot", { format: "png" }); writeFileSync(join(out, name), Buffer.from(r.result.data, "base64")); };
await send("Runtime.enable");
await send("Network.enable");
await send("Network.setCacheDisabled", { cacheDisabled: true });
const go = async (url) => { await send("Page.navigate", { url: "about:blank" }); await sleep(200); await send("Page.navigate", { url }); await sleep(2500); };
// How much of the canvas the middle 90% of the projected nodes takes.
const spread = `(() => { const c = document.getElementById("graph"); const xs = [], ys = []; for (const [, p] of graph.lastProjection || []) { xs.push(p.x); ys.push(p.y); } xs.sort((a, b) => a - b); ys.sort((a, b) => a - b); const q = (a, f) => a[Math.floor(a.length * f)]; return { w: (q(xs, 0.95) - q(xs, 0.05)) / c.clientWidth, h: (q(ys, 0.95) - q(ys, 0.05)) / c.clientHeight, dist: graph.cam.dist, roots: graph.rootLabels, maps: store.maps.size, canvas: [c.clientWidth, c.clientHeight] }; })()`;
const overlaps = `(() => { const r = graph.rootRects || []; let n = 0; for (let i = 0; i < r.length; i++) for (let j = i + 1; j < r.length; j++) { const a = r[i], b = r[j]; if (a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h) n++; } const l = document.getElementById("maplist"), c = document.getElementById("graph").getBoundingClientRect(); if (l && l.offsetParent) { const b = l.getBoundingClientRect(); for (const q of r) if (q.x < b.right - c.left && b.left - c.left < q.x + q.w && q.y < b.bottom - c.top && b.top - c.top < q.y + q.h) n++; } return n; })()`;
const settle = async () => { for (let i = 0; i < 60 && (await js(`graph.busy`)); i++) await sleep(250); await sleep(500); };
const res = { errors };
const sep = base.includes("?") ? "&" : "?";
for (const [w, h] of [[1800, 1100], [1440, 900]]) {
  await send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 1, mobile: false });
  for (const theme of ["dark", "light"]) {
    const r = {};
    // Opened directly.
    await go(`${base}${sep}tab=mindmaps#mindmaps`);
    await js(`document.documentElement.dataset.theme = ${JSON.stringify(theme)}; true`);
    await sleep(1500);
    r.directFirst = await js(spread);
    await settle();
    r.direct = await js(spread);
    // From another tab, as the owner did.
    await go(`${base}${sep}tab=protocols#protocols`);
    await sleep(1500);
    await js(`document.documentElement.dataset.theme = ${JSON.stringify(theme)}; document.querySelector('[data-tab="mindmaps"]').click(); true`);
    await sleep(1500);
    r.fromTabFirst = await js(spread);
    await settle();
    r.fromTab = await js(spread);
    r.overlaps = await js(overlaps);
    await shot(`overview-${w}-${theme}.png`);
    // The pointer on a root with no name names it.
    const target = await js(`(() => { const named = new Set((graph.rootRects || []).map((q) => q.key)); const c0 = document.getElementById("graph"), cb = c0.getBoundingClientRect(), list = document.getElementById("maplist").getBoundingClientRect(); for (const [n, p] of graph.lastProjection) { if (!n.root || p.x < 40 || p.y < 80 || p.x > Math.min(c0.clientWidth, list.left - cb.left) - 40 || p.y > c0.clientHeight - 60) continue; if (document.elementFromPoint(cb.left + p.x, cb.top + p.y) !== c0) continue; const alone = [...graph.lastProjection].every(([m, q]) => m === n || Math.hypot(q.x - p.x, q.y - p.y) > 14); if (!named.has(n.key) && alone) { const c = document.getElementById("graph").getBoundingClientRect(); return { x: c.left + p.x, y: c.top + p.y, key: n.key }; } } return null; })()`);
    if (target) {
      await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: target.x, y: target.y });
      await sleep(400);
      r.hover = { key: target.key, named: await js(`(graph.rootRects || []).some((q) => q.key === ${JSON.stringify(target.key)})`) };
    }
    const d = r.direct, f = r.fromTab;
    r.ok = (f.w >= 0.55 || f.h >= 0.75) && f.w / d.w >= 0.85 && f.h / d.h >= 0.85 && r.overlaps === 0 && f.roots >= f.maps / 3
      && (!r.hover || r.hover.named) && f.dist <= r.fromTabFirst.dist + 0.5 && d.dist <= r.directFirst.dist + 0.5;
    res[`${w}x${h}-${theme}`] = r;
  }
}
res.ok = Object.values(res).filter((v) => v && typeof v === "object" && "ok" in v).every((v) => v.ok) && errors.length === 0;
writeFileSync(join(out, "overview.json"), JSON.stringify(res, null, 1));
console.log(JSON.stringify(res, null, 1));
process.exit(res.ok ? 0 : 1);
