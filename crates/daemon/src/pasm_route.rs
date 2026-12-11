//! The daemon's side of PASM (CON-216): the client's callback endpoint (IF-26), delivery to the
//! pool's agents through their session queues (CON-164), and the agents' tools (IF-27).

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::pasm::{self, Outcome, Template};
use crate::{Daemon, now_ms, session_callbacks};

/// A run's node to light in its agent's tabs.
pub(crate) struct Lit {
    pub map: u64,
    pub instance: String,
    pub node: u64,
    pub state: String,
    pub path: Vec<u64>,
}

/// Comparison in time that does not depend on where two strings first differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The signature of a reply body: `sha256=<hex HMAC-SHA256 with the pipeline's token>`.
pub fn signature(token: &str, body: &str) -> String {
    format!("sha256={}", hex(&crate::webapp::hmac_sha256(token.as_bytes(), body.as_bytes())))
}

impl Daemon {
    /// A pipeline's template, read from its project's journal now, with any attached protocols checked.
    fn pasm_template(&self, root: &str, pipeline: &str) -> Result<(pasm::Definition, Template), String> {
        let def = pasm::definition(root, pipeline)?;
        let place = harness_memory_journal::project::place(&self.data_dir, Path::new(root), crate::git_origin(root).as_deref());
        let conn = harness_memory_journal::journal::open_at(&place.file, &place.key, false).map_err(|e| e.to_string())?.ok_or("this project has no journal yet")?;
        let map = harness_memory_journal::mindmap::load(&conn, def.flowchart).map_err(|e| e.to_string())?.ok_or(format!("flowchart #{} is not in this project's journal", def.flowchart))?;
        let template = Template::of(&map)?;
        pasm::check_protocols(root, &def, &template)?;
        Ok((def, template))
    }

    fn with_pasm<T>(&self, f: impl FnOnce(&mut pasm::Store) -> rusqlite::Result<T>) -> Result<T, String> {
        let mut guard = self.pasm.lock().expect("pasm");
        if guard.is_none() {
            *guard = Some(pasm::Store::open(&self.data_dir).map_err(|e| format!("opening the PASM store: {e}"))?);
        }
        f(guard.as_mut().expect("opened above")).map_err(|e| format!("the PASM store: {e}"))
    }

    /// Whether PASM was ever used here: until then nothing outside opens its store.
    fn pasm_used(&self) -> bool {
        self.pasm.lock().expect("pasm").is_some() || pasm::history_path(&self.data_dir).exists()
    }

