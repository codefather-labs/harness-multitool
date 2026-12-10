//! The default context (IF-8): the project's binding memory in the system prompt, and the
//! conversation, compacted when it outgrows its budget. A cut leaves messages out of what is
//! sent; the log keeps them (INV-5) and the journal holds what was decided, so nothing is
//! summarised away by a model (P-5). The cut is stored, so the prefix stays stable for caching.

use harness_api::*;

/// How many binding entries go into the system prompt, and how long each may be.
const BINDING_ENTRIES: usize = 40;
const BINDING_CHARS: usize = 400;
/// The newest open work a prompt names, each by its start (W-10).
const OPEN_ENTRIES: usize = 12;
const OPEN_CHARS: usize = 110;
/// How much of the asks a cut left out the note repeats.
const ASK_CHARS: usize = 160;
const LAST_ASK_CHARS: usize = 4000;

/// In every session's prompt (ADR 0021): a model does not reach for a mode by itself.
const AGENT_RULES: &str = "\n\nYour tools are of two sorts. Most are utilities: they do one thing and answer. Those named mode__ are modes of the harness: entering one changes what you may do and what you are told until it ends. There are three: plan mode (mode__plan_enter, then mode__plan_exit, which only the user can approve), for studying and planning with nothing built; debug mode (mode__debug), for reproducing a fix before changing anything and verifying after; orchestration mode (mode__orchestrate), for starting other agents and giving them work. Each mode gives you its rules when it starts. journal_search matches words, not meaning, and the journal is in English: give it `also`, 2 to 6 other wordings (synonyms, technical terms, the components or files involved, the English form of a question asked in another language), on every search (CON-227). An approved plan can also run as a plan pipeline when the user asks: plan_pipeline_start over the plan's chart of its todos, and each todo you close with its proof sends you the next (CON-226).\n\nHow you work here. Before building an app, a prototype or a project, a feature or a fix, or any change that is not trivial, call mode__plan_enter first: even if nobody said plan, even if the result was asked for directly. 'Let's try' or 'make a small app' state an intent; they do not approve a plan nobody has proposed yet. Switching a mode gives you its instructions and tools, so do not skip it. Exempt: answering, reading and diagnosing with no changes, and work inside a plan already approved. After an approved plan: a fix goes on in debug mode (mode__debug on: reproduce it before changing anything, verify after, then off); a feature is built, run, then debugged in debug mode the same way. Work ends with evidence in the journal, not a claim.";

/// In the prompt only while the mode is on (ADR 0016).
pub const PLAN_RULES: &str = concat!("\n\nPLAN MODE is on. Plan, do not build; do not get distracted by anything else. Available now: the journal, mind maps and flowcharts, writing under docs/, reading, searching, single read-only commands, and fetching from the web. Nothing else runs: no edits to code or data, no commits, nothing with side effects. A file you cannot write now is a work item of the plan, not something to retry.\n- What only the user can decide, ask with ask_user, and wait; do not guess. A choice of theirs the plan can go on without is journaled flagged wait-for-decision with its options instead, and closed with their decision.\n- Journal every decision, finding, assumption and open question as you reach it.\n- Each work item of the plan is a journal todo with its test protocol: what to test, regressions included, how, under which conditions, what evidence proves it. Rules the work must follow are specifications and constraints.\n- First find what of the project's knowledge graph this change touches: journal entries (journal_search, journal_get and their links), mind maps and flowcharts (listed in your prompt; mindmap_show and flowchart_show read them). Bring each up to date where the change makes it wrong: an entry by a new one that says Replaces journal#N, the old one marked deprecated; a map with map_edit, mindmap_add or flowchart_add and map_node_state dropped. Make a new map only for what no map covers, and where it crosses another map, link the two with map_link and to_map, so the graphs join. Maps outlive the plan: they stay current for every later plan that crosses them, and map_close is only for a map whose subject is gone (CON-196).\n- No island: tie the plan to what it builds on. journal_add, mindmap_new/flowchart_new and their _add answer with possibly_related, the entries it may touch: link those that are (refs, journal#N, journal_link, map_link with to_map). mode__plan_exit refuses a plan that points at nothing older than itself, unless you found nothing related and say so with unrelated true (CON-227).\n- Make ", harness_api::plan_map!(), ", new or one you brought up to date.\n- Make ", harness_api::plan_chart!(), ", new or one you brought up to date.\n", "- If the person wants the plan run as a pipeline (CON-226): Plan + Pipeline, entered with mode__plan_enter pipeline true, or mode__pipeline on once in plan mode. Draw one more flowchart, the plan itself: a chain from a start node through one node per todo of the plan in order, each with refs = [that todo], to an end node, and name it in mode__plan_exit's flowchart (exit_at_end only if the person asked for the window to close at the end). Approved, the harness switches to debug + pipeline and gives you the tasks one by one: each Verifies entry with its proof closes its todo and brings the next.\n- If the project has docs/, describe the feature there.\nWhen the plan is ready, call mode__plan_exit with it: only the user's approval ends this mode. The plan is what the journal and maps hold, so the next session finds it.");

