#!/usr/bin/env node
// CON-218 (journal#2050): on a site with the graph, a search lights the edges from its nodes to the
// centre, and its list can be hidden (×) and shown again (☰).
//   node tools/dash_search_edges.mjs http://127.0.0.1:38412 <proof dir>
import { spawn } from "node:child_process"; import { mkdtempSync, writeFileSync, rmSync, mkdirSync } from "node:fs"; import { tmpdir } from "node:os"; import { join } from "node:path";
const [base, out] = process.argv.slice(2); mkdirSync(out, { recursive: true });
const port = 9100 + Math.floor(Math.random()*400); const profile = mkdtempSync(join(tmpdir(), "mt-ss2"));
const chrome = spawn("google-chrome", ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, "--hide-scrollbars", "--enable-unsafe-swiftshader", "about:blank"], { stdio: "ignore", detached: true });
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
for (const [wd,h,mob] of [[1440,900,false],[390,844,true]]) {
  await send("Emulation.setDeviceMetricsOverride",{width:wd,height:h,deviceScaleFactor:1,mobile:mob});
  await send("Page.navigate",{url:base+"/demo/dashboard/?snapshot=/demo/graph.json&search=/demo/search&tab=mindmaps"});
  for (let i=0;i<80 && !(await js(`typeof store!=="undefined" && store.entries.size>1000 && !!window.stateAt`).catch(()=>false));i++) await sleep(250);
  await sleep(1500);
  await js(`(() => { document.getElementById("gq").value = "python"; document.getElementById("gdepth").value = "3"; document.getElementById("gsearch").requestSubmit(); return true; })()`);
  await sleep(3500);
  const info = await js(`({ path: graph.search && graph.search.path ? graph.search.path.size : 0, strong: graph.search ? [...graph.search.path].filter(e=>e.strong).length : 0, toCentre: graph.search ? [...graph.search.path].filter(e=>e.kind==="root").length : 0, lit: [...graph.nodes.values()].filter(n=>graph.searchRank(n)).length })`);
  let r = await send("Page.captureScreenshot",{format:"png"}); writeFileSync(join(out,`search-edges-${wd}.png`), Buffer.from(r.result.data,"base64"));
  // Hide the list, then bring it back.
  await js(`document.querySelector("#gresults .gr-hide").click(); true`); await sleep(400);
  const hidden = await js(`({ list: document.getElementById("gresults").hidden, button: !document.getElementById("glist").hidden, lit: !!graph.search })`);
  r = await send("Page.captureScreenshot",{format:"png"}); writeFileSync(join(out,`search-edges-${wd}-hidden.png`), Buffer.from(r.result.data,"base64"));
  await js(`document.getElementById("glist").click(); true`); await sleep(300);
  const back = await js(`!document.getElementById("gresults").hidden && document.getElementById("glist").hidden`);
  res[wd] = { ...info, hidden, back };
}
res.errors = errs; console.log(JSON.stringify(res,null,1)); process.exit(0);