    /// `POST /pasm/<project>/<pipeline>/callback` (IF-26).
    pub(crate) fn pasm_callback(&self, path: &str, bearer: Option<&str>, body: &str) -> (u16, Value) {
        let parts: Vec<&str> = path.trim_start_matches("/pasm/").split('/').collect();
        let [project, pipeline, "callback"] = parts[..] else { return (404, json!({"error": "POST /pasm/<project>/<pipeline>/callback"})) };
        if !self.pasm_used() {
            return (404, json!({"error": "no such pipeline"}));
        }
        let Ok(Some(token)) = self.with_pasm(|s| s.token(project, pipeline)) else { return (404, json!({"error": "no such pipeline"})) };
        if !bearer.is_some_and(|b| same(b, &token)) {
            return (401, json!({"error": "a pipeline's callbacks carry its token: Authorization: Bearer <token>"}));
        }
        if body.len() > pasm::MAX_BODY {
            return (413, json!({"error": "a callback is at most 1 MB"}));
        }
        let Ok(input) = serde_json::from_str::<Value>(body) else { return (400, json!({"error": "not JSON"})) };
        if input["uuid"].as_str().is_none_or(str::is_empty) || input["idempotent_id"].as_str().is_none_or(str::is_empty) {
            return (400, json!({"error": "a callback needs uuid and idempotent_id"}));
        }
        let Ok(Some(root)) = self.with_pasm(|s| s.root(project, pipeline)) else { return (404, json!({"error": "no such pipeline"})) };
        let template = match self.pasm_template(&root, pipeline) {
            Ok((_, t)) => t,
            Err(why) => return (409, json!({"error": format!("the pipeline's template: {why}")})),
        };
        let opening = input["state"].as_str().and_then(|s| template.state(s)).is_some_and(|s| s.node == template.start);
        if opening && !input["reply_url"].as_str().is_some_and(|u| u.starts_with("http://") || u.starts_with("https://")) {
            return (400, json!({"error": "the opening callback carries reply_url, an http(s) URL every reply of the run goes to"}));
        }
        let outcome = match self.with_pasm(|s| s.take(project, pipeline, &template, &input, now_ms() as i64)) {
            Ok(o) => o,
            Err(why) => return (500, json!({"error": why})),
        };
        let answer = |run: &pasm::Run| {
            let state = template.by_node(run.node).map(|s| s.label.clone());
            json!({"run": run.id, "state": state, "agent": run.session, "queued": run.session.is_none()})
        };
        match outcome {
            Outcome::Duplicate => (200, json!({"result": "duplicate"})),
            Outcome::NoRun => (404, json!({"error": "no open run has this idempotent_id: a run opens with the start node's state"})),
            Outcome::Exists { run } => (409, json!({"error": "this idempotent_id opened a run already", "run": answer(&run)})),
            Outcome::Opened { run } => {
                self.pasm_assign(project, pipeline);
                let run = self.with_pasm(|s| s.run(&run.id)).ok().flatten().unwrap_or(run);
                (202, answer(&run))
            }
            Outcome::Moved { run, off_edge } => {
                self.pasm_deliver(&run.id);
                let mut a = answer(&run);
                a["off_edge"] = json!(off_edge);
                (202, a)
            }
            Outcome::Info { run } => {
                self.pasm_deliver(&run.id);
                (202, answer(&run))
            }
        }
    }

    /// Runs waiting for an agent are given, and their first callbacks go.
    fn pasm_assign(&self, project: &str, pipeline: &str) {
        for run in self.with_pasm(|s| s.assign(project, pipeline)).unwrap_or_default() {
            self.pasm_deliver(&run.id);
        }
    }