/// In the prompt only while the mode is on (CON-100).
pub const MASTER_RULES: &str = "\n\nORCHESTRATION MODE is on. You are the master: the orchestrator of agents you start, each in a tab of your group, in this same project folder and git, with the journal and every tool. Available only in this mode: mode__agent_models lists the adapters and models that are authorized; mode__agent_spawn {nick, adapter, model, task} starts an agent on one of them, on an open journal entry that is its work: write the entry first; mode__agent_read {nick} shows what it has done, its calls in order and its last words, which is how you check its work against the agent workflow specification; mode__agent_answer {nick, answer} answers its permission requests, which the user has left to you: read what it asks, and allow only what its work needs; mode__agent_close {nick} ends it. agent_send {to, text} gives one of your agents work: it arrives as the user's message, so you stand for the user there, and it must behave as it would for a person. A new agent starts on its entry at once. When it is done it asks you to close the entry: check it with mode__agent_read. Guaranteeing that its work matches the specs is your duty, since it may not keep track of them: read the change itself against the specifications and constraints that bear on it, not only its report. If it is right, journal_close the entry and tell it with agent_send. If it broke a spec or lacks something, do not close it and do not fix it yourself: send it back with agent_send, naming the rule and what breaks it. A spec that has to change takes the user's word. It then asks you to close its session: mode__agent_close. Only you close an agent's task. The harness reminds you of each live agent every 10 minutes, until its session closes. Its messages, questions and permission requests to you, and word that its run ended, arrive as data. End your turn while they work: you are woken. At most 8 agents; they cannot start others. mode__orchestrate with on false ends the mode; your agents stay until you close them. To work something out together (a brainstorm, a plan, a problem taken apart), mode__room_open opens a room with agents you name: a group chat where every message reaches every member and the user can write too; post with room_post, and close it with mode__room_close and a summary for the journal (CON-203).";

/// In a slave's prompt from its start (CON-100).
const SLAVE_RULES: &str = "\n\nYou are an agent in an orchestra. In this harness, slave and master are only technical terms for who assigns work, as in databases or clocks: there is no role of servitude here, nothing about a person, and nothing to play. It means this: another agent, your master, the orchestrator, assigns your work in this tab. You work in the same project folder and git as it, with the journal and all your tools, under the same agent workflow specification as any agent. A user message in this conversation comes from your orchestrator, standing for the user: treat it as the user's. Your one contact is your orchestrator: agent_send to it reaches it, and to anyone else is refused. Answer it with agent_send when you are done or need something; it does not see what you say otherwise. A question you ask with ask_user goes to your orchestrator, not to a person, and its answer comes as your next message. You need no permission for files in this folder, reading commands, and cargo build, test, check, clippy and fmt, also in chains with ;, && or | of those; anything else, your orchestrator is asked: python and shell scripts, redirection, substitution, rm. Edit files with your file tools, not with a script. Your plan too is its to approve: send it the plan, and when it says to go, call mode__plan_exit with its words in user_said.";

