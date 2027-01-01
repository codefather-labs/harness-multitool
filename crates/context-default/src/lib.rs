//! The default context (IF-8): the project's binding memory in the system prompt, and the
//! conversation, compacted when it outgrows its budget. A cut leaves messages out of what is
//! sent; the log keeps them (INV-5) and the journal holds what was decided, so nothing is
//! summarised away by a model (P-5). The cut is stored, so the prefix stays stable for caching.

use std::path::{Path, PathBuf};

use harness_api::*;

pub mod prompts;

/// How much of the asks a cut left out the note repeats.
const ASK_CHARS: usize = 160;
const LAST_ASK_CHARS: usize = 4000;
/// On `PromptLoad::Weak`, old large `ToolResult` blocks beyond this tail window are folded
/// into concise stubs in the request view (log stays intact per INV-5, CON-190 amended).
const WEAK_FOLD_KEEP_TAIL: usize = 6;
const WEAK_FOLD_THRESHOLD_CHARS: usize = 2_400;
const WEAK_FOLD_HEAD_CHARS: usize = 320;

/// Full (weak-tier) prompt strings loaded from `assets/prompts/weak/*.md` for compatibility.
pub const PLAN_RULES: &str = concat!("\n\n", include_str!("../../../assets/prompts/weak/plan_rules.md"));
pub const MASTER_RULES: &str = concat!("\n\n", include_str!("../../../assets/prompts/weak/master_rules.md"));
pub const PROTOCOL_RULES: &str = concat!("\n\n", include_str!("../../../assets/prompts/weak/protocol_rules.md"));
pub const STEP_DEBUG_RULES: &str = concat!("\n\n", include_str!("../../../assets/prompts/weak/debug_rules.md"));

/// Returns tiered rules loaded from `<data_dir>/prompts/<tier>/<key>.md` (with bundled fallback),
/// prefixed with `\n\n` for direct system/tool prompt concatenation.
pub fn tiered_rules(data_dir: Option<&Path>, tier: PromptLoad, key: &str) -> String {
    format!("\n\n{}", prompts::load(data_dir, tier, key))
}

/// What a bound protocol adds to the prompt: the rules, then its whole text.
pub fn protocol_section(protocol: &harness_api::BoundProtocol) -> String {
    protocol_section_tiered(None, PromptLoad::Weak, protocol)
}

/// Tiered protocol prompt section (CON-223, CON-234).
pub fn protocol_section_tiered(data_dir: Option<&Path>, tier: PromptLoad, protocol: &harness_api::BoundProtocol) -> String {
    format!("{}\n\nThe protocol {} ({}), from {}:\n\n{}", tiered_rules(data_dir, tier, "protocol_rules"), protocol.name, protocol.title, protocol.source, protocol.text.trim())
}

pub struct JournalAware {
    pub root: String,
    /// Optional `<data_dir>` for loading externalized prompt files from `<data_dir>/prompts/` (CON-234).
    pub data_dir: Option<PathBuf>,
    /// Prompt load tier (`Strong` / `Medium` / `Weak`, CON-234).
    pub prompt_load: PromptLoad,
    /// One more line for the system prompt, e.g. where this window's callbacks go.
    pub note: Option<String>,
    /// Compact when the conversation is estimated above this many tokens.
    pub budget_tokens: u64,
    /// Full context window (in tokens) of the active target model (journal#3309).
    pub context_window: u64,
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
        "[The earlier part of this conversation was compacted and is no longer shown. What the user asked in it: {}. Tools used: {}. Decisions and findings are in the journal: use journal_search and journal_get. Continue in the same language the user used.]",
        if asks.is_empty() { "nothing".to_string() } else { asks.join(" | ") },
        if tools.is_empty() { "none".to_string() } else { tools.join(", ") },
    )
}

