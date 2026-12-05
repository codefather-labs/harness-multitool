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
                "Plan pipeline (CON-226), flowchart #{}: task {} of {total} is journal#{}. Read it with journal_get and work it as its test protocol says: implement, verify, and close it with journal_close, which needs its verified entry; the close sends you the next task. Work this task only. If it cannot be done, journal why and call plan_pipeline_stop with the reason. Never approve anything for the user.",
                p.map,
                k + 1,
                p.tasks[k].todo
            ),
            None => format!("Every task of the plan pipeline (flowchart #{}) is closed.", p.map),
        }
    }

    /// Told to the user: in the session's window, and on Telegram when it is set up.
    fn plan_tell(&self, session: &str, text: &str) {
        if let Some(host) = self.conversations() {
            host.notify(session, LABEL, text);
        }
        let _ = crate::telegram::send(self, text, &[], Some(session));
    }

    /// The agent's tools (CON-226): start (or resume), edit, stop, status.
    pub(crate) fn plan_pipeline_op(&self, op: &str, session: &str, root: &str, planning: bool, input: &Value) -> (u16, Value) {
        match op {
            "plan_pipeline_start" => {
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
                let chart = match self.plan_map(root, map) {
                    Ok(chart) => chart,
                    Err(why) => return (404, json!({"error": why})),
                };
                let (start, end, chain) = match plan_pipeline::chain(&chart) {
                    Ok(c) => c,
                    Err(why) => return (400, json!({"error": why})),
                };
                for (_, todo) in &chain {
                    let entry = self.plan_memory(root, json!({"op": "journal_get", "id": todo})).unwrap_or(Value::Null);
                    if entry["open"] != true {
                        return (400, json!({"error": format!("journal#{todo} is not an open todo: a plan pipeline runs the plan's open todos")}));
                    }
                }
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

fn tasks_of(p: &Pipeline) -> Vec<Value> {
    p.tasks.iter().map(|t| json!({"todo": t.todo, "node": t.node, "done": t.done})).collect()
}