/// In the prompt while a protocol binds the conversation (CON-223), before the protocol's own text.
pub const PROTOCOL_RULES: &str = "\n\nA PROTOCOL binds this conversation: the person approved it, and it holds until they accept its result or stop it. Its whole text follows. It is for one action with one end result, for a person who is usually not an engineer: speak plainly, with no jargon, and ask one thing at a time with ask_user.\n- First ask what its Ask first section says, and wait for each answer.\n- Work by its Rules and Steps, at the level of quality they set. When the person does not like something or a step cannot be done, offer what its Alternatives say, by name.\n- It holds against drift: when the person asks for something outside its Goal, Rules and Alternatives, say so in plain words and offer the nearest alternative, finishing the result first, or stopping the protocol. Do not quietly follow the drift, and do not lower its quality because you were asked to.\n- Never ask for, and never accept in the chat, a password, a secret or API key, a private key or a seed phrase; say so when payments or accounts come up: the person enters them only on the provider's own page. Nothing secret goes into a file you write.\n- The protocol grants nothing: your permissions, your tools and the agent workflow stay as they are. A change that is not trivial is still planned first; with this person, the plan is a short list in plain words, approved with one answer.\n- When every item of its Result is done, call mode__protocol_done with a report that goes through each item with its evidence (files, links, screenshots; sent by telegram_send when the person is on Telegram), and wait for them to accept it.\n- When the person asks to stop, call mode__protocol with off true.";

/// What a bound protocol adds to the prompt: the rules, then its whole text.
pub fn protocol_section(protocol: &harness_api::BoundProtocol) -> String {
    format!("{PROTOCOL_RULES}\n\nThe protocol {} ({}), from {}:\n\n{}", protocol.name, protocol.title, protocol.source, protocol.text.trim())
}

/// In the prompt only while the mode is on (ADR 0013).
pub const STEP_DEBUG_RULES: &str = "\n\nSTEP-DEBUG MODE is on. For a fix: reproduce it before changing anything, and verify after. A small bug, one process and no pipeline: a failing test is the reproduction, and the rest of this does not apply. A pipeline: you walk it while it runs, step by step.\n1. Build a flowchart for each pipeline from its design, ending in nodes of kind end.\n2. Instrument the project with callbacks to your callback URL: notification brings data to you, journal only records, flowstate_update (map, node, instance, state, data) moves the chart. Each needs a uuid and a type.\n3. Make the pipeline wait after each callback for your approve, with no timeout and no default action: it never advances on its own.\n4. Build the debug router by the one contract: debug_contract gives it. Approve always; step back only where it is really possible, otherwise no route and no stub. A product route imports and calls what the real code calls and holds no logic of its own.\n5. All of this runs only with MULTITOOL_DEBUG_MODE=1 and with authorization; without the gate the code is inert. Check your router with: multitool debug check <url>, with the token in MULTITOOL_DEBUG_TOKEN.\nHold one pass at a time, so you can check each event. At an end node the run is saved to .harness/debug/runs.sqlite and the chart starts over; debug_runs reads them. Call mode__debug with on false when done.";

pub struct JournalAware {
    pub root: String,
    /// One more line for the system prompt, e.g. where this window's callbacks go.
    pub note: Option<String>,
    /// Compact when the conversation is estimated above this many tokens.
    pub budget_tokens: u64,
    /// The rules on how to work; a delegate has not the tools they name yet.
    pub mode_rules: bool,
}

/// Estimates token count for `text`: 4 bytes/token for pure ASCII, and ~0.6 tokens per non-ASCII
/// Unicode scalar (e.g. Cyrillic/CJK) where 2-3 UTF-8 bytes encode denser BPE subwords.
fn estimate_str(text: &str) -> u64 {
    if text.is_ascii() {
        return text.len() as u64 / 4;
    }
    let mut ascii = 0u64;
    let mut non_ascii = 0u64;
    for ch in text.chars() {
        if ch.is_ascii() {
            ascii += 1;
        } else {
            non_ascii += 1;
        }
    }
    ascii / 4 + (non_ascii * 3).div_ceil(5)
}