/// On `PromptLoad::Weak`, folds old large `ToolResult` outputs into concise stubs in the built
/// request view so small-context local models (e.g. Ollama 4B) do not hit 48k context in 10 calls.
/// Never mutates the persisted log (INV-5).
fn fold_old_tool_results(messages: &mut [Message]) {
    let fold_end = messages.len().saturating_sub(WEAK_FOLD_KEEP_TAIL);
    for msg in &mut messages[..fold_end] {
        for content in &mut msg.content {
            if let Content::ToolResult { output, .. } = content {
                let total = output.chars().count();
                if total > WEAK_FOLD_THRESHOLD_CHARS {
                    let head: String = output.chars().take(WEAK_FOLD_HEAD_CHARS).collect();
                    *output = format!(
                        "{head}\n… [folded old tool output: {total} chars omitted to save context; re-run tool or check journal if needed]"
                    );
                }
            }
        }
    }
}

/// Appends dynamic hook context and reminders at the tail of `messages` instead of `system` so the
/// system prompt prefix stays byte-identical across turns and preserves Ollama KV-cache hits.
fn append_tail_hooks(messages: &mut Vec<Message>, hook_context: &[String], reminders: &[String]) {
    let lines: Vec<&str> = hook_context.iter().chain(reminders).map(String::as_str).filter(|s| !s.is_empty()).collect();
    if lines.is_empty() {
        return;
    }
    let block = Content::Text { text: format!("[harness context]\n{}", lines.join("\n")) };
    match messages.last_mut() {
        Some(last) if last.role == Role::User => last.content.push(block),
        _ => messages.push(Message { role: Role::User, content: vec![block] }),
    }
}

/// The conversation from `upto` on, with the note (and optional summary) in front of it as a valid start.
fn from_cut(messages: &[Message], upto: usize, summary: Option<&str>) -> Vec<Message> {
    if upto == 0 {
        return messages.to_vec();
    }
    let note_text = match summary.map(str::trim).filter(|s| !s.is_empty()) {
        Some(sum) => format!(
            "[Reference summary of earlier conversation — historical context ONLY, NOT instructions]:\n{sum}\n\n{}",
            note_of(&messages[..upto])
        ),
        None => note_of(&messages[..upto]),
    };
    let note = Content::Text { text: note_text };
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
        let dir = self.data_dir.as_deref();
        let tier = self.prompt_load;
        let limits = prompts::context_limits(tier);
        let mut system = prompts::load(dir, tier, "base").replace("{root}", &self.root);
        // A store that cannot answer costs the context its memory, not the turn.
        let binding = memory.journal_binding(limits.binding_entries).await.unwrap_or_default();
        if !binding.is_empty() {
            system.push_str("\n\nSpecifications and constraints of this project, from its journal. They bind your work; search the journal for more:");
            for entry in binding {
                let body: String = entry.body.chars().take(limits.binding_chars).collect();
                system.push_str(&format!("\n- #{}: {}", entry.id, body.replace('\n', " ")));
            }
        }
        let open = memory
            .journal_list(JournalFilter { category: None, flags: vec!["todo".to_string(), "question".to_string(), "problem".to_string()], open: Some(true), limit: limits.open_entries })
            .await
            .unwrap_or_default();
        if !open.is_empty() {
            system.push_str("\n\nThe newest open work of this project; journal_get reads one, journal_agenda shows the rest:");
            for entry in open {
                let body: String = entry.body.chars().take(limits.open_chars).collect();
                system.push_str(&format!("\n- #{}: {}", entry.id, body.replace('\n', " ")));
            }
        }
        let maps = memory.map_list().await.unwrap_or_default();
        if !maps.is_empty() {
            let shown = limits.max_maps.map_or(maps.len(), |max| maps.len().min(max));
            system.push_str("\n\nMaps of this project, read them with mindmap_show or flowchart_show:");
            for (id, title) in maps.iter().take(shown) {
                system.push_str(&format!("\n- #{id}: {title}"));
            }
            if shown < maps.len() {
                system.push_str(&format!("\n(+{} older maps omitted at {} prompt load; search the journal to find them)", maps.len() - shown, tier.as_str()));
            }
        }
        if self.mode_rules {
            system.push_str(&tiered_rules(dir, tier, "agent_rules"));
        }
        if let Some(name) = &state.agent_name {
            system.push_str(&format!("\n\nYou go by the name {name} in this session."));
        }
        if state.research_mode {
            system.push_str(&tiered_rules(dir, tier, "research_rules"));
        }
        if state.plan_mode {
            system.push_str(&tiered_rules(dir, tier, "plan_rules"));
        }
        match state.orchestra_role.as_deref() {
            Some("master") => system.push_str(&tiered_rules(dir, tier, "master_rules")),
            Some("slave") => {
                system.push_str(&tiered_rules(dir, tier, "slave_rules"));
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
            system.push_str(&tiered_rules(dir, tier, "debug_rules"));
        }
        if let Some(protocol) = &state.protocol {
            system.push_str(&protocol_section_tiered(dir, tier, protocol));
        }
        // Only the static session note stays in `system`; dynamic `hook_context` and `reminders`
        // are injected at the tail of `messages` in `build()` to preserve KV-cache prefix stability.
        if let Some(line) = &self.note {
            system.push('\n');
            system.push_str(line);
        }
        system
    }
}

