#!/usr/bin/env node
// The site's first screen: every tour step lights a node in the frame (journal#2065).
//   node tools/dash_tour_seen.mjs <site> <proof dir>
import { spawn } from "node:child_process"; import { mkdtempSync, rmSync, writeFileSync } from "node:fs"; import { tmpdir } from "node:os"; import { join } from "node:path";
const [base, out] = process.argv.slice(2);
const port = 9100 + Math.floor(Math.random()*400); const profile = mkdtempSync(join(tmpdir(), "mt-tour"));
const chrome = spawn("google-chrome", ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, "--hide-scrollbars", "--enable-unsafe-swiftshader", "about:blank"], { stdio: "ignore", detached: true });
const killChrome = () => { try { process.kill(-chrome.pid, "SIGKILL"); } catch {} try { rmSync(profile, { recursive: true, force: true }); } catch {} };
process.on("exit", killChrome); for (const s of ["SIGINT","SIGTERM"]) process.on(s, () => process.exit(1));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let t; for (let i=0;i<80&&!t;i++){ try{ t=(await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find(x=>x.type==="page"); }catch{} if(!t) await sleep(200); }
const ws = new WebSocket(t.webSocketDebuggerUrl); await new Promise(r=>ws.onopen=r);
let id=0; const w=new Map(); const ctxs=new Map();
ws.onmessage=(e)=>{const m=JSON.parse(e.data); if(m.id) w.get(m.id)?.(m); if (m.method==="Runtime.executionContextCreated" && m.params.context.auxData?.isDefault) ctxs.set(m.params.context.auxData.frameId, m.params.context.id);};
const send=(method,params={})=>new Promise(r=>{const i=++id;w.set(i,r);ws.send(JSON.stringify({id:i,method,params}));});
const js=async(e,c)=>(await send("Runtime.evaluate",{expression:e,returnByValue:true,...(c?{contextId:c}:{})})).result?.result?.value;
await send("Runtime.enable"); await send("Page.enable");
const res = {};
for (const [wd, h] of [[2160,1350],[1440,900]]) {
  await send("Emulation.setDeviceMetricsOverride",{width:wd,height:h,deviceScaleFactor:1,mobile:false});
  ctxs.clear(); await send("Page.navigate",{url:base+"/"}); await sleep(3000);
  // The live frame comes once the page has looked at its width: wait for it and its context.
  let live, ctx;
  for (let i = 0; i < 60 && !ctx; i++) {
    const tree = (await send("Page.getFrameTree")).result.frameTree;
    live = (tree.childFrames || []).find((f) => f.frame.url.includes("embed=graph"));
    ctx = live && ctxs.get(live.frame.id);
    if (!ctx) await sleep(250);
  }
  for (let i = 0; i < 60 && !(await js(`typeof graph !== "undefined" && graph.nodes.size > 100`, ctx)); i++) await sleep(250);
  await js(`window.__seen = []; addEventListener("tour", () => { const c = graph.caption && graph.caption.node; const p = c && graph.lastProjection.get(c); const cv = document.getElementById("graph"); __seen.push(p ? (p.x > 0 && p.x < cv.clientWidth && p.y > 0 && p.y < cv.clientHeight) : false); }); true`, ctx);
  await sleep(31000);
  const seen = await js(`__seen`, ctx);
  res[wd] = { steps: seen.length, in_view: seen.filter(Boolean).length };
  const r = await send("Page.captureScreenshot",{format:"png"}); writeFileSync(join(out, `tour-${wd}.png`), Buffer.from(r.result.data,"base64"));
}
console.log(JSON.stringify(res)); process.exit(0);