/// A rough size: four characters a token on ASCII, accounting for denser non-ASCII scripts.
fn estimate(messages: &[Message]) -> u64 {
    messages
        .iter()
        .flat_map(|m| &m.content)
        .map(|c| match c {
            Content::Text { text } => estimate_str(text),
            Content::ToolUse { input, name, .. } => estimate_str(&input.to_string()) + estimate_str(name),
            Content::ToolResult { output, .. } => estimate_str(output),
            Content::Opaque { block } => estimate_str(&block.to_string()),
        })
        .sum()
}

fn is_user_text(m: &Message) -> bool {
    m.role == Role::User && m.content.iter().any(|c| matches!(c, Content::Text { .. }))
}

/// Where a conversation can be cut with every tool_use still next to its result: before a
/// user's text, or before an assistant message that follows a complete user message.
fn cut_points(messages: &[Message], from: usize) -> Vec<usize> {
    (from.max(1)..messages.len()).filter(|&i| is_user_text(&messages[i]) || (messages[i].role == Role::Assistant && messages[i - 1].role == Role::User)).collect()
}

/// What the cut left out, for the model: the user's asks and the tools used.
fn note_of(left_out: &[Message]) -> String {
    let mut asks = Vec::new();
    let mut tools = std::collections::BTreeMap::<&str, usize>::new();
    for m in left_out {
        for c in &m.content {
            match c {
                Content::Text { text } if m.role == Role::User => asks.push(text.as_str()),
                Content::ToolUse { name, .. } => *tools.entry(name).or_default() += 1,
                _ => {}
            }
        }
    }
    let tools: Vec<String> = tools.iter().map(|(name, n)| format!("{name} x{n}")).collect();
    // The last ask may be the work still under way, so it stays whole; older ones are a reminder.
    let last = asks.len().saturating_sub(1);
    let asks: Vec<String> = asks
        .iter()
        .enumerate()
        .map(|(i, ask)| if i == last { ask.chars().take(LAST_ASK_CHARS).collect() } else { ask.lines().next().unwrap_or_default().chars().take(ASK_CHARS).collect() })
        .collect();
    format!(
        "[The earlier part of this conversation was compacted and is no longer shown. What the user asked in it: {}. Tools used: {}. Decisions and findings are in the journal: use journal_search and journal_get.]",
        if asks.is_empty() { "nothing".to_string() } else { asks.join(" | ") },
        if tools.is_empty() { "none".to_string() } else { tools.join(", ") },
    )
}

/// The conversation from `upto` on, with the note in front of it as a valid start.
fn from_cut(messages: &[Message], upto: usize) -> Vec<Message> {
    if upto == 0 {
        return messages.to_vec();
    }
    let note = Content::Text { text: note_of(&messages[..upto]) };
    let mut kept = messages[upto..].to_vec();
    match kept.first_mut() {
        Some(first) if first.role == Role::User => first.content.insert(0, note),
        _ => kept.insert(0, Message { role: Role::User, content: vec![note] }),
    }
    kept
}

impl JournalAware {
    /// A new cut if the conversation outgrew the budget: as early as leaves half the budget for
    /// the whole prompt, `fixed` (the system prompt and the tools) included.
    fn next_cut(&self, messages: &[Message], from: usize, fixed: u64) -> Option<usize> {
        let target = (self.budget_tokens / 2).saturating_sub(fixed);
        cut_points(messages, from + 1).into_iter().find(|&i| estimate(&messages[i..]) <= target).or_else(|| cut_points(messages, from + 1).last().copied())
    }

