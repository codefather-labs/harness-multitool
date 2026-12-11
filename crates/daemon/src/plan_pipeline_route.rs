//! The plan pipeline's daemon side (CON-226, journal#2300, journal#2305): the agent's tools, and
//! what a close of one of its todos does.

use serde_json::{Value, json};

use crate::plan_pipeline::{self, Pipeline, State, Task};
use crate::{Daemon, WindowEvent, memory};

const LABEL: &str = "pipeline:plan";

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
            Some(task) => (task.node, format!("journal#{}", task.todo)),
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
                let p = Pipeline {
                    session: session.to_string(),
                    root: root.to_string(),
                    map,
                    start,
                    end,
                    tasks: chain.into_iter().map(|(node, todo)| Task { node, todo, done: false }).collect(),
                    exit_at_end: exit_at_end.unwrap_or(false),
                    state: State::Running,
                };
                {
                    let mut all = self.plan_pipelines.lock().expect("plan pipelines");
                    all.retain(|o| !(o.session == session && o.map == map));
                    all.push(p.clone());
                    self.plan_save(&all);
                }
                self.plan_light(&p);
                if by_harness && let Some(host) = self.conversations() {
                    host.deliver_to(session, LABEL, &Self::plan_instruction(&p));
                }
                (200, json!({"started": map, "tasks": tasks_of(&p), "exit_at_end": p.exit_at_end, "next": Self::plan_instruction(&p)}))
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
                let all = self.plan_pipelines.lock().expect("plan pipelines");
                let mine: Vec<Value> = all.iter().filter(|p| p.session == session).map(|p| json!({"flowchart": p.map, "tasks": tasks_of(p), "exit_at_end": p.exit_at_end, "state": p.state, "current": p.current().map(|t| t.todo)})).collect();
                (200, json!({"pipelines": mine}))
            }
        }
    }

    /// A memory call done (CON-226): a close of a running pipeline's todo moves it on; an abandon
    /// pauses it.
    pub(crate) fn plan_pipeline_seen(&self, root: &str, call: &memory::Call) {
        if let memory::Call::JournalAdd { entry } = call {
            return self.plan_verified(root, entry);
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
    fn plan_verified(&self, root: &str, entry: &harness_api::JournalEntry) {
        if !entry.flags.iter().any(|f| f == "verified") {
            return;
        }
        let Some(verified) = cited_after(&entry.body, "Verifies journal#") else { return };
        let project = crate::project_dash::id_of_folder(&self.data_dir, root);
        let current: Vec<(String, u64)> = self
            .plan_pipelines
            .lock()
            .expect("plan pipelines")
            .iter()
            .filter(|p| p.state == State::Running && crate::project_dash::id_of_folder(&self.data_dir, &p.root) == project)
            .filter_map(|p| p.current().map(|t| (p.session.clone(), t.todo)))
            .collect();
        if current.is_empty() {
            return;
        }
        // The todo the verified entry stands for: it, or the one its Implements or Fixes names.
        let body = self.plan_memory(root, json!({"op": "journal_get", "id": verified})).ok().and_then(|e| e["body"].as_str().map(str::to_string)).unwrap_or_default();
        let todo = cited_after(&body, "Implements journal#").or_else(|| cited_after(&body, "Fixes journal#")).unwrap_or(verified);
        for (session, task) in current.into_iter().filter(|(_, task)| *task == todo) {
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
