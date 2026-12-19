//! The plan pipeline's daemon side (CON-226, journal#2300, journal#2305): the agent's tools, and
//! what a close of one of its todos does.

use serde_json::{Value, json};

use crate::plan_pipeline::{self, Pipeline, State, Task, VerifierGate, VerifyPhase};
use crate::{Daemon, WindowEvent, memory};

const LABEL: &str = "pipeline:plan";
const VERIFY_LABEL: &str = "pipeline:verify";

impl Daemon {
    /// A memory call on the project at `root`, as a session's would go: to a shared daemon when the
    /// project is bound to one (CON-225), else here. Answers its result.
    fn plan_memory(&self, root: &str, call: Value) -> Result<Value, String> {
        let (status, reply) = self.memory_op(&json!({"root": root, "owner": "plan-pipeline", "call": call}).to_string());
        if status == 200 {
            Ok(reply["result"].clone())
        } else {
            Err(reply["error"].as_str().map_or_else(|| format!("the memory daemon answered {status}"), str::to_string))
        }
    }

    fn plan_map(&self, root: &str, map: u64) -> Result<harness_api::MapData, String> {
        let result = self.plan_memory(root, json!({"op": "map_read", "map": map}))?;
        serde_json::from_value(result).map_err(|_| format!("flowchart #{map} is not in this project's journal"))
    }

    fn plan_save(&self, pipelines: &[Pipeline]) {
        if let Err(why) = plan_pipeline::save(&self.data_dir, pipelines) {
            eprintln!("multitool daemon: the plan pipelines were not saved: {why}");
        }
    }

    /// The plan's chart drawn in the session's tabs, its current task lit and the done ones marked
    /// (journal#2305); at the end, all done and none lit.
    fn plan_light(&self, p: &Pipeline) {
        let windows = self.tab_windows_of(&p.session);
        if windows.is_empty() {
            return;
        }
        let Ok(map) = self.plan_map(&p.root, p.map) else { return };
        let (node, state) = match p.current() {
            Some(task) => {
                let st = match &p.verifier {
                    Some(v) if v.todo == task.todo => match &v.phase {
                        VerifyPhase::Pending => format!("journal#{} (verify:pending)", task.todo),
                        VerifyPhase::Spawning => format!("journal#{} (verify:spawning)", task.todo),
                        VerifyPhase::InReview { round } => format!("journal#{} (verify:in_review:r{round})", task.todo),
                        VerifyPhase::ReworkRequested { round, .. } => format!("journal#{} (verify:rework:r{round})", task.todo),
                        VerifyPhase::Approved { round, .. } => format!("journal#{} (verify:approved:r{round})", task.todo),
                    },
                    _ => format!("journal#{}", task.todo),
                };
                (task.node, st)
            }
            None => (0, "done".to_string()),
        };
        for window in windows {
            self.deliver(&window, WindowEvent::Flow { map: map.clone(), instance: "plan".into(), node, state: state.clone(), off_chart: false, path: p.done_nodes(), run: None });
        }
    }

    /// What the agent is told to do next.
    fn plan_instruction(p: &Pipeline) -> String {
        let total = p.tasks.len();
        match p.tasks.iter().position(|t| !t.done) {
            Some(k) => format!(
                "Debug Pipeline (CON-226), flowchart #{}: task {} of {total} is journal#{}. Read it with journal_get and work it by its verification contract: implement it (Implements journal#T, unverified), build/instrument any planned callbacks & env-gated debug router (/debug/approve) in Debug Pipeline, verify every planned callback in sequence via unit + mocked integration tests or live runs using your session callback_url, and record a Verifies entry flagged verified with its proof. That entry closes the todo: the harness closes it and sends you the next task; do not close it yourself. Work this task only. If it cannot be done, journal why and call plan_pipeline_stop with the reason. Never approve anything for the user.",
                p.map,
                k + 1,
                p.tasks[k].todo
            ),
            None => format!("Every task of the Debug Pipeline (flowchart #{}) is closed.", p.map),
        }
    }

    /// Told to the user: in the session's window, and on Telegram when it is set up.
    fn plan_tell(&self, session: &str, text: &str) {
        if let Some(host) = self.conversations() {
            host.notify(session, LABEL, text);
        }
        let _ = crate::telegram::send(self, text, &[], Some(session));
    }