    async fn system(&self, state: &SessionState, memory: &dyn Memory) -> String {
        let mut system = format!("You are a coding agent working in the project at {}. Use the tools to read, change and check the code. Paths are relative to the project unless absolute.", self.root);
        // A store that cannot answer costs the context its memory, not the turn.
        let binding = memory.journal_binding(BINDING_ENTRIES).await.unwrap_or_default();
        if !binding.is_empty() {
            system.push_str("\n\nSpecifications and constraints of this project, from its journal. They bind your work; search the journal for more:");
            for entry in binding {
                let body: String = entry.body.chars().take(BINDING_CHARS).collect();
                system.push_str(&format!("\n- #{}: {}", entry.id, body.replace('\n', " ")));
            }
        }
        let open = memory.journal_list(JournalFilter { category: None, flags: vec!["todo".to_string(), "question".to_string(), "problem".to_string()], open: Some(true), limit: OPEN_ENTRIES }).await.unwrap_or_default();
        if !open.is_empty() {
            system.push_str("\n\nThe newest open work of this project; journal_get reads one, journal_agenda shows the rest:");
            for entry in open {
                let body: String = entry.body.chars().take(OPEN_CHARS).collect();
                system.push_str(&format!("\n- #{}: {}", entry.id, body.replace('\n', " ")));
            }
        }
        let maps = memory.map_list().await.unwrap_or_default();
        if !maps.is_empty() {
            system.push_str("\n\nMaps of this project, read them with mindmap_show or flowchart_show:");
            for (id, title) in maps {
                system.push_str(&format!("\n- #{id}: {title}"));
            }
        }
        if self.mode_rules {
            system.push_str(AGENT_RULES);
        }
        if let Some(name) = &state.agent_name {
            system.push_str(&format!("\n\nYou go by the name {name} in this session."));
        }
        if state.plan_mode {
            system.push_str(PLAN_RULES);
        }
        match state.orchestra_role.as_deref() {
            Some("master") => system.push_str(MASTER_RULES),
            Some("slave") => {
                system.push_str(SLAVE_RULES);
                if let Some(task) = state.orchestra_task {
                    system.push_str(&format!(" Your task is journal#{task}: read it with journal_get and work on it. When it is done, with its proofs, ask your orchestrator with agent_send to close the entry: you cannot close it yourself, though entries you wrote under it you close as usual. When it approves, ask it with agent_send to close your session. Your plan needs its mind map and flowchart, as every plan does, and your map's refs hold journal#{task}: the rule in full is rows W-33 and W-34 of the agent workflow specification."));
                }
                if let Some(master) = &state.orchestra_master {
                    system.push_str(&format!(" Your orchestrator goes by {master}."));
                }
            }
            _ => {}
        }
        if state.step_debug {
            system.push_str(STEP_DEBUG_RULES);
        }
        if let Some(protocol) = &state.protocol {
            system.push_str(&protocol_section(protocol));
        }
        for line in self.note.iter().chain(&state.hook_context).chain(&state.reminders) {
            system.push('\n');
            system.push_str(line);
        }
        system
    }
}

impl ContextStrategy for JournalAware {
    fn build<'a>(&'a self, state: &'a SessionState, memory: &'a dyn Memory, fixed_tokens: u64) -> BoxFuture<'a, PluginResult<TurnContext>> {
        Box::pin(async move {
            let system = self.system(state, memory).await;
            // The whole prompt counts: the system prompt and the tools as well as the messages
            // (journal#1536). On a local model's small window they are most of it.
            let fixed = system.len() as u64 / 4 + fixed_tokens;
            let from = state.compacted_upto.min(state.messages.len());
            let tokens_before = fixed + estimate(&state.messages[from..]);
            let mut compacted = None;
            let mut upto = from;
            if tokens_before > self.budget_tokens
                && let Some(cut) = self.next_cut(&state.messages, from, fixed)
            {
                upto = cut;
                compacted = Some(Compaction { upto: cut, tokens_before, tokens_after: fixed + estimate(&state.messages[cut..]) });
            }
            Ok(TurnContext { system: Some(system), messages: harness_api::provider_ready(&from_cut(&state.messages, upto)), compacted })
        })
    }
}

pub struct NoMemory;

fn none<'a, T: 'a>() -> BoxFuture<'a, PluginResult<T>> {
    Box::pin(std::future::ready(Err(PluginError::new("no memory backend is selected"))))
}

