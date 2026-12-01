#!/usr/bin/env node
// CON-217 R2 (journal#1927): the dashboard page off the daemon, in a headless Chrome of its own.
//   multitool dashboard snapshot --public > /tmp/snap.json
//   node tools/dash_modes.mjs crates/daemon/src/project.html /tmp/snap.json <proof dir>
// The page and the snapshot are served as plain files (as the site will), then checked:
//   snapshot=<url>: the snapshot's entries and maps are drawn, and no WebSocket is opened;
//   embed=graph: no header or sidebar, only the graph, and it turns (two frames differ);
//     under prefers-reduced-motion it does not turn;
//   feed=parent: a delta posted by a same-origin parent adds an entry; one posted from another
//     origin is ignored.
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync, mkdirSync, copyFileSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [pagePath, snapPath, proofDir] = process.argv.slice(2);
mkdirSync(proofDir, { recursive: true });
const dir = mkdtempSync(join(tmpdir(), "mt-modes"));
copyFileSync(pagePath, join(dir, "index.html"));
copyFileSync(snapPath, join(dir, "snap.json"));
writeFileSync(join(dir, "parent.html"), `<!doctype html><body style="margin:0"><iframe id="d" src="/index.html?feed=parent" style="width:1200px;height:800px;border:0"></iframe></body>`);
const files = { "/index.html": "text/html", "/snap.json": "application/json", "/parent.html": "text/html" };
const server = createServer((req, res) => {
  const path = req.url.split("?")[0];
  if (!files[path]) { res.writeHead(404); return res.end(); }
  res.writeHead(200, { "content-type": files[path] }); res.end(readFileSync(join(dir, path.slice(1))));
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const http = `http://127.0.0.1:${server.address().port}`;
// Another origin: a second server, on another port, hosting a page that frames the first.
const foreign = createServer((req, res) => { res.writeHead(200, { "content-type": "text/html" }); res.end(`<!doctype html><body><iframe id="d" src="${http}/index.html?feed=parent" style="width:800px;height:600px;border:0"></iframe></body>`); });
await new Promise((r) => foreign.listen(0, "127.0.0.1", r));
const other = `http://127.0.0.1:${foreign.address().port}`;

const port = 9300 + Math.floor(Math.random() * 500);
const profile = mkdtempSync(join(tmpdir(), "mt-modes-chrome"));
const chrome = spawn("google-chrome", ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, "--window-size=1440,900", "--no-first-run", "about:blank"], { stdio: "ignore", detached: true });
// Chrome runs in a process group of its own, ended whole however this script ends: a browser left
// behind keeps its GPU process rendering in software at full CPU (journal#2037).
const killChrome = () => { try { process.kill(-chrome.pid, "SIGKILL"); } catch {} try { rmSync(profile, { recursive: true, force: true }); } catch {} };
process.on("exit", killChrome);
for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(sig, () => process.exit(1));
process.on("uncaughtException", (e) => { console.error(e); process.exit(1); });
process.on("unhandledRejection", (e) => { console.error(e); process.exit(1); });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let target;
for (let i = 0; i < 50 && !target; i++) {
  try { target = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((x) => x.type === "page"); } catch {}
  if (!target) await sleep(200);
}
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let id = 0; const waiting = new Map(); const sockets = []; const errors = [];
ws.onmessage = (e) => {
  const m = JSON.parse(e.data);
  if (m.id) waiting.get(m.id)?.(m);
  if (m.method === "Network.webSocketCreated") sockets.push(m.params.url);
  if (m.method === "Runtime.exceptionThrown") errors.push(m.params.exceptionDetails.text + " " + (m.params.exceptionDetails.exception?.description || ""));
};
const send = (method, params = {}) => new Promise((r) => { const i = ++id; waiting.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
const js = async (expr, context) => {
  const r = await send("Runtime.evaluate", { expression: expr, returnByValue: true, awaitPromise: true, ...(context ? { contextId: context } : {}) });
  if (r.result?.exceptionDetails) throw new Error(JSON.stringify(r.result.exceptionDetails).slice(0, 300));
  return r.result?.result?.value;
};
const shot = async (name) => { const r = await send("Page.captureScreenshot", { format: "png" }); writeFileSync(join(proofDir, name), Buffer.from(r.result.data, "base64")); };
await send("Page.enable"); await send("Runtime.enable"); await send("Network.enable");
const results = {};

// 1. snapshot
console.error('step snapshot');
await send("Page.navigate", { url: `${http}/index.html?snapshot=snap.json#mindmaps` });
for (let i = 0; i < 60 && !(await js(`store.entries.size > 0 && store.maps.size > 0`).catch(() => false)); i++) await sleep(250);
await sleep(2500);
results.snapshot = await js(`({ entries: store.entries.size, maps: store.maps.size, flows: store.flows.size, conn: document.getElementById("conn").textContent, project: document.getElementById("project").textContent })`);
results.snapshot.sockets = sockets.length;
await shot("snapshot-mindmaps.png");
await js(`showTab("updates"); true`); await sleep(2500); await shot("snapshot-updates.png");

// 2. embed=graph
console.error('step embed', JSON.stringify(results.snapshot));
await send("Page.navigate", { url: `${http}/index.html?snapshot=snap.json&embed=graph` });
for (let i = 0; i < 60 && !(await js(`store.maps.size > 0`).catch(() => false)); i++) await sleep(250);
await sleep(3000);
const frame = () => js(`(() => { const d = document.getElementById("graph").toDataURL(); let h = 0; for (let i = 0; i < d.length; i++) h = (h * 31 + d.charCodeAt(i)) | 0; return d.length + ":" + h; })()`);
const a = await frame(); await sleep(1200); const b = await frame();
results.embed = await js(`({ header: getComputedStyle(document.querySelector("header")).display, nav: getComputedStyle(document.querySelector("nav")).display, legend: getComputedStyle(document.querySelector("#mindmaps .legend")).display, tab: location.hash || tab, bg: getComputedStyle(document.body).backgroundColor })`);
results.embed.turns = a !== b;
await shot("embed-graph.png");
// Reduced motion: still.
await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
await send("Page.navigate", { url: `${http}/index.html?snapshot=snap.json&embed=graph` });
for (let i = 0; i < 60 && !(await js(`store.maps.size > 0`).catch(() => false)); i++) await sleep(250);
await sleep(6000);
const c = await frame(); await sleep(1500); const d = await frame();
results.embed.still_when_reduced = c === d;
await send("Emulation.setEmulatedMedia", { features: [] });

console.error('step feed', JSON.stringify(results.embed));
// 3. feed=parent: same origin adds, another origin is ignored.
sockets.length = 0;
const before = sockets.length;
await send("Page.navigate", { url: `${http}/parent.html` });
await sleep(2500);
const entry = (id, body) => ({ t: "entry", entry: { id, body, category: "finding", tags: ["demo"], flags: [], salience: "medium", created: "2026-12-01T00:00:00Z", created_at: 1, links: [], open: false } });
await js(`document.getElementById("d").contentWindow.postMessage(${JSON.stringify({ t: "state", items: [entry(1, "first from the parent")] })}, location.origin); true`);
await js(`document.getElementById("d").contentWindow.postMessage(${JSON.stringify({ t: "delta", items: [entry(2, "second from the parent")] })}, location.origin); true`);
await sleep(800);
results.feed = { same_origin: await js(`document.getElementById("d").contentWindow.document.querySelectorAll("#entries .entry").length`) };
// Another origin hosts the iframe of 127.0.0.1: its messages come from localhost and are ignored.
await send("Page.navigate", { url: `${other}/` });
await sleep(2500);
await js(`document.getElementById("d").contentWindow.postMessage(${JSON.stringify({ t: "state", items: [entry(9, "from another origin")] })}, "*"); true`);
await sleep(800);
// Read the iframe's own count through its execution context.
const frames = (await send("Page.getFrameTree")).result.frameTree.childFrames || [];
const world = await send("Page.createIsolatedWorld", { frameId: frames[0].frame.id });
// An isolated world cannot see the page's variables: count the journal rows in the DOM instead.
results.feed.other_origin_rows = await js(`document.querySelectorAll("#entries .entry").length`, world.result.executionContextId);
results.feed.sockets = sockets.length - before;
results.errors = errors;
results.ok = results.snapshot.entries > 1000 && results.snapshot.maps > 100 && results.snapshot.sockets === 0 && results.snapshot.conn === "snapshot"
  && results.embed.header === "none" && results.embed.nav === "none" && results.embed.turns && results.embed.still_when_reduced
  && results.feed.same_origin === 2 && results.feed.other_origin_rows === 0 && results.feed.sockets === 0 && errors.length === 0;
writeFileSync(join(proofDir, "modes.json"), JSON.stringify(results, null, 1));
console.log(JSON.stringify(results, null, 1));
killChrome(); server.close(); foreign.close();
process.exit(results.ok ? 0 : 1);