    /// The plan's chart at `root`, if it is a chain of open todos; else the status and why.
    fn plan_chart(&self, root: &str, map: u64) -> Result<plan_pipeline::Chain, (u16, String)> {
        let chart = self.plan_map(root, map).map_err(|why| (404, why))?;
        let chain = plan_pipeline::chain(&chart).map_err(|why| (400, why))?;
        for (_, todo) in &chain.2 {
            let entry = self.plan_memory(root, json!({"op": "journal_get", "id": todo})).unwrap_or(Value::Null);
            if entry["open"] != true {
                return Err((400, format!("journal#{todo} is not an open todo: a plan pipeline runs the plan's open todos")));
            }
        }
        Ok(chain)
    }

    /// The agent's tools (CON-226): start (or resume), edit, stop, status; and, for the harness,
    /// check (a pipeline plan's chart before the person is asked) and start `by_harness` (the plan
    /// approved: the first task delivered to the session, CON-226 as amended).
    pub(crate) fn plan_pipeline_op(&self, op: &str, session: &str, root: &str, planning: bool, input: &Value) -> (u16, Value) {
        match op {
            "plan_pipeline_check" => {
                let Some(map) = input["flowchart"].as_u64() else { return (400, json!({"error": crate::PIPELINE_CHART_NEEDED})) };
                match self.plan_chart(root, map) {
                    Ok((_, _, chain)) => (200, json!({"ok": true, "tasks": chain.iter().map(|(_, todo)| todo).collect::<Vec<_>>()})),
                    Err((status, why)) => (status, json!({"error": format!("The plan's chart is not a chain of its open todos: {why}. Fix it, then call this again.")})),
                }
            }
            "plan_pipeline_start" => {
                let by_harness = input["by_harness"] == true;
                // The harness's start after an approval, seen twice (a replay), starts nothing twice.
                if by_harness
                    && let Some(map) = input["flowchart"].as_u64()
                    && self.plan_pipelines.lock().expect("plan pipelines").iter().any(|p| p.session == session && p.map == map && p.state == State::Running)
                {
                    return (200, json!({"running": map}));
                }
                if planning {
                    return (409, json!({"error": "plan mode is on: a plan pipeline starts once the user has approved the plan (mode__plan_exit)"}));
                }
                let Some(map) = input["flowchart"].as_u64() else { return (400, json!({"error": "flowchart is the id of the plan's flowchart"})) };
                let exit_at_end = input["exit_at_end"].as_bool();
                // Resumed: the same chart of this session, paused or running.
                let resumed = {
                    let mut all = self.plan_pipelines.lock().expect("plan pipelines");
                    let found = all.iter_mut().find(|p| p.session == session && p.map == map && p.state != State::Done).map(|p| {
                        p.state = State::Running;
                        if let Some(e) = exit_at_end {
                            p.exit_at_end = e;
                        }
                        p.clone()
                    });
                    if found.is_some() {
                        self.plan_save(&all);
                    }
                    found
                };
                if let Some(p) = resumed {
                    self.plan_light(&p);
                    return (200, json!({"resumed": map, "tasks": tasks_of(&p), "exit_at_end": p.exit_at_end, "next": Self::plan_instruction(&p)}));
                }
                if let Some(other) = self.plan_pipelines.lock().expect("plan pipelines").iter().find(|p| p.session == session && p.state == State::Running) {
                    return (409, json!({"error": format!("this session runs the plan pipeline of flowchart #{} already: plan_pipeline_stop it first", other.map)}));
                }
                let (start, end, chain) = match self.plan_chart(root, map) {
                    Ok(c) => c,
                    Err((status, why)) => return (status, json!({"error": why})),
                };
                let verifier = input.get("verifier").filter(|v| v.is_object() || v.as_bool() == Some(true)).and_then(|v| {
                    let &(node, todo) = chain.last()?;
                    Some(VerifierGate {
                        todo,
                        node,
                        protocol: v.get("protocol").and_then(|s| s.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
                        criteria: v.get("criteria").and_then(|s| s.as_str()).unwrap_or_default().trim().to_string(),
                        adapter: v.get("adapter").and_then(|s| s.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
                        model: v.get("model").and_then(|s| s.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
                        verifier_session: None,
                        verifier_nick: None,
                        phase: VerifyPhase::Pending,
                    })
                });
                let p = Pipeline {
                    session: session.to_string(),
                    root: root.to_string(),
                    map,
                    start,
                    end,
                    tasks: chain.into_iter().map(|(node, todo)| Task { node, todo, done: false }).collect(),
                    exit_at_end: exit_at_end.unwrap_or(false),
                    verifier,
                    state: State::Running,
                };
                {
                    let mut all = self.plan_pipelines.lock().expect("plan pipelines");
                    all.retain(|o| !(o.session == session && o.map == map));
                    all.push(p.clone());
                    self.plan_save(&all);
                }
                self.plan_light(&p);
                let is_at_verifier = p.current().zip(p.verifier.as_ref()).is_some_and(|(t, v)| t.todo == v.todo);
                if is_at_verifier {
                    self.maybe_activate_verifier(session, map);
                } else if by_harness && let Some(host) = self.conversations() {
                    host.deliver_to(session, LABEL, &Self::plan_instruction(&p));
                }
                (200, json!({"started": map, "tasks": tasks_of(&p), "exit_at_end": p.exit_at_end, "verifier": p.verifier, "next": Self::plan_instruction(&p)}))
            }
            "plan_pipeline_edit" => {
                let mut all = self.plan_pipelines.lock().expect("plan pipelines");
                let Some(p) = all.iter_mut().find(|p| p.session == session && p.state != State::Done) else { return (404, json!({"error": "this session has no plan pipeline running or paused"})) };
                if let Some(e) = input["exit_at_end"].as_bool() {
                    p.exit_at_end = e;
                }
                let answer = json!({"flowchart": p.map, "tasks": tasks_of(p), "exit_at_end": p.exit_at_end, "state": p.state});
                let all_now = all.clone();
                drop(all);
                self.plan_save(&all_now);
                (200, answer)
            }
            "plan_pipeline_stop" => {
                let why = input["why"].as_str().or(input["reason"].as_str()).unwrap_or("stopped by the agent").to_string();
                let stopped = {
                    let mut all = self.plan_pipelines.lock().expect("plan pipelines");
                    let found = all.iter_mut().find(|p| p.session == session && p.state == State::Running).map(|p| {
                        p.state = State::Paused { why: why.clone() };
                        p.clone()
                    });
                    if found.is_some() {
                        self.plan_save(&all);
                    }
                    found
                };
                let Some(p) = stopped else { return (404, json!({"error": "this session has no running plan pipeline"})) };
                self.plan_tell(session, &format!("The plan pipeline of flowchart #{} is paused at {}: {why}. plan_pipeline_start resumes it.", p.map, p.current().map_or("its end".to_string(), |t| format!("journal#{}", t.todo))));
                (200, json!({"paused": p.map, "why": why}))
            }
            _ => {
                let all_project = input["all_project"] == true;
                let project = crate::project_dash::id_of_folder(&self.data_dir, root);
                let all = self.plan_pipelines.lock().expect("plan pipelines");
                let mine: Vec<Value> = all
                    .iter()
                    .filter(|p| {
                        if all_project {
                            crate::project_dash::id_of_folder(&self.data_dir, &p.root) == project
                        } else {
                            p.session == session
                                || p.verifier.as_ref().and_then(|v| v.verifier_session.as_deref()) == Some(session)
                        }
                    })
                    .map(|p| json!({
                        "flowchart": p.map,
                        "session": p.session,
                        "tasks": tasks_of(p),
                        "exit_at_end": p.exit_at_end,
                        "state": p.state,
                        "current": p.current().map(|t| t.todo),
                        "verifier": p.verifier,
                    }))
                    .collect();
                (200, json!({"pipelines": mine}))
            }
        }
    }

    fn is_verifier_caller(&self, gate: &VerifierGate, caller: &str) -> bool {
        if gate.verifier_session.as_deref() == Some(caller) {
            return true;
        }
        if let (Some(nick), Some(host)) = (gate.verifier_nick.as_deref(), self.conversations()) {
            return host.list_agents().into_iter().any(|a| {
                a["id"].as_str() == Some(caller) && a["nick"].as_str() == Some(nick)
            });
        }
        false
    }

    /// Hard 403 Trust Boundary (CON-244): blocks any attempt by the Implementer or any non-verifier
    /// session to close or abandon an active pipeline's terminal Verifier Gate todo.
    pub(crate) fn verifier_gate_guard(&self, root: &str, call: &memory::Call, writer: Option<&str>, owner: &str) -> Option<String> {
        if owner == "plan-pipeline" {
            return None;
        }
        let id = match call {
            memory::Call::JournalClose { id, .. } => *id,
            memory::Call::More { more: harness_api::MemoryOp::JournalAbandon { id, .. } } => *id,
            _ => return None,
        };
        let project = crate::project_dash::id_of_folder(&self.data_dir, root);
        let all = self.plan_pipelines.lock().expect("plan pipelines");
        for p in all.iter().filter(|p| p.state != State::Done && crate::project_dash::id_of_folder(&self.data_dir, &p.root) == project) {
            if let Some(gate) = &p.verifier
                && gate.todo == id
            {
                let allowed = writer.is_some_and(|w| self.is_verifier_caller(gate, w));
                if !allowed {
                    let who = gate.verifier_nick.as_deref().unwrap_or("the assigned Verifier subagent");
                    return Some(format!(
                        "journal#{id} is a Verifier Gate todo (CON-244): only {who} may approve and close it via pipeline_verify_approve."
                    ));
                }
            }
        }
        None
    }

    /// Spawns the sibling Verifier tab when a running pipeline reaches its terminal Verifier Gate
    /// (CON-244). Idempotent: does nothing if already past `VerifyPhase::Pending`.
    fn maybe_activate_verifier(&self, session: &str, map: u64) {
        let spawn_spec = {
            let mut all = self.plan_pipelines.lock().expect("plan pipelines");
            let Some(p) = all.iter_mut().find(|p| p.session == session && p.map == map && p.state == State::Running) else { return };
            let Some(gate) = p.verifier.as_mut() else { return };
            if gate.phase != VerifyPhase::Pending {
                return;
            }
            gate.phase = VerifyPhase::Spawning;
            let nick = gate.verifier_nick.clone().unwrap_or_else(|| format!("verifier-f{map}"));
            gate.verifier_nick = Some(nick.clone());
            let spec = (
                p.session.clone(),
                p.root.clone(),
                nick,
                gate.todo,
                gate.protocol.clone(),
                gate.criteria.clone(),
                gate.adapter.clone(),
                gate.model.clone(),
            );
            self.plan_save(&all);
            spec
        };
        let (impl_session, _root, nick, todo, protocol, criteria, adapter, model) = spawn_spec;
        let proto_line = protocol.as_deref().map(|pr| format!("Verification protocol: `{pr}`.")).unwrap_or_else(|| "Verification protocol: standard project verification contract.".to_string());
        let criteria_line = if criteria.is_empty() {
            String::new()
        } else {
            format!("\nAdditional owner acceptance criteria: {criteria}")
        };
        let prompt = format!(
            "You are the independent Verifier subagent (`{nick}`) for Debug Pipeline flowchart #{map}, Verifier Gate `journal#{todo}` (CON-244).\n\
            Implementer session: `{impl_session}`.\n\
            {proto_line}{criteria_line}\n\
            Instructions:\n\
            1. Inspect the Implementer's work, diffs, tests, and journal proofs thoroughly against the verification protocol and acceptance criteria.\n\
            2. You may communicate directly with the Implementer via `agent_send`.\n\
            3. If any defect or gap exists, call `pipeline_verify_reject` with `flowchart: {map}` and a concrete `defects` list. The harness will route rework to the Implementer and wake you when they resubmit.\n\
            4. ONLY when every criterion is satisfied, call your exclusive completion handle `pipeline_verify_approve` with `flowchart: {map}`, `summary`, and `proof`. Only you have permission to close this gate and finish the plan."
        );
        let spawned_session = self.conversations().and_then(|host| {
            host.spawn_verifier(&impl_session, &nick, todo, adapter.as_deref(), model.as_deref(), &prompt)
        });
        let updated = {
            let mut all = self.plan_pipelines.lock().expect("plan pipelines");
            let found = all.iter_mut().find(|p| p.session == impl_session && p.map == map).map(|p| {
                if let Some(gate) = p.verifier.as_mut() {
                    gate.verifier_session = spawned_session.clone();
                    gate.phase = VerifyPhase::InReview { round: 1 };
                }
                p.clone()
            });
            if found.is_some() {
                self.plan_save(&all);
            }
            found
        };
        if let Some(p) = updated {
            self.plan_light(&p);
            if let Some(host) = self.conversations() {
                if let Some(vs) = spawned_session.as_deref() {
                    host.deliver_to(vs, VERIFY_LABEL, &prompt);
                }
                host.deliver_to(
                    &impl_session,
                    VERIFY_LABEL,
                    &format!(
                        "Verifier Gate active (flowchart #{map}, `journal#{todo}`, Round 1). Independent Verifier `{nick}` is reviewing your work in a sibling tab. You cannot close or self-verify `journal#{todo}`; wait for `{nick}` to approve via `pipeline_verify_approve` or send rework via `pipeline_verify_reject` (A2A via `agent_send` is open)."
                    ),
                );
            }
            self.plan_tell(&impl_session, &format!("Verifier Gate (flowchart #{map}, Round 1): spawned `{nick}` to verify `journal#{todo}`."));
        }
    }

    /// Exclusive Verifier Gate state-machine ops (CON-244):
    /// - `pipeline_verify_reject` (Verifier-only, 403 for Implementer)
    /// - `pipeline_verify_resubmit` (Implementer-only, 403 for Verifier)
    /// - `pipeline_verify_approve` (Verifier-only exclusive completion handle, 403 for Implementer)
    pub(crate) fn pipeline_verify_op(&self, op: &str, caller: &str, root: &str, input: &Value) -> (u16, Value) {
        let project = crate::project_dash::id_of_folder(&self.data_dir, root);
        let target_map = input["flowchart"].as_u64();
        match op {
            "pipeline_verify_reject" => {
                let defects = input["defects"].as_str().map(str::trim).filter(|s| !s.is_empty());
                let Some(defects) = defects else {
                    return (400, json!({"error": "defects is required: list the concrete issues the Implementer must fix"}));
                };
                let result = {
                    let mut all = self.plan_pipelines.lock().expect("plan pipelines");
                    let Some(p) = all.iter_mut().find(|p| {
                        p.state == State::Running
                            && crate::project_dash::id_of_folder(&self.data_dir, &p.root) == project
                            && p.verifier.is_some()
                            && target_map.is_none_or(|m| p.map == m)
                    }) else {
                        return (404, json!({"error": "no active pipeline with a Verifier Gate found in this project"}));
                    };
                    let gate = p.verifier.as_mut().expect("verifier gate");
                    if !self.is_verifier_caller(gate, caller) {
                        return (403, json!({"error": "only the assigned Verifier subagent may call pipeline_verify_reject"}));
                    }
                    let round = gate.round().max(1);
                    gate.phase = VerifyPhase::ReworkRequested { round, defects: defects.to_string() };
                    let snapshot = p.clone();
                    self.plan_save(&all);
                    (snapshot, round)
                };
                let (p, round) = result;
                self.plan_light(&p);
                let nick = p.verifier.as_ref().and_then(|v| v.verifier_nick.as_deref()).unwrap_or("verifier");
                if let Some(host) = self.conversations() {
                    host.deliver_to(
                        &p.session,
                        VERIFY_LABEL,
                        &format!(
                            "Verifier `{nick}` REJECTED Round {round} (flowchart #{}):\n{defects}\n\nFix every defect, verify your changes, and call `pipeline_verify_resubmit` with a summary (you may also coordinate with `{nick}` via `agent_send`).",
                            p.map
                        ),
                    );
                }
                self.plan_tell(&p.session, &format!("Verifier Gate (flowchart #{}, Round {round}): `{nick}` requested rework.", p.map));
                (200, json!({"status": "rework_requested", "flowchart": p.map, "round": round, "defects": defects}))
            }
            "pipeline_verify_resubmit" => {
                let summary = input["summary"].as_str().map(str::trim).filter(|s| !s.is_empty());
                let Some(summary) = summary else {
                    return (400, json!({"error": "summary is required: describe what you fixed for the Verifier"}));
                };
                let result = {
                    let mut all = self.plan_pipelines.lock().expect("plan pipelines");
                    let Some(p) = all.iter_mut().find(|p| {
                        p.state == State::Running
                            && crate::project_dash::id_of_folder(&self.data_dir, &p.root) == project
                            && p.verifier.is_some()
                            && target_map.is_none_or(|m| p.map == m)
                    }) else {
                        return (404, json!({"error": "no active pipeline with a Verifier Gate found in this project"}));
                    };
                    if p.session != caller {
                        return (403, json!({"error": "only the Implementer session may call pipeline_verify_resubmit"}));
                    }
                    let gate = p.verifier.as_mut().expect("verifier gate");
                    let next_round = match &gate.phase {
                        VerifyPhase::ReworkRequested { round, .. } => round + 1,
                        _ => return (409, json!({"error": "pipeline_verify_resubmit is only valid after the Verifier requested rework"})),
                    };
                    gate.phase = VerifyPhase::InReview { round: next_round };
                    let verifier_session = gate.verifier_session.clone();
                    let snapshot = p.clone();
                    self.plan_save(&all);
                    (snapshot, next_round, verifier_session)
                };
                let (p, next_round, verifier_session) = result;
                self.plan_light(&p);
                if let (Some(host), Some(vs)) = (self.conversations(), verifier_session.as_deref()) {
                    host.deliver_to(
                        vs,
                        VERIFY_LABEL,
                        &format!(
                            "Implementer resubmitted for Round {next_round} (flowchart #{}):\n{summary}\n\nRe-verify against the protocol and call `pipeline_verify_approve` (if all criteria pass) or `pipeline_verify_reject` (if defects remain).",
                            p.map
                        ),
                    );
                }
                self.plan_tell(&p.session, &format!("Verifier Gate (flowchart #{}, Round {next_round}): Implementer resubmitted for review.", p.map));
                (200, json!({"status": "in_review", "flowchart": p.map, "round": next_round}))
            }
            "pipeline_verify_approve" => {
                let summary = input["summary"].as_str().map(str::trim).filter(|s| !s.is_empty());
                let proof = input["proof"].as_str().map(str::trim).filter(|s| !s.is_empty());
                let (Some(summary), Some(proof)) = (summary, proof) else {
                    return (400, json!({"error": "summary and proof are required to approve and close the Verifier Gate"}));
                };
                let approved = {
                    let mut all = self.plan_pipelines.lock().expect("plan pipelines");
                    let Some(p) = all.iter_mut().find(|p| {
                        p.state == State::Running
                            && crate::project_dash::id_of_folder(&self.data_dir, &p.root) == project
                            && p.verifier.is_some()
                            && target_map.is_none_or(|m| p.map == m)
                    }) else {
                        return (404, json!({"error": "no active pipeline with a Verifier Gate found in this project"}));
                    };
                    let gate = p.verifier.as_mut().expect("verifier gate");
                    if !self.is_verifier_caller(gate, caller) {
                        return (403, json!({"error": "only the assigned Verifier subagent may call pipeline_verify_approve to close this gate"}));
                    }
                    let round = gate.round().max(1);
                    let todo = gate.todo;
                    let node = gate.node;
                    let verifier_session = gate.verifier_session.clone();
                    let nick = gate.verifier_nick.clone().unwrap_or_else(|| "verifier".to_string());
                    gate.phase = VerifyPhase::Approved { round, proof: proof.to_string() };
                    if let Some(t) = p.tasks.iter_mut().find(|t| t.todo == todo) {
                        t.done = true;
                    }
                    if p.current().is_none() {
                        p.state = State::Done;
                    }
                    let snapshot = p.clone();
                    self.plan_save(&all);
                    (snapshot, todo, node, round, verifier_session, nick)
                };
                let (p, todo, node, round, verifier_session, nick) = approved;
                // Record verified journal entry and close the terminal todo as the harness.
                let body = format!(
                    "Verifies journal#{todo} (CON-244 Verifier Gate `{nick}`, Round {round}): {summary}. Independent verification proof: {proof}"
                );
                let _ = self.plan_memory(
                    &p.root,
                    json!({
                        "op": "journal_add",
                        "entry": {
                            "body": body,
                            "category": "verification",
                            "tags": ["verifier", "pipelines", "verified"],
                            "flags": ["verified"],
                            "proofs": [proof],
                        }
                    }),
                );
                let _ = self.plan_memory(
                    &p.root,
                    json!({
                        "op": "journal_close",
                        "id": todo,
                        "resolution": format!("Approved by Verifier `{nick}` in Round {round}: {summary}"),
                    }),
                );
                let _ = self.plan_memory(
                    &p.root,
                    json!({"op": "more", "more": {"op": "map_node_state", "map": p.map, "node": node, "state": "done"}}),
                );
                self.plan_light(&p);
                if let Some(host) = self.conversations() {
                    if p.state == State::Done {
                        host.pipeline_end(&p.session);
                    }
                    let text = format!(
                        "Verifier `{nick}` APPROVED Verifier Gate `journal#{todo}` (flowchart #{}, Round {round}): {summary}",
                        p.map
                    );
                    let _ = crate::telegram::send(self, &text, &[], Some(&p.session));
                    host.deliver_to(&p.session, VERIFY_LABEL, &text);
                    if let Some(vs) = verifier_session.as_deref() {
                        host.close_session(vs);
                    }
                }
                (200, json!({"status": "approved", "flowchart": p.map, "todo": todo, "round": round}))
            }
            _ => (400, json!({"error": format!("unknown verify op {op}")})),
        }
    }

    /// A memory call done (CON-226): a close of a running pipeline's todo moves it on; an abandon
    /// pauses it.
    pub(crate) fn plan_pipeline_seen(&self, root: &str, call: &memory::Call, writer: Option<&str>) {
        if let memory::Call::JournalAdd { entry } = call {
            return self.plan_verified(root, entry, writer);
        }
        let (id, abandoned, resolution) = match call {
            memory::Call::JournalClose { id, resolution } => (*id, false, resolution.clone()),
            memory::Call::More { more: harness_api::MemoryOp::JournalAbandon { id, resolution } } => (*id, true, resolution.clone()),
            _ => return,
        };
        let project = crate::project_dash::id_of_folder(&self.data_dir, root);
        let moved: Vec<(Pipeline, bool)> = {
            let mut all = self.plan_pipelines.lock().expect("plan pipelines");
            let mut moved = Vec::new();
            for p in all.iter_mut().filter(|p| p.state != State::Done) {
                if !p.tasks.iter().any(|t| t.todo == id && !t.done) || crate::project_dash::id_of_folder(&self.data_dir, &p.root) != project {
                    continue;
                }
                let was_running = p.state == State::Running;
                if abandoned {
                    if was_running {
                        p.state = State::Paused { why: format!("journal#{id} was abandoned: {resolution}") };
                    }
                } else {
                    if let Some(t) = p.tasks.iter_mut().find(|t| t.todo == id) {
                        t.done = true;
                    }
                    if p.current().is_none() {
                        p.state = State::Done;
                    }
                }
                moved.push((p.clone(), was_running));
            }
            if !moved.is_empty() {
                self.plan_save(&all);
            }
            moved
        };
        for (p, was_running) in moved {
            if abandoned {
                if was_running {
                    self.plan_tell(&p.session, &format!("The plan pipeline of flowchart #{} is paused: journal#{id} was abandoned ({resolution}). plan_pipeline_start resumes it.", p.map));
                }
                continue;
            }
            if let Some(task) = p.tasks.iter().find(|t| t.todo == id) {
                let _ = self.plan_memory(&p.root, json!({"op": "more", "more": {"op": "map_node_state", "map": p.map, "node": task.node, "state": "done"}}));
            }
            self.plan_light(&p);
            if !was_running {
                continue;
            }
            let Some(host) = self.conversations() else { continue };
            if p.state == State::Done {
                // Debug + Pipeline ends with the last task: the session is back in normal mode.
                host.pipeline_end(&p.session);
                let text = format!("The plan pipeline of flowchart #{} is done: all {} tasks are closed with their verification.", p.map, p.tasks.len());
                let _ = crate::telegram::send(self, &text, &[], Some(&p.session));
                if p.exit_at_end {
                    host.deliver_to(&p.session, LABEL, &format!("{} Write the user a short final report of what was done, with the journal ids. Your window closes once this turn ends (exit_at_end).", Self::plan_instruction(&p)));
                    if let Some(window) = host.open_windows().into_iter().find(|w| w.sessions.iter().any(|s| s.id == p.session)) {
                        host.exit_window(&window.id, "finish-work");
                    }
                } else {
                    host.notify(&p.session, LABEL, &text);
                }
            } else if p.current().zip(p.verifier.as_ref()).is_some_and(|(t, v)| t.todo == v.todo) {
                self.maybe_activate_verifier(&p.session, p.map);
            } else {
                host.deliver_to(&p.session, LABEL, &Self::plan_instruction(&p));
            }
        }
    }
}

impl Daemon {
    /// A verified entry added (CON-226 as amended, journal#2369): when it verifies the
    /// implementation of a running pipeline's current task, the harness closes that todo, which
    /// moves the pipeline on. A close refused (its evidence lacking) is told to the agent.
    fn plan_verified(&self, root: &str, entry: &harness_api::JournalEntry, writer: Option<&str>) {
        if !entry.flags.iter().any(|f| f == "verified") {
            return;
        }
        let Some(verified) = cited_after(&entry.body, "Verifies journal#") else { return };
        let project = crate::project_dash::id_of_folder(&self.data_dir, root);
        struct CurrentTask {
            session: String,
            todo: u64,
            verifier: Option<(u64, Option<String>, Option<String>)>,
        }
        let current: Vec<CurrentTask> = self
            .plan_pipelines
            .lock()
            .expect("plan pipelines")
            .iter()
            .filter(|p| p.state == State::Running && crate::project_dash::id_of_folder(&self.data_dir, &p.root) == project)
            .filter_map(|p| {
                p.current().map(|t| CurrentTask {
                    session: p.session.clone(),
                    todo: t.todo,
                    verifier: p.verifier.as_ref().map(|v| (v.todo, v.verifier_session.clone(), v.verifier_nick.clone())),
                })
            })
            .collect();
        if current.is_empty() {
            return;
        }
        // The todo the verified entry stands for: it, or the one its Implements or Fixes names.
        let body = self.plan_memory(root, json!({"op": "journal_get", "id": verified})).ok().and_then(|e| e["body"].as_str().map(str::to_string)).unwrap_or_default();
        let todo = cited_after(&body, "Implements journal#").or_else(|| cited_after(&body, "Fixes journal#")).unwrap_or(verified);
        for CurrentTask { session, todo: task, verifier: vg } in current.into_iter().filter(|ct| ct.todo == todo) {
            // Hard Trust Boundary (CON-244): Implementer cannot self-verify a Verifier Gate todo.
            if let Some((v_todo, v_sess, v_nick)) = vg
                && v_todo == task
                && v_sess.as_deref() != writer
            {
                if let Some(host) = self.conversations() {
                    let who = v_nick.as_deref().unwrap_or("the assigned Verifier subagent");
                    host.deliver_to(
                        &session,
                        VERIFY_LABEL,
                        &format!(
                            "Self-verification blocked (CON-244): journal#{task} is a Verifier Gate todo. Only {who} may approve and close it via `pipeline_verify_approve`."
                        ),
                    );
                }
                continue;
            }
            let resolution = format!("Closed by the plan pipeline: verified by journal#{verified}'s Verifies entry ({}).", entry.body.lines().next().unwrap_or_default().chars().take(200).collect::<String>());
            if let Err(why) = self.plan_memory(root, json!({"op": "journal_close", "id": task, "resolution": resolution}))
                && let Some(host) = self.conversations()
            {
                host.deliver_to(&session, LABEL, &format!("journal#{task} was not closed by its verification: {why}. Settle that; the next task comes when it closes."));
            }
        }
    }
}

/// The id written right after `marker` in `body`, as `Verifies journal#12` gives 12.
fn cited_after(body: &str, marker: &str) -> Option<u64> {
    let rest = &body[body.find(marker)? + marker.len()..];
    rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

fn tasks_of(p: &Pipeline) -> Vec<Value> {
    p.tasks.iter().map(|t| json!({"todo": t.todo, "node": t.node, "done": t.done})).collect()
}