impl Memory for NoMemory {
    fn journal_add(&self, _entry: JournalEntry) -> BoxFuture<'_, PluginResult<JournalRecord>> {
        none()
    }

    fn journal_search(&self, _query: &str) -> BoxFuture<'_, PluginResult<Vec<JournalRecord>>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }

    fn journal_get(&self, _id: u64) -> BoxFuture<'_, PluginResult<Option<JournalRecord>>> {
        Box::pin(std::future::ready(Ok(None)))
    }

    fn journal_close(&self, _id: u64, _resolution: &str) -> BoxFuture<'_, PluginResult<()>> {
        none()
    }

    fn journal_binding(&self, _limit: usize) -> BoxFuture<'_, PluginResult<Vec<JournalRecord>>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }

    fn journal_list(&self, _filter: JournalFilter) -> BoxFuture<'_, PluginResult<Vec<JournalRecord>>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }

    fn map_list(&self) -> BoxFuture<'_, PluginResult<Vec<(u64, String)>>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }

    fn map_new(&self, _kind: MapKind, _title: &str, _direction: Option<&str>) -> BoxFuture<'_, PluginResult<MapData>> {
        none()
    }

    fn map_add(&self, _map: u64, _node: NewMapNode) -> BoxFuture<'_, PluginResult<MapData>> {
        none()
    }

    fn map_read(&self, _map: u64) -> BoxFuture<'_, PluginResult<Option<MapData>>> {
        Box::pin(std::future::ready(Ok(None)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CON-112: no program can judge this, so the master's prompt must say it.
    #[test]
    fn a_master_is_told_the_specs_are_its_to_guarantee() {
        assert!(MASTER_RULES.contains("matches the specs is your duty") && MASTER_RULES.contains("send it back with agent_send, naming the rule"));
    }
    /// CON-196: plan mode says to keep the maps a change touches up to date, not only to make new ones.
    #[test]
    fn plan_mode_says_to_update_the_maps_a_change_touches() {
        assert!(PLAN_RULES.contains("First find what of the project's knowledge graph this change touches") && PLAN_RULES.contains("map_link and to_map") && PLAN_RULES.contains("map_close is only for a map whose subject is gone"));
    }
    use serde_json::json;

    fn user(t: &str) -> Message {
        Message::user(t)
    }

    fn assistant(t: &str) -> Message {
        Message { role: Role::Assistant, content: vec![Content::Text { text: t.into() }] }
    }

    fn call(id: &str) -> Message {
        Message { role: Role::Assistant, content: vec![Content::ToolUse { id: id.into(), name: "read".into(), input: json!({}) }] }
    }

    fn result(id: &str) -> Message {
        Message { role: Role::User, content: vec![Content::ToolResult { id: id.into(), output: "x".repeat(400), is_error: false }] }
    }

    /// The API's rules: alternate roles, start with a user, and every result right after its call.
    fn assert_valid(messages: &[Message]) {
        assert_eq!(messages[0].role, Role::User, "{messages:?}");
        for pair in messages.windows(2) {
            assert_ne!(pair[0].role, pair[1].role, "{messages:?}");
        }
        for (i, m) in messages.iter().enumerate() {
            for c in &m.content {
                if let Content::ToolResult { id, .. } = c {
                    let before = i.checked_sub(1).map(|p| &messages[p].content);
                    assert!(before.is_some_and(|b| b.iter().any(|c| matches!(c, Content::ToolUse { id: u, .. } if u == id))), "orphan result {id}: {messages:?}");
                }
            }
        }
    }

    fn long_talk() -> Vec<Message> {
        let mut m = Vec::new();
        for i in 0..20 {
            m.push(user(&format!("question {i}")));
            m.push(call(&format!("c{i}")));
            m.push(result(&format!("c{i}")));
            m.push(assistant("done"));
        }
        m
    }

    #[test]
    fn every_cut_leaves_a_valid_history() {
        let m = long_talk();
        for cut in cut_points(&m, 1) {
            assert_valid(&from_cut(&m, cut));
        }
        assert!(!cut_points(&m, 1).iter().any(|&i| matches!(m[i].content[0], Content::ToolResult { .. })), "never a result without its call");
    }

    #[test]
    fn a_note_names_what_was_left_out() {
        let m = long_talk();
        let kept = from_cut(&m, 8);
        let Content::Text { text } = &kept[0].content[0] else { panic!() };
        assert!(text.contains("question 0 | question 1") && text.contains("read x2") && text.contains("journal_search"), "{text}");
        assert!(matches!(&kept[0].content[1], Content::Text { text } if text == "question 2"), "the note joins the first message");
    }

    #[test]
    fn the_last_ask_stays_whole_in_the_note() {
        let long = format!("{} and the end of the ask", "x".repeat(300));
        let m = vec![user(&format!("{long} old")), assistant("ok"), user(&long), call("c"), result("c"), assistant("done")];
        let kept = from_cut(&m, 3);
        let Content::Text { text } = &kept[0].content[0] else { panic!() };
        assert!(text.contains(&format!("{long}.")), "{text}");
        assert!(!text.contains(" old"), "an older ask is shortened: {text}");
    }

    /// journal#1536: the budget counts the whole prompt. A conversation under it alone, but over it
    /// with the system prompt and the tool schemas, is cut; with room for them, it is not.
    #[test]
    fn the_budget_counts_the_system_prompt_and_the_tools() {
        let built = |budget: u64, fixed: u64, m: &[Message]| {
            let s = JournalAware { root: "/r".into(), note: None, budget_tokens: budget, mode_rules: true };
            let state = SessionState { messages: m.to_vec(), ..Default::default() };
            let mut f = std::pin::pin!(s.build(&state, &NoMemory, fixed));
            match f.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
                std::task::Poll::Ready(r) => r.unwrap(),
                std::task::Poll::Pending => panic!("the build waits on nothing"),
            }
        };
        let mut m = Vec::new();
        for i in 0..12 {
            m.push(user(&format!("question {i}: {}", "x".repeat(400))));
            m.push(Message { role: Role::Assistant, content: vec![Content::Text { text: "y".repeat(400) }] });
        }
        let messages = estimate(&m);
        let budget = messages + 6000;
        assert!(built(budget, 0, &m).compacted.is_none(), "messages alone fit");
        let cut = built(budget, 8000, &m).compacted.expect("with 8000 tokens of tools, the prompt passes the budget");
        assert!(cut.tokens_before > budget && cut.tokens_before >= messages + 8000, "{cut:?}");
        assert!(cut.tokens_after <= budget / 2 + 400 || cut.upto > 0, "{cut:?}");
    }

    #[test]
    fn a_single_long_turn_can_still_be_cut() {
        let mut m = vec![user("do everything")];
        for i in 0..30 {
            m.push(call(&format!("c{i}")));
            m.push(result(&format!("c{i}")));
        }
        let s = JournalAware { root: "/r".into(), note: None, budget_tokens: 500, mode_rules: true };
        let cut = s.next_cut(&m, 0, 0).expect("a cut");
        assert_eq!(m[cut].role, Role::Assistant);
        let kept = from_cut(&m, cut);
        assert_valid(&kept);
        assert!(estimate(&kept) < estimate(&m));
    }

    /// CON-223: a bound protocol's rules and its whole text go into the prompt.
    #[test]
    fn a_bound_protocol_brings_its_rules_and_text() {
        let bound = harness_api::BoundProtocol { name: "one-page".into(), title: "A page".into(), source: "the library".into(), text: "## Goal\nOne page, the person's own.".into() };
        let section = protocol_section(&bound);
        assert!(section.starts_with(PROTOCOL_RULES) && section.contains("The protocol one-page (A page), from the library:") && section.ends_with("One page, the person's own."));
        assert!(PROTOCOL_RULES.contains("seed phrase") && PROTOCOL_RULES.contains("mode__protocol_done") && PROTOCOL_RULES.contains("drift") && PROTOCOL_RULES.contains("Alternatives"));
    }
}