    /// What a run has to deliver goes to its agent's session queue: info at once, a node's callback
    /// once the iteration before has its reply. Two-phase (INV-26): `handed_ms` once saved in
    /// `session_callbacks.json`, `delivered_ms` once `flush_session` hands it to an open session.
    pub(crate) fn pasm_deliver(&self, run_id: &str) {
        loop {
            let now = now_ms() as i64;
            let Ok(Some(cb)) = self.with_pasm(|s| s.prepare_delivery(run_id, now)) else { return };
            let Ok(Some(run)) = self.with_pasm(|s| s.run(run_id)) else { return };
            let (Some(session), Ok(Some(root))) = (run.session.clone(), self.with_pasm(|s| s.root(&run.project, &run.pipeline))) else { return };
            let loaded = self.pasm_template(&root, &run.pipeline).ok();
            let (def, template) = match loaded {
                Some((d, t)) => (Some(d), Some(t)),
                None => (pasm::definition(&root, &run.pipeline).ok(), None),
            };
            let state = cb.node.and_then(|n| template.as_ref().and_then(|t| t.by_node(n)).cloned());
            let shown = json!({
                "pipeline": run.pipeline,
                "run": run.id,
                "idempotent_id": run.idempotent_id,
                "iteration": cb.iteration,
                "state": state.as_ref().map(|s| s.label.clone()),
                "data": cb.body["data"],
            });
            let (label, text) = if cb.info {
                (format!("pasm:{}:info", run.pipeline), pasm::delivered_text(None, &shown))
            } else {
                let mut parts = Vec::new();
                if cb.attempts > 1 {
                    parts.push(format!(
                        "Note: iteration {} is delivered again because the earlier attempt was interrupted before pasm_reply.",
                        cb.iteration.unwrap_or(1)
                    ));
                }
                if let Some(inst) = state.as_ref().and_then(|s| pasm::instruction(&root, &run.pipeline, s)).map(|t| t.trim().to_string()).filter(|t| !t.is_empty()) {
                    parts.push(inst);
                }
                if let (Some(d), Some(s)) = (&def, &state)
                    && let Ok(Some(proto)) = pasm::protocol_for_state(&root, d, s)
                {
                    parts.push(pasm::format_protocol_block(&proto));
                }
                let combined = (!parts.is_empty()).then(|| parts.join("\n\n"));
                (format!("pasm:{}", run.pipeline), pasm::delivered_text(combined.as_deref(), &shown))
            };
            // The session's queue keeps it while the session is closed (CON-164): its entry first,
            // then `handed_ms` once saved on disk, then `flush_session` (`delivered_ms` when open).
            self.session_url(&session, &root);
            self.queue_to_session(&session, session_callbacks::Queued { at_ms: now as u64, uuid: format!("pasm-{}", cb.uuid), label, text });
            let _ = self.with_pasm(|s| s.mark_handed(&cb.uuid, now));
            self.flush_session(&session);
            self.trigger_log(&cb.uuid, "pasm", &session, "delivered", &run.id);
            // The node, lit in the agent's tabs, with the run's path so far.
            if let (Some(state), Some(t)) = (&state, &template) {
                let path: Vec<u64> = self.with_pasm(|s| s.callbacks(&run.id)).unwrap_or_default().into_iter().filter(|c| !c.info && c.iteration.is_some()).filter_map(|c| c.node).map(|n| n as u64).collect();
                self.pasm_light(&session, &root, Lit { map: t.map as u64, instance: run.idempotent_id.clone(), node: state.node as u64, state: state.label.clone(), path });
            }
        }
    }

    pub(crate) fn pasm_mark_delivered(&self, cb_uuid: &str, now_ms: i64) {
        let _ = self.with_pasm(|s| s.mark_delivered(cb_uuid, now_ms));
    }

    /// Startup recovery (INV-26, journal#2156): assigns queued runs, redelivers iterations cut off
    /// in memory before `pasm_reply`, pushes callbacks left unhanded, and resumes unsent replies.
    pub(crate) fn pasm_recover_on_start(&self) {
        if !self.pasm_used() {
            return;
        }
        for (project, pipeline) in self.with_pasm(|s| s.queued_pipelines()).unwrap_or_default() {
            self.pasm_assign(&project, &pipeline);
        }
        for run in self.with_pasm(|s| s.redeliver_interrupted(None, pasm::MAX_ATTEMPTS)).unwrap_or_default() {
            self.pasm_deliver(&run);
        }
        for run in self.with_pasm(|s| s.undelivered_runs()).unwrap_or_default() {
            self.pasm_deliver(&run);
        }
        for unsent in self.with_pasm(|s| s.unsent_replies()).unwrap_or_default() {
            let template = self
                .with_pasm(|s| s.root(&unsent.run.project, &unsent.run.pipeline))
                .ok()
                .flatten()
                .and_then(|root| self.pasm_template(&root, &unsent.run.pipeline).ok())
                .map(|(_, t)| t);
            let state = template.as_ref().and_then(|t| t.by_node(unsent.node)).map(|s| s.label.clone());
            let body = json!({
                "pipeline": unsent.run.pipeline,
                "idempotent_id": unsent.run.idempotent_id,
                "run": unsent.run.id,
                "iteration": unsent.iteration,
                "state": state,
                "data": unsent.data,
            });
            self.pasm_send_from(&unsent.run, unsent.iteration, body, unsent.next_attempt);
        }
    }

