#!/usr/bin/env node
// Records the project dashboard's Updates playback (CON-209) as a video, in a headless Chrome of
// its own: the presentation mode, dark, at a chosen speed, screencast frames joined by ffmpeg.
//   node tools/dash_record.mjs <file with the dashboard's address> <out.mp4> [speed] [9:16]
// The address file is what crates/daemon/tests/project_feed.rs project_dashboard_live_demo writes,
// or any dashboard address. It also prints the frame time the page measured.
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [urlFile, out, speed = "16", aspect = ""] = process.argv.slice(2);
const url = readFileSync(urlFile, "utf8").trim();
const vertical = aspect === "9:16";
const [W, H] = vertical ? [1080, 1920] : [1920, 1080];
const profile = mkdtempSync(join(tmpdir(), "mt-rec-chrome"));
const frames = mkdtempSync(join(tmpdir(), "mt-rec-frames"));
const port = 9800 + Math.floor(Math.random() * 100);
const chrome = spawn("google-chrome", ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, "--no-first-run", "about:blank"], { stdio: "ignore", detached: true });
// Chrome runs in a process group of its own, ended whole however this script ends: a browser left
// behind keeps its GPU process rendering in software at full CPU (journal#2037).
const killChrome = () => { try { process.kill(-chrome.pid, "SIGKILL"); } catch {} };
process.on("exit", killChrome);
for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(sig, () => process.exit(1));
process.on("uncaughtException", (e) => { console.error(e); process.exit(1); });
process.on("unhandledRejection", (e) => { console.error(e); process.exit(1); });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let target;
for (let i = 0; i < 50 && !target; i++) { try { target = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => t.type === "page"); } catch {} await sleep(200); }
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r));
let next = 1; const waiting = new Map(); let n = 0; const stamps = [];
ws.addEventListener("message", (ev) => {
  const m = JSON.parse(ev.data);
  if (m.id && waiting.has(m.id)) { waiting.get(m.id)(m); waiting.delete(m.id); return; }
  if (m.method === "Page.screencastFrame") {
    writeFileSync(join(frames, `f${String(n++).padStart(5, "0")}.jpg`), Buffer.from(m.params.data, "base64"));
    stamps.push(m.params.metadata.timestamp);
    ws.send(JSON.stringify({ id: next++, method: "Page.screencastFrameAck", params: { sessionId: m.params.sessionId } }));
  }
});
const send = (method, params = {}) => new Promise((resolve) => { const id = next++; waiting.set(id, resolve); ws.send(JSON.stringify({ id, method, params })); });
const js = async (expr) => (await send("Runtime.evaluate", { expression: expr, returnByValue: true, awaitPromise: true })).result.result?.value;
await send("Page.enable");
await send("Emulation.setDeviceMetricsOverride", { width: W, height: H, deviceScaleFactor: 1, mobile: false });
await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "dark" }] });
await send("Page.navigate", { url: url + "#updates" });
await sleep(6000);
await js(`document.getElementById("u-present").click(); true`);
await sleep(500);
const commits = await js(`updates.order.length`);
await js(`document.getElementById("u-speed").innerHTML += '<option value="${speed}">${speed}×</option>'; document.getElementById("u-speed").value = "${speed}"; document.getElementById("u-speed").onchange(); true`);
await send("Page.startScreencast", { format: "jpeg", quality: 88, maxWidth: W, maxHeight: H, everyNthFrame: 1 });
await sleep(800);
await js(`document.getElementById("u-play").click(); true`);
const started = Date.now();
while (await js(`updates.play.on`) && Date.now() - started < 180000) await sleep(250);
await sleep(2500);
await send("Page.stopScreencast");
const frameMs = await js(`Math.round(updates.frameMs * 10) / 10`);
ws.close(); killChrome();
const seconds = stamps.length > 1 ? stamps[stamps.length - 1] - stamps[0] : 1;
const fps = Math.max(10, Math.min(60, Math.round(stamps.length / seconds)));
const made = spawnSync("ffmpeg", ["-loglevel", "error", "-y", "-framerate", String(fps), "-i", join(frames, "f%05d.jpg"), "-vf", "scale=trunc(iw/2)*2:trunc(ih/2)*2", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "20", out], { stdio: "inherit" });
console.log(JSON.stringify({ commits, frames: stamps.length, seconds: Math.round(seconds * 10) / 10, fps, video: out, ffmpeg: made.status, frameMs }));
rmSync(profile, { recursive: true, force: true }); rmSync(frames, { recursive: true, force: true });