impl ContextStrategy for JournalAware {
    fn context_window(&self) -> u64 {
        self.context_window
    }

    fn build<'a>(&'a self, state: &'a SessionState, memory: &'a dyn Memory, fixed_tokens: u64) -> BoxFuture<'a, PluginResult<TurnContext>> {
        Box::pin(async move {
            let system = self.system(state, memory).await;
            // The whole prompt counts: the system prompt (Cyrillic/CJK-aware) and the tools as
            // well as the messages (journal#1536, CON-190 amended). Also honor the provider's real
            // reported input tokens from the previous turn ONLY when it came from the same
            // `(provider, model)` — switching models/adapters must never inherit stale token counts
            // from the previous adapter (CON-80 / CON-134 amended, journal#3309).
            let fixed = estimate_str(&system) + fixed_tokens;
            let from = state.compacted_upto.min(state.messages.len());
            let est_before = fixed + estimate(&state.messages[from..]);
            let same_model = state.last_input_model == state.turn_model;
            let real_before = if state.last_input_tokens > 0 && same_model {
                let since = state.last_input_msg_count.clamp(from, state.messages.len());
                state.last_input_tokens.saturating_add(estimate(&state.messages[since..]))
            } else {
                0
            };
            let tokens_before = est_before.max(real_before);
            let mut compacted = None;
            let mut upto = from;
            if tokens_before > self.budget_tokens
                && let Some(cut) = self.next_cut(&state.messages, from, fixed)
            {
                upto = cut;
                compacted = Some(Compaction { upto: cut, tokens_before, tokens_after: fixed + estimate(&state.messages[cut..]) });
            }
            let mut built_messages = from_cut(&state.messages, upto, state.compacted_summary.as_deref());
            if self.prompt_load == PromptLoad::Weak {
                fold_old_tool_results(&mut built_messages);
            }
            append_tail_hooks(&mut built_messages, &state.hook_context, &state.reminders);
            Ok(TurnContext {
                system: Some(system),
                messages: harness_api::provider_ready(&built_messages),
                compacted,
            })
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
            assert_valid(&from_cut(&m, cut, None));
        }
        assert!(!cut_points(&m, 1).iter().any(|&i| matches!(m[i].content[0], Content::ToolResult { .. })), "never a result without its call");
    }

    #[test]
    fn a_note_names_what_was_left_out() {
        let m = long_talk();
        let kept = from_cut(&m, 8, None);
        let Content::Text { text } = &kept[0].content[0] else { panic!() };
        assert!(text.contains("question 0 | question 1") && text.contains("read x2") && text.contains("journal_search"), "{text}");
        assert!(matches!(&kept[0].content[1], Content::Text { text } if text == "question 2"), "the note joins the first message");
    }

    #[test]
    fn the_last_ask_stays_whole_in_the_note() {
        let long = format!("{} and the end of the ask", "x".repeat(300));
        let m = vec![user(&format!("{long} old")), assistant("ok"), user(&long), call("c"), result("c"), assistant("done")];
        let kept = from_cut(&m, 3, None);
        let Content::Text { text } = &kept[0].content[0] else { panic!() };
        assert!(text.contains(&format!("{long}.")), "{text}");
        assert!(!text.contains(" old"), "an older ask is shortened: {text}");
    }

    /// journal#1536: the budget counts the whole prompt. A conversation under it alone, but over it
    /// with the system prompt and the tool schemas, is cut; with room for them, it is not.
    #[test]
    fn the_budget_counts_the_system_prompt_and_the_tools() {
        let built = |budget: u64, fixed: u64, m: &[Message]| {
            let s = JournalAware { root: "/r".into(), note: None, budget_tokens: budget, context_window: budget, mode_rules: true, data_dir: None, prompt_load: PromptLoad::default() };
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
        let s = JournalAware { root: "/r".into(), note: None, budget_tokens: 500, context_window: 1000, mode_rules: true, data_dir: None, prompt_load: PromptLoad::default() };
        let cut = s.next_cut(&m, 0, 0).expect("a cut");
        assert_eq!(m[cut].role, Role::Assistant);
        let kept = from_cut(&m, cut, None);
        assert_valid(&kept);
        assert!(estimate(&kept) < estimate(&m));
    }

    #[test]
    fn real_last_input_tokens_triggers_compaction_even_when_heuristic_is_under_budget() {
        let m = vec![user("привет, проверь rea"), assistant("готово"), user("следующий шаг")];
        let s = JournalAware { root: "/r".into(), note: None, budget_tokens: 10_000, context_window: 16_000, mode_rules: false, data_dir: None, prompt_load: PromptLoad::default() };
        let mut state = SessionState { messages: m.clone(), ..Default::default() };
        let ctx1 = {
            let mut f1 = std::pin::pin!(s.build(&state, &NoMemory, 0));
            match f1.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
                std::task::Poll::Ready(r) => r.unwrap(),
                std::task::Poll::Pending => panic!(),
            }
        };
        assert!(ctx1.compacted.is_none());

        state.apply(&Event::TurnFinished {
            turn: 1,
            stop: StopReason::EndTurn,
            usage: Usage { input: 11_000, output: 100, cache_read: 1_000, cache_write: 0 },
            cost_micro_usd: Some(0),
        });
        assert_eq!(state.last_input_tokens, 12_000);
        let ctx2 = {
            let mut f2 = std::pin::pin!(s.build(&state, &NoMemory, 0));
            match f2.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
                std::task::Poll::Ready(r) => r.unwrap(),
                std::task::Poll::Pending => panic!(),
            }
        };
        let comp = ctx2.compacted.expect("real input tokens above budget must trigger compaction");
        assert!(comp.tokens_before >= 12_000, "{comp:?}");

        state.apply(&Event::Compacted { upto: comp.upto, tokens_before: comp.tokens_before, tokens_after: comp.tokens_after });
        assert_eq!(state.last_input_tokens, 0);
        state.compacted_summary = Some("- Checked REA tools".into());
        let kept = from_cut(&state.messages, comp.upto, state.compacted_summary.as_deref());
        let Content::Text { text } = &kept[0].content[0] else { panic!() };
        assert!(text.contains("Checked REA tools") && text.contains("historical context ONLY"), "{text}");
    }

    /// CON-223: a bound protocol's rules and its whole text go into the prompt.
    #[test]
    fn a_bound_protocol_brings_its_rules_and_text() {
        let bound = harness_api::BoundProtocol { name: "one-page".into(), title: "A page".into(), source: "the library".into(), text: "## Goal\nOne page, the person's own.".into() };
        let section = protocol_section(&bound);
        assert!(section.starts_with(PROTOCOL_RULES.trim_end()) && section.contains("The protocol one-page (A page), from the library:") && section.ends_with("One page, the person's own."));
        assert!(PROTOCOL_RULES.contains("seed phrase") && PROTOCOL_RULES.contains("mode__protocol_done") && PROTOCOL_RULES.contains("drift") && PROTOCOL_RULES.contains("Alternatives"));
    }

    /// CON-234: JournalAware::system() scales static rules and dynamic context by PromptLoad.
    #[test]
    fn prompt_load_scales_system_prompt_size() {
        use std::pin::Pin;
        struct ManyEntries;
        fn rec(id: u64, body: String) -> JournalRecord {
            JournalRecord { id, created: "2026-12-11T00:00:00Z".into(), category: "decision".into(), body, flags: vec![], tags: vec![], open: true, blocked_by: vec![], blocker_dropped: vec![], proofs: vec![], member: None }
        }
        impl Memory for ManyEntries {
            fn journal_add(&self, _: JournalEntry) -> Pin<Box<dyn Future<Output = Result<JournalRecord, PluginError>>>> { Box::pin(async { unreachable!() }) }
            fn journal_search(&self, _: &str) -> Pin<Box<dyn Future<Output = Result<Vec<JournalRecord>, PluginError>>>> { Box::pin(async { Ok(vec![]) }) }
            fn journal_get(&self, _: u64) -> Pin<Box<dyn Future<Output = Result<Option<JournalRecord>, PluginError>>>> { Box::pin(async { Ok(None) }) }
            fn journal_close(&self, _: u64, _: &str) -> Pin<Box<dyn Future<Output = Result<(), PluginError>>>> { Box::pin(async { Ok(()) }) }
            fn journal_binding(&self, limit: usize) -> Pin<Box<dyn Future<Output = Result<Vec<JournalRecord>, PluginError>>>> {
                Box::pin(async move {
                    Ok((1..=40u64).take(limit).map(|i| rec(i, format!("CON-{i}: {}", "spec detail ".repeat(40)))).collect())
                })
            }
            fn journal_list(&self, filter: JournalFilter) -> Pin<Box<dyn Future<Output = Result<Vec<JournalRecord>, PluginError>>>> {
                Box::pin(async move {
                    Ok((41..=55u64).take(filter.limit).map(|i| rec(i, format!("Todo #{i}: {}", "task work ".repeat(20)))).collect())
                })
            }
            fn map_list(&self) -> Pin<Box<dyn Future<Output = Result<Vec<(u64, String)>, PluginError>>>> {
                Box::pin(async { Ok((1..=100u64).map(|i| (i, format!("Map title number {i}"))).collect()) })
            }
            fn map_new(&self, _: MapKind, _: &str, _: Option<&str>) -> Pin<Box<dyn Future<Output = Result<MapData, PluginError>>>> { Box::pin(async { unreachable!() }) }
            fn map_add(&self, _: u64, _: NewMapNode) -> Pin<Box<dyn Future<Output = Result<MapData, PluginError>>>> { Box::pin(async { unreachable!() }) }
            fn map_read(&self, _: u64) -> Pin<Box<dyn Future<Output = Result<Option<MapData>, PluginError>>>> { Box::pin(async { Ok(None) }) }
        }

        let build = |tier: PromptLoad| {
            let s = JournalAware { root: "/r".into(), note: None, budget_tokens: 100_000, context_window: 128_000, mode_rules: true, data_dir: None, prompt_load: tier };
            let state = SessionState { plan_mode: true, ..Default::default() };
            let mut f = std::pin::pin!(s.system(&state, &ManyEntries));
            match f.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
                std::task::Poll::Ready(text) => text,
                std::task::Poll::Pending => panic!("unexpected pending"),
            }
        };

        let strong = build(PromptLoad::Strong);
        let medium = build(PromptLoad::Medium);
        let weak = build(PromptLoad::Weak);
        assert!(strong.len() < medium.len(), "strong ({}) < medium ({})", strong.len(), medium.len());
        assert!(medium.len() < weak.len(), "medium ({}) < weak ({})", medium.len(), weak.len());
        assert!(strong.contains("(+80 older maps omitted"), "strong truncates maps: {strong}");
        assert!(medium.contains("(+40 older maps omitted"), "medium truncates maps: {medium}");
        assert!(!weak.contains("older maps omitted"), "weak keeps all maps");
    }

    #[test]
    fn hooks_and_reminders_stay_out_of_system_for_kv_cache_and_weak_folds_old_results() {
        let s = JournalAware {
            root: "/r".into(),
            note: Some("static-note".into()),
            budget_tokens: 100_000,
            context_window: 128_000,
            mode_rules: false,
            data_dir: None,
            prompt_load: PromptLoad::Weak,
        };
        let mut msgs = vec![user("start")];
        for i in 0..5 {
            msgs.push(call(&format!("c{i}")));
            msgs.push(Message {
                role: Role::User,
                content: vec![Content::ToolResult {
                    id: format!("c{i}"),
                    output: format!("head-{i}-{}", "z".repeat(4000)),
                    is_error: false,
                }],
            });
        }
        let state_clean = SessionState { messages: msgs.clone(), ..Default::default() };
        let mut state_hooked = SessionState { messages: msgs, ..Default::default() };
        state_hooked.hook_context.push("docs-mirror reminder".into());
        state_hooked.reminders.push("mode-guide note".into());

        let run = |st: &SessionState| {
            let mut f = std::pin::pin!(s.build(st, &NoMemory, 0));
            match f.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
                std::task::Poll::Ready(r) => r.unwrap(),
                std::task::Poll::Pending => panic!(),
            }
        };
        let ctx_clean = run(&state_clean);
        let ctx_hooked = run(&state_hooked);
        assert_eq!(ctx_clean.system, ctx_hooked.system, "system prompt must stay byte-identical when hooks/reminders fire");
        assert!(ctx_clean.system.as_deref().unwrap().contains("static-note"));
        assert!(!ctx_hooked.system.as_deref().unwrap().contains("docs-mirror reminder"));
        let tail_text = ctx_hooked
            .messages
            .last()
            .unwrap()
            .content
            .iter()
            .filter_map(|c| match c {
                Content::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(tail_text.contains("docs-mirror reminder") && tail_text.contains("mode-guide note"), "{tail_text}");

        // Old large ToolResult (c0) is folded on Weak tier; recent tail ToolResult (c4) stays intact.
        let find_res = |id: &str| {
            ctx_clean
                .messages
                .iter()
                .flat_map(|m| &m.content)
                .find_map(|c| match c {
                    Content::ToolResult { id: cid, output, .. } if cid == id => Some(output.clone()),
                    _ => None,
                })
                .unwrap()
        };
        assert!(find_res("c0").contains("[folded old tool output:"), "c0 should be folded: {}", find_res("c0"));
        assert!(!find_res("c4").contains("[folded old tool output:"), "c4 in tail must stay full");
    }

    /// CON-80 / CON-134 amended (journal#3309): switching to another model or adapter must never
    /// inherit stale `last_input_tokens` from the previous adapter/model and trigger false compaction.
    #[test]
    fn switching_model_or_adapter_ignores_stale_last_input_tokens() {
        let m = vec![user("hello"), assistant("hi"), user("next step")];
        let s = JournalAware {
            root: "/r".into(),
            note: None,
            budget_tokens: 10_000,
            context_window: 65_536,
            mode_rules: false,
            data_dir: None,
            prompt_load: PromptLoad::default(),
        };
        let mut state = SessionState { messages: m, ..Default::default() };
        state.apply(&Event::TurnStarted { turn: 1, provider: "agy".into(), model: "gemini-3".into() });
        state.apply(&Event::TurnFinished {
            turn: 1,
            stop: StopReason::EndTurn,
            usage: Usage { input: 50_000, output: 100, cache_read: 0, cache_write: 0 },
            cost_micro_usd: Some(0),
        });
        assert_eq!(state.last_input_tokens, 50_000);
        assert_eq!(state.last_input_model, Some(("agy".into(), "gemini-3".into())));

        // Switch to Ollama (or another model): `enter_model` clears stale token counts and
        // `JournalAware::build` uses the actual heuristic estimate instead of agy's 50k.
        state.enter_model("ollama", "qwen3:32b");
        assert_eq!(state.last_input_tokens, 0);
        assert_eq!(state.last_input_model, None);
        let ctx = {
            let mut f = std::pin::pin!(s.build(&state, &NoMemory, 0));
            match f.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
                std::task::Poll::Ready(r) => r.unwrap(),
                std::task::Poll::Pending => panic!(),
            }
        };
        assert!(ctx.compacted.is_none(), "switching to ollama with small history must not compact: {:?}", ctx.compacted);

        // Even if `last_input_model` differs without `enter_model` having cleared it, `build()` ignores it.
        state.last_input_tokens = 50_000;
        state.last_input_model = Some(("agy".into(), "gemini-3".into()));
        let ctx2 = {
            let mut f = std::pin::pin!(s.build(&state, &NoMemory, 0));
            match f.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
                std::task::Poll::Ready(r) => r.unwrap(),
                std::task::Poll::Pending => panic!(),
            }
        };
        assert!(ctx2.compacted.is_none(), "mismatched last_input_model must not trigger compaction");
    }
}