    /// Redelivers any waiting PASM iteration on `session` whose turn ended `Failed` or `Abandoned`
    /// or whose window closed without `Leave::Keep` before `pasm_reply` (INV-26).
    pub fn pasm_session_interrupted(&self, session: &str) {
        if !self.pasm_used() || session.is_empty() {
            return;
        }
        for run in self.with_pasm(|s| s.redeliver_interrupted(Some(session), pasm::MAX_ATTEMPTS)).unwrap_or_default() {
            self.pasm_deliver(&run);
        }
    }

    /// Every 5 s: runs waiting for an agent, deliveries left by a restart (INV-26), and closed runs
    /// past their days swept, once an hour.
    pub(crate) fn pasm_tick(&self) {
        if !self.pasm_used() {
            return;
        }
        for (project, pipeline) in self.with_pasm(|s| s.queued_pipelines()).unwrap_or_default() {
            self.pasm_assign(&project, &pipeline);
        }
        for run in self.with_pasm(|s| s.undelivered_runs()).unwrap_or_default() {
            self.pasm_deliver(&run);
        }
        // The agents' tool calls of each answered iteration, from their sessions' logs, once the
        // log has them: a tool's call is written after it returns.
        let now = now_ms() as i64;
        for it in self.with_pasm(|s| s.uncollected(now - 5_000)).unwrap_or_default() {
            let Ok(Some(root)) = self.with_pasm(|s| s.root(&it.project, &it.pipeline)) else { continue };
            let log = crate::project_dash::sessions_dir(&self.data_dir, &root).join(format!("{}.jsonl", it.session));
            let lines: Vec<String> = std::fs::read_to_string(&log).map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default();
            for (tool, input, output) in pasm::tool_calls_in_log(&lines, it.delivered_ms, it.replied_ms + 1_000) {
                let _ = self.with_pasm(|s| s.tool_call(&it.run, it.iteration, now, &tool, &input, &output));
            }
            let _ = self.with_pasm(|s| s.collected(&it.run, it.iteration, now));
        }
        let due = self.pasm_swept.lock().expect("pasm swept").is_none_or(|at| at.elapsed() > Duration::from_secs(3600));
        if due {
            *self.pasm_swept.lock().expect("pasm swept") = Some(std::time::Instant::now());
            let days = pasm::keep_days(&self.data_dir);
            let _ = self.with_pasm(|s| s.sweep(days, now_ms() as i64));
        }
    }

    /// POSTs a reply to a run's client, signed, three tries; every try recorded. Off this thread.
    fn pasm_send(&self, run: &pasm::Run, iteration: i64, body: Value) {
        self.pasm_send_from(run, iteration, body, 1);
    }

