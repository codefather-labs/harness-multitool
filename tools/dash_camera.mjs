#!/usr/bin/env node
// CON-219 (journal#2043): on the real snapshot, the camera's distance never changes by itself after the
// first frame with data, the graph stays in view, nothing stays warm, and a frame stays cheap.
//   multitool dashboard snapshot --public > /tmp/snap.json
//   node tools/dash_camera.mjs crates/daemon/src/project.html /tmp/snap.json <proof dir>
import { spawn } from "node:child_process"; import { mkdtempSync, readFileSync, writeFileSync, rmSync } from "node:fs"; import { createServer } from "node:http"; import { tmpdir } from "node:os"; import { join } from "node:path";
const [pagePath, snapPath, out] = process.argv.slice(2);
const page = readFileSync(pagePath, "utf8"), snap = readFileSync(snapPath);
const server = createServer((req, res) => { const p = req.url.split("?")[0]; if (p === "/index.html") { res.writeHead(200, {"content-type":"text/html"}); res.end(page); } else if (p === "/snap.json") { res.writeHead(200, {"content-type":"application/json"}); res.end(snap); } else { res.writeHead(404); res.end(); } });
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const base = `http://127.0.0.1:${server.address().port}`;
const port = 9100 + Math.floor(Math.random()*400); const profile = mkdtempSync(join(tmpdir(), "mt-realcam"));
const chrome = spawn("google-chrome", ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, "--enable-unsafe-swiftshader", "about:blank"], { stdio: "ignore", detached: true });
const killChrome = () => { try { process.kill(-chrome.pid, "SIGKILL"); } catch {} try { rmSync(profile, { recursive: true, force: true }); } catch {} };
process.on("exit", killChrome); for (const s of ["SIGINT","SIGTERM"]) process.on(s, () => process.exit(1));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let t; for (let i=0;i<50&&!t;i++){ try{ t=(await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find(x=>x.type==="page"); }catch{} if(!t) await sleep(200); }
const ws = new WebSocket(t.webSocketDebuggerUrl); await new Promise(r=>ws.onopen=r);
let id=0; const w=new Map(); const errs=[]; ws.onmessage=(e)=>{const m=JSON.parse(e.data); if(m.id) w.get(m.id)?.(m); if(m.method==="Runtime.exceptionThrown") errs.push(m.params.exceptionDetails.exception?.description);};
const send=(method,params={})=>new Promise(r=>{const i=++id;w.set(i,r);ws.send(JSON.stringify({id:i,method,params}));});
const js=async(e)=>(await send("Runtime.evaluate",{expression:e,returnByValue:true,awaitPromise:true})).result?.result?.value;
await send("Runtime.enable");
const res = {};
for (const mode of ["", "&embed=graph"]) {
  await send("Emulation.setDeviceMetricsOverride",{width:1440,height:900,deviceScaleFactor:1,mobile:false});
  await send("Page.navigate",{url:`${base}/index.html?snapshot=snap.json${mode}#mindmaps`});
  for (let i=0;i<80 && !(await js(`typeof store!=="undefined" && store.maps.size>100 && !!window.stateAt`).catch(()=>false));i++) await sleep(100);
  await js(`window.__d=[]; window.__fm=[]; const t0=performance.now(); const loop=()=>{ __d.push(Math.round(graph.cam.dist)); __fm.push(graph.frameMs||0); if(performance.now()-t0<12000) requestAnimationFrame(loop); }; requestAnimationFrame(loop); true`);
  const extent = async () => js(`(() => { const r = [...graph.nodes.values()].map((n) => Math.hypot(n.x, n.y, n.z)).sort((a, b) => a - b); const c=document.getElementById("graph"); const side = Math.min(c.clientWidth, c.clientHeight) / 2; const q = r[Math.floor(r.length * 0.95)], m = r[r.length - 1]; return { r95: Math.round(q), rmax: Math.round(m), hot: graph.hotCount, r95_px: Math.round(q * 900 / graph.cam.dist), half_side_px: Math.round(side) }; })()`);
  await sleep(2000); const e2 = await extent();
  await sleep(10300); const e12 = await extent();
  const d = await js(`window.__d`), fm = await js(`window.__fm`);
  const key = mode ? "embed" : "dashboard";
  res[key] = { dists: [...new Set(d)], extent_2s: e2, extent_12s: e12, frame_ms_max: Math.max(...fm.map(Number)).toFixed(1), frame_ms_median: fm.map(Number).sort((a,b)=>a-b)[Math.floor(fm.length/2)].toFixed(1) };
  const r = await send("Page.captureScreenshot",{format:"png"}); writeFileSync(join(out, `real-${key}.png`), Buffer.from(r.result.data,"base64"));
}
res.errors = errs;
console.log(JSON.stringify(res, null, 1)); writeFileSync(join(out, "real-camera.json"), JSON.stringify(res, null, 1));
server.close(); process.exit(0);