    fn pasm_send_from(&self, run: &pasm::Run, iteration: i64, body: Value, from_attempt: i64) {
        let Ok(Some(token)) = self.with_pasm(|s| s.token(&run.project, &run.pipeline)) else { return };
        let (pasm, run) = (std::sync::Arc::downgrade(&self.pasm), run.clone());
        std::thread::spawn(move || {
            let text = body.to_string();
            let sig = signature(&token, &text);
            let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(30))).build().into();
            let record_try = |attempt: i64, status: Option<u16>, err: Option<&str>| {
                if let Some(lock) = pasm.upgrade()
                    && let Some(store) = lock.lock().expect("pasm").as_mut()
                {
                    let _ = store.reply_try(&run.id, iteration, attempt, now_ms() as i64, status, err);
                }
            };
            for (attempt, wait) in [(1, 0u64), (2, 1), (3, 5)] {
                if pasm.upgrade().is_none() {
                    return;
                }
                if attempt < from_attempt {
                    continue;
                }
                if attempt > from_attempt {
                    std::thread::sleep(Duration::from_secs(wait));
                }
                match agent.post(&run.reply_url).header("content-type", "application/json").header("x-multitool-signature", &sig).send(text.as_str()) {
                    Ok(reply) => {
                        let status = reply.status().as_u16();
                        record_try(attempt, Some(status), None);
                        if status < 500 {
                            return;
                        }
                    }
                    Err(e) => {
                        record_try(attempt, None, Some(&e.to_string()));
                    }
                }
                if attempt == 2 {
                    std::thread::sleep(Duration::from_secs(25));
                }
            }
        });
    }

    /// The agents' PASM tools (IF-27), for the session `session` in the project at `root`.
    pub fn pasm_op(&self, op: &str, session: &str, root: &str, input: &Value) -> (u16, Value) {
        let project = crate::project_dash::id_of_folder(&self.data_dir, root);
        let name = input["pipeline"].as_str().or(input["name"].as_str()).unwrap_or_default().to_string();
        let now = now_ms() as i64;
        let known = |name: &str| self.with_pasm(|s| s.token(&project, name)).ok().flatten().is_some();
        match op {
            "pasm_create" => {
                if !pasm::valid_name(&name) {
                    return (400, json!({"error": "a pipeline's name is 1 to 40 of a-z, 0-9 and -"}));
                }
                let Some(flowchart) = input["flowchart"].as_i64() else { return (400, json!({"error": "flowchart is the id of the template flowchart"})) };
                let protocol = match &input["protocol"] {
                    Value::Null => None,
                    Value::String(s) => (!s.trim().is_empty()).then(|| s.trim().to_string()),
                    _ => return (400, json!({"error": "protocol must be a string (protocol name or path)"})),
                };
                let mut protocols = std::collections::BTreeMap::new();
                match &input["protocols"] {
                    Value::Null => {}
                    Value::Object(map) => {
                        for (k, v) in map {
                            let Some(s) = v.as_str() else {
                                return (400, json!({"error": format!("protocols.{k} must be a string (protocol name, path, or \"none\")")}));
                            };
                            protocols.insert(k.clone(), s.to_string());
                        }
                    }
                    _ => return (400, json!({"error": "protocols must be an object mapping state labels or slugs to protocol names/paths"})),
                }
                let def = pasm::Definition {
                    name: name.clone(),
                    description: input["description"].as_str().unwrap_or_default().to_string(),
                    flowchart,
                    protocol,
                    protocols,
                };
                let path = pasm::definition_path(root, &name);
                let _ = std::fs::create_dir_all(path.parent().expect("a folder").join("states"));
                if let Err(e) = std::fs::write(&path, toml::to_string(&def).unwrap_or_default()) {
                    return (500, json!({"error": format!("writing {}: {e}", path.display())}));
                }
                let (def, template) = match self.pasm_template(root, &name) {
                    Ok(pair) => pair,
                    Err(why) => {
                        let _ = std::fs::remove_file(&path);
                        return (400, json!({"error": why}));
                    }
                };
                let token = match self.with_pasm(|s| s.create(&project, &name, root, now)) {
                    Ok(t) => t,
                    Err(why) => return (500, json!({"error": why})),
                };
                let states: Vec<Value> = template
                    .states
                    .iter()
                    .map(|s| {
                        let mut entry = json!({"state": s.label, "kind": s.kind, "instruction": format!(".harness/pasm/{name}/states/{}.md", s.file)});
                        if let Ok(Some(proto)) = pasm::protocol_for_state(root, &def, s) {
                            entry["protocol"] = json!(proto.name);
                        }
                        entry
                    })
                    .collect();
                (
                    200,
                    json!({
                        "pipeline": name,
                        "callback_url": format!("http://127.0.0.1:{}/pasm/{project}/{name}/callback", self.port),
                        "token": token,
                        "states": states,
                        "next": "Write each state's instruction file; agents join with pasm_join; the client posts callbacks with Authorization: Bearer <token>, the opening one (the start node's state) with reply_url. A client not on this machine reaches the daemon through a tunnel.",
                    }),
                )
            }
            "pasm_join" => {
                if !known(&name) {
                    return (404, json!({"error": format!("no pipeline {name} in this project: pasm_create makes one")}));
                }
                if let Err(why) = self.with_pasm(|s| s.join(&project, &name, session, now)) {
                    return (500, json!({"error": why}));
                }
                self.pasm_assign(&project, &name);
                (200, json!({"joined": name, "next": "Callbacks of the runs you are given come as [callback:pasm:<pipeline>]: the state's instruction, then the callback as data. Answer each with pasm_reply."}))
            }
            "pasm_leave" => {
                let open = self.with_pasm(|s| s.run_of_session(&project, &name, session)).ok().flatten();
                if let Some(run) = open {
                    if input["abandon"] != true {
                        return (409, json!({"error": format!("you hold the open run {} ({}): finish it, or leave with abandon: true, which closes it as abandoned and tells the client", run.id, run.idempotent_id)}));
                    }
                    let _ = self.with_pasm(|s| s.close(&run.id, "abandoned", now));
                    self.pasm_send(&run, run.iteration, json!({"pipeline": run.pipeline, "idempotent_id": run.idempotent_id, "run": run.id, "iteration": run.iteration, "abandoned": true}));
                }
                let left = self.with_pasm(|s| s.leave(&project, &name, session)).unwrap_or(false);
                self.pasm_assign(&project, &name);
                (200, json!({"left": left}))
            }
            "pasm_reply" => {
                let runs: Vec<pasm::Run> = self.with_pasm(|s| s.runs_of_session(session)).unwrap_or_default().into_iter().filter(|r| r.project == project && (name.is_empty() || r.pipeline == name)).collect();
                let run = match runs.as_slice() {
                    [one] => one.clone(),
                    [] => return (404, json!({"error": "you hold no open PASM run to answer"})),
                    _ => return (400, json!({"error": "you hold runs of several pipelines: say which with pipeline"})),
                };
                // JSON given as a string (some models send it so) is the JSON it holds.
                let data = match &input["data"] {
                    Value::String(text) => serde_json::from_str::<Value>(text).ok().filter(|v| v.is_object() || v.is_array()).unwrap_or_else(|| input["data"].clone()),
                    other => other.clone(),
                };
                // An iteration named must be the one waiting: a repeated reply never answers the next.
                if let Some(named) = input["iteration"].as_i64() {
                    let waiting = self.with_pasm(|s| s.waiting_iteration(&run.id)).ok().flatten().map(|(n, _)| n);
                    if waiting != Some(named) {
                        return (409, json!({"error": format!("iteration {named} does not wait for a reply; waiting: {waiting:?}")}));
                    }
                }
                let Ok(Some((iteration, node))) = self.with_pasm(|s| s.reply(&run.id, &data, now)) else {
                    return (409, json!({"error": "no iteration of your run waits for a reply: each is answered once"}));
                };
                let template = self.with_pasm(|s| s.root(&run.project, &run.pipeline)).ok().flatten().and_then(|root| self.pasm_template(&root, &run.pipeline).ok()).map(|(_, t)| t);
                let state = template.as_ref().and_then(|t| t.by_node(node)).cloned();
                let end = state.as_ref().is_some_and(|s| s.kind == "end");
                self.pasm_send(&run, iteration, json!({"pipeline": run.pipeline, "idempotent_id": run.idempotent_id, "run": run.id, "iteration": iteration, "state": state.as_ref().map(|s| s.label.clone()), "data": data}));
                if end {
                    let _ = self.with_pasm(|s| s.close(&run.id, "done", now));
                    self.pasm_assign(&run.project, &run.pipeline);
                } else {
                    self.pasm_deliver(&run.id);
                }
                (200, json!({"replied": iteration, "closed": end}))
            }
            "pasm_status" => {
                if name.is_empty() {
                    return (200, json!({"pipelines": self.with_pasm(|s| s.pipelines(&project)).unwrap_or_default()}));
                }
                match self.with_pasm(|s| s.status(&project, &name)) {
                    Ok(v) => (200, v),
                    Err(why) => (500, json!({"error": why})),
                }
            }
            _ => (404, json!({"error": "no such PASM op"})),
        }
    }
}
