//! Plan mode (ADR 0016): what may run while the agent plans. The engine refuses the rest before
//! hooks and policy, so no approval or remembered answer gets past it.

use std::cell::Cell;

use harness_api::event::HookOutcome;
use harness_api::{BoxFuture, Capability, Hook, HookPoint, ToolCall};

pub const ENTER_TOOL: &str = "mode__plan_enter";
pub const EXIT_TOOL: &str = "mode__plan_exit";
pub const RESEARCH_ENTER_TOOL: &str = "mode__research_enter";
pub const RESEARCH_EXIT_TOOL: &str = "mode__research_exit";

/// Commands that only read, when they stand alone with no operators.
const READ_ONLY: [&str; 29] = [
    "ls", "cat", "head", "tail", "wc", "grep", "rg", "pwd", "stat", "du", "df",
    "file", "strings", "nm", "readelf", "objdump", "dumpbin", "which",
    // Windows cmd.exe read-only inspection commands
    "dir", "type", "where", "findstr", "tree", "more", "ver", "whoami", "hostname", "fc", "comp",
];
const READ_ONLY_GIT: [&str; 5] = ["status", "log", "diff", "show", "blame"];
/// Options of those commands that write a file or run a program.
const REFUSED_OPTIONS: [&str; 3] = ["--output", "--pre", "--ext-diff"];
/// Anything that could chain, redirect or substitute.
const SHELL_OPERATORS: [char; 11] = [';', '&', '|', '<', '>', '$', '`', '\n', '\r', '(', ')'];

/// Stderr-only redirections that never write to a file (`2>&1`, `2>/dev/null`, `2>nul`).
fn is_safe_stderr_redirect(token: &str) -> bool {
    token == "2>&1" || token == "2>/dev/null" || token.eq_ignore_ascii_case("2>nul")
}

/// One known read-only command. Unknown means no: the list fails closed.
pub fn read_only_command(command: &str) -> bool {
    if command.contains(['\n', '\r']) {
        return false;
    }
    let words: Vec<&str> = command
        .split_whitespace()
        .filter(|w| !is_safe_stderr_redirect(w))
        .collect();
    if words.is_empty() || words.iter().any(|w| w.contains(SHELL_OPERATORS)) {
        return false;
    }
    let first = words[0].to_ascii_lowercase();
    let program = first.strip_suffix(".exe").unwrap_or(&first);
    let known = match program {
        "git" => words.get(1).is_some_and(|sub| READ_ONLY_GIT.contains(sub)),
        _ => READ_ONLY.contains(&program),
    };
    known && !words.iter().any(|w| REFUSED_OPTIONS.iter().any(|o| w.starts_with(o)))
}

/// Why research mode refuses this, if it does (CON-256).
/// Research Pipeline is strictly read-only: NO file writes (not even docs/) and NO mutating shell
/// commands. Only reading, searching, web/docs inspection, memory/maps, and `ask_user` are allowed.
pub fn research_refusal(capabilities: &[Capability]) -> Option<String> {
    capabilities.iter().find_map(|c| match c {
        Capability::ReadPath(_) | Capability::Host(_) | Capability::Memory => None,
        Capability::WritePath(path) => Some(format!(
            "research pipeline: STRICT RESEARCH-ONLY mode — no file writes or code implementation allowed ({path}). Record findings with journal_add (auto-tagged `research`) and mindmap/flowchart, then call mode__research_exit."
        )),
        Capability::Command(command) if read_only_command(command) => None,
        Capability::Command(command) => Some(format!(
            "research pipeline: STRICT RESEARCH-ONLY mode — only single read-only commands may run, not {command:?}. Record findings with journal_add and maps, then call mode__research_exit."
        )),
    })
}

/// Ensures `"research"` is present in `journal_add`'s `tags` array (deduplicated, CON-256).
pub fn inject_research_tag(input: &mut serde_json::Value) {
    let Some(obj) = input.as_object_mut() else { return };
    let tags = obj.entry("tags").or_insert_with(|| serde_json::json!([]));
    if let Some(arr) = tags.as_array_mut() {
        let has = arr
            .iter()
            .any(|v| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("research")));
        if !has {
            arr.push(serde_json::Value::String("research".to_string()));
        }
    }
}

/// Hard exit gate for Research Pipeline (CON-256, ported from `llm-dashboard` INV-5):
/// exiting Research Pipeline requires at least one `journal_add` finding AND at least one
/// mind map or flowchart created or updated during the research session.
pub fn research_lacks<'a>(calls: impl IntoIterator<Item = (&'a str, &'a serde_json::Value)>) -> Option<String> {
    let (mut journal, mut map) = (false, false);
    for (raw_name, _) in calls {
        match bare_tool_name(raw_name) {
            "journal_add" => journal = true,
            "mindmap_new" | "mindmap_add" | "flowchart_new" | "flowchart_add" | "map_edit" | "map_link" => map = true,
            _ => {}
        }
    }
    let mut missing = Vec::new();
    if !journal {
        missing.push("at least one journal_add entry (findings are auto-tagged `research`)");
    }
    if !map {
        missing.push("at least one mind map or flowchart (mindmap_new/mindmap_add or flowchart_new/flowchart_add)");
    }
    if missing.is_empty() {
        None
    } else {
        Some(format!(
            "Research Pipeline exit blocked: record your research in the knowledge graph first — missing {}. Then call mode__research_exit again.",
            missing.join(" and ")
        ))
    }
}

/// Why plan mode refuses this, if it does.
pub fn refusal(capabilities: &[Capability], root: &str) -> Option<String> {
    capabilities.iter().find_map(|c| match c {
        Capability::ReadPath(_) | Capability::Host(_) | Capability::Memory => None,
        Capability::WritePath(path) if in_docs(path, root) => None,
        Capability::WritePath(path) => Some(format!("plan mode: nothing but docs/ may change, so {path} cannot be written now. Make it a work item of the plan: {NEXT}")),
        Capability::Command(command) if read_only_command(command) => None,
        Capability::Command(command) => Some(format!("plan mode: only single read-only commands run, not {command:?}. If the plan needs it, make it a work item: {NEXT}")),
    })
}

/// What a slave needs to prove its work.
const SLAVE_CARGO: [&str; 5] = ["build", "test", "check", "clippy", "fmt"];
/// Options of cargo that reach outside the project or run something else.
const SLAVE_CARGO_REFUSED: [&str; 4] = ["--config", "--target-dir", "--manifest-path", "-Z"];

/// What a slave of an orchestra may do without asking its master (CON-103): files inside the folder
/// it works in, reading commands, and building and testing. Unknown means ask: the list fails closed.
pub fn slave_basics(capabilities: &[Capability], root: &str) -> bool {
    !capabilities.is_empty()
        && capabilities.iter().all(|c| match c {
            Capability::Memory => true,
            Capability::ReadPath(path) | Capability::WritePath(path) => in_project(path, root),
            Capability::Command(command) => slave_chain(command, root),
            Capability::Host(_) => false,
        })
}

/// A command's stages, joined by `;`, `&&`, `||` or `|`, with what is quoted reduced to one word.
/// `None` if anything else outside quotes could redirect, substitute or run in the background: it
/// fails closed. `2>&1` and `2>/dev/null` are the redirections let through: they write nowhere new.
fn stages(command: &str) -> Option<Vec<String>> {
    let command = command
        .replace("2>&1", "")
        .replace("2>/dev/null", "")
        .replace("2>nul", "")
        .replace("2>NUL", "");
    let (mut out, mut stage) = (Vec::new(), String::new());
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => {
                let mut quoted = String::new();
                loop {
                    let inner = chars.next()?;
                    if inner == c {
                        break;
                    }
                    if c == '"' && matches!(inner, '$' | '`' | '\\') {
                        return None;
                    }
                    quoted.push(inner);
                }
                // A plain word stays what it is; anything else is just an argument.
                let plain = !quoted.is_empty() && quoted.chars().all(|q| q.is_ascii_alphanumeric() || ",./_-".contains(q));
                stage.push_str(if plain { &quoted } else { "quoted" });
            }
            ';' | '|' => {
                if c == '|' && chars.peek() == Some(&'|') {
                    chars.next();
                }
                out.push(std::mem::take(&mut stage));
            }
            '&' => {
                if chars.next() != Some('&') {
                    return None;
                }
                out.push(std::mem::take(&mut stage));
            }
            '<' | '>' | '$' | '`' | '(' | ')' | '\n' | '\r' | '\\' => return None,
            other => stage.push(other),
        }
    }
    out.push(stage);
    let out: Vec<String> = out.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    (!out.is_empty()).then_some(out)
}

/// `timeout 60 cargo test` is `cargo test`.
fn without_timeout(stage: &str) -> String {
    let words: Vec<&str> = stage.split_whitespace().collect();
    match words.as_slice() {
        ["timeout", secs, rest @ ..] if secs.trim_end_matches('s').parse::<u32>().is_ok() => rest.join(" "),
        _ => stage.to_string(),
    }
}

/// A stage that only reads, of a slave's chain: CON-53's commands, and a few that only pass text on.
fn reading_stage(stage: &str, root: &str) -> bool {
    let words: Vec<&str> = stage.split_whitespace().collect();
    match words.as_slice() {
        ["cd", dir] => in_project(dir, root),
        ["echo", ..] | ["cut", ..] | ["tr", ..] | ["true"] => true,
        // With a file named it writes to the second one; from a pipe it only passes text on.
        ["uniq", options @ ..] => options.iter().all(|o| o.starts_with('-')),
        ["sort", options @ ..] => !options.iter().any(|o| o.starts_with("-o") || o.starts_with("--output")),
        // Numbers and p: a script of sed could write or run anything.
        ["sed", "-n", script, files @ ..] => script.strip_suffix('p').is_some_and(|lines| !lines.is_empty() && lines.chars().all(|c| c.is_ascii_digit() || c == ',' || c == '$')) && !files.iter().any(|f| f.starts_with('-')),
        _ => read_only_command(stage),
    }
}

/// A slave's chain that only reads (CON-103): what it may run while it plans.
pub fn reading_chain(command: &str, root: &str) -> bool {
    stages(command).is_some_and(|stages| stages.iter().all(|stage| reading_stage(&without_timeout(stage), root)))
}

/// A slave's chain of reading and of building and testing (CON-103).
fn slave_chain(command: &str, root: &str) -> bool {
    stages(command).is_some_and(|stages| {
        stages.iter().all(|stage| {
            let stage = without_timeout(stage);
            reading_stage(&stage, root) || slave_cargo(&stage)
        })
    })
}

fn slave_cargo(command: &str) -> bool {
    let mut words = command.split_whitespace();
    words.next() == Some("cargo")
        && words.next().is_some_and(|sub| SLAVE_CARGO.contains(&sub))
        && !words.any(|w| SLAVE_CARGO_REFUSED.iter().any(|o| w.starts_with(o)))
}

/// Inside this folder: relative, or under it, and never climbing out.
fn in_project(path: &str, root: &str) -> bool {
    let root = root.trim_end_matches(['/', '\\']);
    let inside = !path.starts_with(['/', '\\']) && !path.contains(':') || path == root || path.strip_prefix(root).is_some_and(|rest| rest.starts_with(['/', '\\']));
    inside && !path.split(['/', '\\']).any(|part| part == "..")
}

/// Strips any adapter's MCP prefix (`default_api:`, `mcp__<srv>__`, `mcp_harness_`, `mcp_mode_`,
/// `<srv>__`) down to the bare tool name (CON-191, CON-229).
pub fn bare_tool_name(name: &str) -> &str {
    let name = name.strip_prefix("default_api:").unwrap_or(name);
    if let Some(tool) = name.strip_prefix("mcp_harness_").or_else(|| name.strip_prefix("mcp_mode_")) {
        return tool;
    }
    name.rsplit("__").next().unwrap_or(name)
}

/// What a plan still lacks of what every plan holds (CON-117): a mind map pointing at a journal
/// entry, at its task for a slave (CON-111), and a flowchart with something in it. Only that they
/// exist: whether they are true is for whoever reads them.
pub fn plan_lacks<'a>(calls: impl Iterator<Item = (&'a str, &'a serde_json::Value)>, task: Option<u64>) -> Option<String> {
    let (mut map, mut chart) = (false, false);
    for (name, input) in calls {
        match bare_tool_name(name) {
            "mindmap_add" => {
                map |= input["refs"].as_array().is_some_and(|refs| match task {
                    Some(task) => refs.iter().any(|r| r.as_u64() == Some(task)),
                    None => !refs.is_empty(),
                });
            }
            "flowchart_add" => chart = true,
            _ => {}
        }
    }
    let mut lacks = Vec::new();
    if !map {
        lacks.push(match task {
            Some(task) => format!("{} (yours: journal#{task})", harness_api::plan_map!()),
            None => harness_api::plan_map!().to_string(),
        });
    }
    if !chart {
        lacks.push(harness_api::plan_chart!().to_string());
    }
    (!lacks.is_empty()).then(|| format!("A plan holds its strategy and its logic, and this one has not: {}. Then call this again.", lacks.join("; and ")))
}

/// Whether a plan is tied to what the project already knows (CON-227 S5, journal#2349): no island
/// in the knowledge graph. Of the calls since plan mode was entered, each with its result's text when
/// there is one, it is when any of them
/// - links one of its maps to another map (`map_link` with `to_map`);
/// - points a map node's `refs` (or `map_ref`, a `journal_link`), or cites as `journal#N` in a journal entry's body, an entry this
///   plan did not make (the ids its journal_add calls answered);
/// - or the journal was empty before the plan: the first entry it made is #1.
///
/// Otherwise the plan is refused, unless plan_exit's `unrelated` is true: the agent found nothing
/// related, and needs no reason (the owner's word, journal#2364).
pub fn plan_unlinked<'a>(calls: impl Iterator<Item = (&'a str, &'a serde_json::Value, Option<&'a str>)>, exit: &serde_json::Value) -> Option<String> {
    if exit["unrelated"] == true {
        return None;
    }
    let mut made: Vec<u64> = Vec::new();
    let mut pointed: Vec<u64> = Vec::new();
    for (name, input, output) in calls {
        match bare_tool_name(name) {
            // A link between two maps; a link of entries or a map link's refs count by what they point at.
            "map_link" if input["to_map"].as_u64().is_some_and(|to| Some(to) != input["map"].as_u64()) => return None,
            "map_link" => pointed.extend(input["refs"].as_array().into_iter().flatten().filter_map(|r| r.as_u64())),
            "journal_link" => pointed.extend(["from", "to", "id", "other"].iter().filter_map(|k| input[*k].as_u64())),
            "journal_add" => {
                if let Some(id) = output.and_then(|o| serde_json::from_str::<serde_json::Value>(o).ok()).and_then(|o| o["id"].as_u64()) {
                    made.push(id);
                }
                pointed.extend(cited(input["body"].as_str().unwrap_or_default()));
            }
            "mindmap_add" | "flowchart_add" | "map_ref" => {
                pointed.extend(["refs", "entries"].iter().flat_map(|k| input[*k].as_array().into_iter().flatten()).filter_map(|r| r.as_u64()));
            }
            _ => {}
        }
    }
    if made.iter().min() == Some(&1) || pointed.iter().any(|id| !made.contains(id)) {
        return None;
    }
    Some(
        "This plan is an island: nothing of it points at what the project already knows. Find what it touches with journal_search (with also), and tie the plan to it: a map_link from its maps to the maps it crosses, a ref or a journal#N to the entries it builds on, or journal_link. Then call this again. If nothing at all is related, call plan_exit with unrelated true."
            .to_string(),
    )
}

/// The ids an entry's text cites as `journal#N`.
fn cited(body: &str) -> Vec<u64> {
    body.split("journal#").skip(1).filter_map(|rest| rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()).collect()
}

/// How the harness answers a slave's program's request (CON-103).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptEdit {
    /// Not an edit by script.
    No,
    /// It is: refused with these words, so the program learns and the master is not asked.
    Refused(&'static str),
}

/// A shell command that edits files by a script its own text holds. It could do anything, and the
/// file tools do the same with no one asked (journal#674).
pub fn script_edit(command: &str) -> ScriptEdit {
    let words: Vec<&str> = command.split_whitespace().collect();
    let in_place = words.windows(2).any(|w| w[0] == "sed" && (w[1].starts_with("-i") || w[1] == "--in-place"));
    if in_place || command.contains("<<") {
        ScriptEdit::Refused("Edit files with your Edit and Write tools, which need no one's word. A script is not edited in by shell: if you do need one, save it under .harness/ and run it, and your orchestrator is asked.")
    } else {
        ScriptEdit::No
    }
}

const NEXT: &str = "journal_add; the maps and flowcharts this change touches brought up to date (mindmap_add, flowchart_add, map_edit), mindmap_new and flowchart_new only for what none covers; then mode__plan_exit.";

/// The project's documentation, the one thing written while planning: a feature is described
/// before it is built. A path that climbs out does not count.
fn in_docs(path: &str, root: &str) -> bool {
    let relative = path.strip_prefix(root).map_or(path, |p| p.trim_start_matches(['/', '\\']));
    let mut parts = relative.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".");
    parts.next() == Some("docs") && parts.next().is_some() && !relative.split(['/', '\\']).any(|p| p == "..")
}

/// What `mode-guide` does on a write with no plan made in the session (CON-64).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanFirst {
    Remind,
    Enforce,
    Off,
}

impl PlanFirst {
    pub fn parse(setting: Option<&str>) -> Self {
        match setting {
            Some("enforce") => PlanFirst::Enforce,
            Some("off") => PlanFirst::Off,
            _ => PlanFirst::Remind,
        }
    }
}

const WHY: &str = "This changes the project and no plan has been made in this session. If this is an app, a feature, a fix or any change that is not trivial, call mode__plan_enter first.";

/// The agent behaviour specification (ADR 0021), each step of it said when it is the step at hand:
/// a small model does not carry a long system prompt through a long run (CON-66).
#[cfg(test)]
const JOURNAL_KNOWLEDGE_RULE: &str = " Always inspect and record every important finding, nuance, and reusable piece of knowledge in the journal (journal_add), and link it to related graph nodes (journal#N, journal_link, or map refs) so no entry floats unlinked.";
const REMIND_START: &str = concat!("Agent behaviour spec: an app, a feature, a fix or any change that is not trivial starts with mode__plan_enter, before anything is written.", " Always inspect and record every important finding, nuance, and reusable piece of knowledge in the journal (journal_add), and link it to related graph nodes (journal#N, journal_link, or map refs) so no entry floats unlinked.");
const REMIND_PLAN: &str = concat!("Agent behaviour spec, planning: first ask the user what only they can decide, with ask_user. Then journal_add each decision, journal_add a todo with its test protocol for each work item; make ", harness_api::plan_map!(), "; and ", harness_api::plan_chart!(), "; describe it under docs/ if the project has docs/. Always inspect and record every important finding, nuance, and reusable piece of knowledge in the journal (journal_add), and link it to related graph nodes (journal#N, journal_link, or map refs) so no entry floats unlinked. Then mode__plan_exit.");
const REMIND_BUILD: &str = "Agent behaviour spec, the plan is approved. Nothing you tried to write while planning exists yet: build what the plan says with edit, old_text empty to create a file; leave the user's data as it is, run it and read the result. Record any important finding or nuance in the journal (journal_add) linked to related graph nodes. Then call mode__debug with on true and debug it.";
const REMIND_DEBUG: &str = "Agent behaviour spec, debug mode: run each test protocol of the plan and compare what you get with what it should show. Fix what is wrong and run it again. Journal the evidence and any important findings/nuances with journal_add, linked to related graph nodes (journal#N, journal_link, or map refs). Then call mode__debug with on false.";
const REMIND_DONE: &str = "Agent behaviour spec: a new feature or fix starts again with mode__plan_enter. Work ends with evidence in the journal, not a claim; keep every important finding or nuance journaled and linked to related graph nodes.";

/// Where the session is in the cycle of ADR 0021.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Start,
    Planning { journal: bool, map: bool, chart: bool, sent_back: bool },
    Building,
    Debugging,
    Done,
}

/// Built-in hook: when a user/Telegram message includes an attached image or video
/// (`attached: <path> (photo|image|video, ...)`), augments the turn with a reminder to inspect
/// the file directly using the `read` / `read_file` tool (binary vision support) rather than
/// guessing or running external OCR.
pub struct MediaReadGuide;

impl MediaReadGuide {
    fn has_attached_media(text: &str) -> bool {
        const MEDIA_EXTS: &[&str] = &[".jpg", ".jpeg", ".png", ".webp", ".gif", ".mp4", ".mov", ".mkv", ".webm"];
        for line in text.lines() {
            let Some((_, rest)) = line.split_once("attached:") else { continue };
            let trimmed = rest.trim();
            let lower = trimmed.to_ascii_lowercase();
            if lower.contains("(photo,") || lower.contains("(image,") || lower.contains("(video,") {
                return true;
            }
            let raw = trimmed.rsplit_once(" (").map_or(trimmed, |(p, _)| p).trim().to_ascii_lowercase();
            if MEDIA_EXTS.iter().any(|ext| raw.ends_with(ext)) {
                return true;
            }
        }
        false
    }
}

impl Hook for MediaReadGuide {
    fn name(&self) -> &str {
        "media-read-guide"
    }

    fn applies(&self, point: &HookPoint<'_>) -> bool {
        matches!(point, HookPoint::UserPromptSubmit { .. })
    }

    fn run<'a>(&'a self, point: &'a HookPoint<'a>) -> BoxFuture<'a, HookOutcome> {
        let outcome = match point {
            HookPoint::UserPromptSubmit { text } if Self::has_attached_media(text) => HookOutcome::Reminder {
                lines: vec![
                    "An image or video file is attached above. You have the `read` / `read_file` tool with binary media support — call it on the attached file path to inspect the media directly instead of guessing or running OCR."
                        .to_string(),
                ],
            },
            _ => HookOutcome::Ok,
        };
        Box::pin(std::future::ready(outcome))
    }
}

/// The built-in hook holding to ADR 0021. Whether a task needs a plan stays the model's judgment:
/// this says the step at hand, and on a write with no plan makes sure the question is asked, once
/// per message. It never touches a read, and it holds a run going only once per message.
pub struct ModeGuide {
    plan_first: PlanFirst,
    planned: Cell<bool>,
    reminded: Cell<bool>,
    stage: Cell<Stage>,
    pushed: Cell<bool>,
}

impl ModeGuide {
    pub fn new(plan_first: PlanFirst) -> Self {
        ModeGuide { plan_first, planned: Cell::new(false), reminded: Cell::new(false), stage: Cell::new(Stage::Start), pushed: Cell::new(false) }
    }

    fn writes(call: &ToolCall) -> bool {
        match call.name.as_str() {
            "edit" | "write_file" => true,
            "shell" => !call.input["command"].as_str().is_some_and(read_only_command),
            _ => false,
        }
    }

    fn say(line: &str) -> HookOutcome {
        HookOutcome::Reminder { lines: vec![line.to_string()] }
    }

    /// A plan with nothing recorded goes back once; under `enforce`, until it is recorded.
    fn plan_exit(&self) -> HookOutcome {
        let Stage::Planning { journal, map, chart, sent_back } = self.stage.get() else { return HookOutcome::Ok };
        // A map or flowchart brought up to date counts as one made (CON-196).
        let missing: Vec<&str> = [(journal, "journal_add"), (map, "mindmap_new or mindmap_add to a map that covers it"), (chart, "flowchart_new or flowchart_add to a flowchart that covers it")].iter().filter(|(done, _)| !done).map(|(_, name)| *name).collect();
        if missing.is_empty() || (sent_back && self.plan_first != PlanFirst::Enforce) {
            return HookOutcome::Ok;
        }
        self.stage.set(Stage::Planning { journal, map, chart, sent_back: true });
        HookOutcome::Blocked { reason: format!("The plan is what the journal and the maps hold, so the next session finds it, and this one has none of: {}. Record it with them, ask_user if anything is still open, then call mode__plan_exit again.", missing.join(", ")) }
    }

    /// What using this tool counts towards the plan.
    fn note(&self, name: &str) {
        if let Stage::Planning { journal, map, chart, sent_back } = self.stage.get() {
            let map = map || matches!(name, "mindmap_new" | "mindmap_add");
            let chart = chart || matches!(name, "flowchart_new" | "flowchart_add");
            self.stage.set(Stage::Planning { journal: journal || name == "journal_add", map, chart, sent_back });
        }
    }
}

impl Hook for ModeGuide {
    fn name(&self) -> &str {
        "mode-guide"
    }

    fn quiet_when_ok(&self) -> bool {
        true
    }

    fn applies(&self, point: &HookPoint<'_>) -> bool {
        self.plan_first != PlanFirst::Off
            && matches!(
                point,
                HookPoint::UserPromptSubmit { .. } | HookPoint::PlanEnter | HookPoint::PlanExit | HookPoint::StepDebugEnter | HookPoint::StepDebugExit | HookPoint::PreToolUse { .. } | HookPoint::Stop
            )
    }

    fn run<'a>(&'a self, point: &'a HookPoint<'a>) -> BoxFuture<'a, HookOutcome> {
        let outcome = match point {
            HookPoint::UserPromptSubmit { .. } => {
                self.reminded.set(false);
                self.pushed.set(false);
                Self::say(match self.stage.get() {
                    Stage::Start => REMIND_START,
                    Stage::Planning { .. } => REMIND_PLAN,
                    Stage::Building => REMIND_BUILD,
                    Stage::Debugging => REMIND_DEBUG,
                    Stage::Done => REMIND_DONE,
                })
            }
            HookPoint::PlanEnter => {
                self.planned.set(true);
                self.stage.set(Stage::Planning { journal: false, map: false, chart: false, sent_back: false });
                Self::say(REMIND_PLAN)
            }
            HookPoint::PlanExit => {
                self.stage.set(Stage::Building);
                Self::say(REMIND_BUILD)
            }
            HookPoint::StepDebugEnter => {
                self.stage.set(Stage::Debugging);
                Self::say(REMIND_DEBUG)
            }
            HookPoint::StepDebugExit => {
                self.stage.set(Stage::Done);
                HookOutcome::Ok
            }
            // Stopping with the cycle unfinished: said once a message, so it cannot loop, and a
            // question to the user is still there for the user after it.
            HookPoint::Stop => match self.stage.get() {
                Stage::Building | Stage::Debugging if !self.pushed.replace(true) => {
                    let line = if self.stage.get() == Stage::Building { REMIND_BUILD } else { REMIND_DEBUG };
                    HookOutcome::Continue { lines: vec![format!("{line} If you are waiting for the user's answer, say so again and stop; otherwise go on.")] }
                }
                _ => HookOutcome::Ok,
            },
            HookPoint::PreToolUse { call } if call.name == EXIT_TOOL => self.plan_exit(),
            HookPoint::PreToolUse { call } if !self.planned.get() && Self::writes(call) => match self.plan_first {
                PlanFirst::Enforce => HookOutcome::Blocked { reason: WHY.to_string() },
                _ if self.reminded.replace(true) => HookOutcome::Ok,
                _ => HookOutcome::Reminder { lines: vec![WHY.to_string()] },
            },
            HookPoint::PreToolUse { call } => {
                self.note(&call.name);
                HookOutcome::Ok
            }
            _ => HookOutcome::Ok,
        };
        Box::pin(std::future::ready(outcome))
    }
}

/// Tells the agent where the agent workflow specification is, whenever what it knew is new or gone
/// (CON-98): at a session's start, which a resume also is, and after a compaction.
pub struct WorkflowSpec {
    line: String,
}

impl WorkflowSpec {
    pub fn new(path: &str) -> WorkflowSpec {
        WorkflowSpec { line: format!("The agent workflow specification is at {path}. It binds you: read it now, before acting, with no permission needed.") }
    }
}

impl Hook for WorkflowSpec {
    fn name(&self) -> &str {
        "workflow-spec"
    }

    fn quiet_when_ok(&self) -> bool {
        true
    }

    fn run<'a>(&'a self, point: &'a HookPoint<'a>) -> BoxFuture<'a, HookOutcome> {
        let outcome = match point {
            HookPoint::SessionStart | HookPoint::SessionResume | HookPoint::PostCompact => HookOutcome::Reminder { lines: vec![self.line.clone()] },
            _ => HookOutcome::Ok,
        };
        Box::pin(std::future::ready(outcome))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CON-103: chains of reading and of cargo pass, and anything else still goes to the master.
    #[test]
    fn a_slaves_chains_of_reading_and_cargo_ask_no_one() {
        let ok = |c: &str| slave_basics(&[Capability::Command(c.to_string())], "/p");
        for good in ["cargo test -p x 2>&1 | tail -5", "cargo clippy --workspace --all-targets", "grep -E \"a|b\" f | head", "sed -n 1,9p f; ls", "sed -n '40,60p' f && echo ---", "cd /p && git status --short", "cd crates && ls", "timeout 580 cargo build --release 2>&1 | tail -3", "git diff --stat; git log --oneline -3", "ls x || echo none", "cat f | sort | cut -c1-40", "cargo test 2>&1 | grep -E \"a|^b\" | sort | uniq -c | head -40"] {
            assert!(ok(good), "{good}");
        }
        for bad in ["cargo test > f", "ls; rm f", "cat $(x)", "cat `x`", "grep \"$HOME\" f", "sed -i s/a/b/ f", "sed -n 1w/tmp/x f", "sed -n '1,2p;w x' f", "sleep 1 &", "cargo test --target-dir x | tail", "python3 x.py", "echo a > f", "cat < f", "cd /etc && ls", "cd .. && ls", "sort -o f g", "uniq a b", "git checkout -- f", "ls\nrm f", "'unclosed"] {
            assert!(!ok(bad), "{bad}");
        }
        assert!(reading_chain("grep x f | head; git status", "/p"));
        assert!(!reading_chain("cargo test | tail", "/p"), "while planning, nothing is built");
        assert!(!read_only_command("ls | head"), "a user's own plan mode stays as it was (CON-53)");
    }

    /// CON-117: every plan; CON-111: a slave's map at its task.
    /// CON-227 S5: a plan whose maps and entries point only at what the plan made is an island.
    #[test]
    fn a_plan_tied_to_nothing_old_is_refused() {
        use serde_json::json;
        let made = |id: u64| Some(Box::leak(json!({"id": id}).to_string().into_boxed_str()) as &str);
        let add = json!({"body": "Todo: the parser."});
        let at_new = json!({"map": 3, "text": "t", "refs": [40]});
        let at_old = json!({"map": 3, "text": "t", "refs": [12]});
        let cites_old = json!({"body": "Todo: the parser, after journal#12."});
        let own_link = json!({"map": 3, "from": 1, "to": 2});
        let cross = json!({"map": 3, "from": 1, "to": 5, "to_map": 9});
        let none = json!({});
        let island = |calls: &[(&'static str, &'static serde_json::Value, Option<&'static str>)], exit: &serde_json::Value| plan_unlinked(calls.iter().copied(), exit);
        let leak = |v: serde_json::Value| &*Box::leak(Box::new(v));
        let (add, at_new, at_old, cites_old, own_link, cross) = (leak(add), leak(at_new), leak(at_old), leak(cites_old), leak(own_link), leak(cross));
        let refused = island(&[("journal_add", add, made(40)), ("mindmap_add", at_new, None), ("map_link", own_link, None)], &none).expect("an island");
        assert!(refused.contains("island") && refused.contains("unrelated"), "{refused}");
        assert!(island(&[("journal_add", add, made(40)), ("mindmap_add", at_old, None)], &none).is_none(), "a ref to an older entry");
        assert!(island(&[("mcp__harness__journal_add", cites_old, made(40))], &none).is_none(), "a journal#N of an older entry");
        assert!(island(&[("journal_add", add, made(40)), ("mcp__harness__map_link", cross, None)], &none).is_none(), "a link to another map");
        assert!(island(&[("journal_add", add, made(1)), ("mindmap_add", leak(json!({"map": 1, "refs": [1]})), None)], &none).is_none(), "the journal was empty");
        assert!(island(&[("journal_add", add, made(40))], &json!({"unrelated": true})).is_none(), "the agent found nothing related");
        assert!(island(&[("journal_add", add, made(40))], &json!({"unrelated": false})).is_some());
        assert!(island(&[("journal_add", add, made(40))], &json!({"unrelated": "yes"})).is_some(), "only true, not a string");
    }

    #[test]
    fn a_plan_needs_a_map_with_refs_and_a_chart_with_blocks() {
        let at_seven = serde_json::json!({"refs": [575, 7]});
        let other = serde_json::json!({"refs": [8]});
        let none = serde_json::json!({});
        let lacks = |calls: &[(&'static str, &serde_json::Value)], task| plan_lacks(calls.iter().copied(), task);
        let both = lacks(&[], Some(7)).unwrap();
        assert!(both.contains("journal#7") && both.contains("flowchart_add"), "{both}");
        let chart = lacks(&[("mcp__harness__mindmap_add", &at_seven)], Some(7)).unwrap();
        assert!(!chart.contains("mindmap_add") && chart.contains("flowchart_add"), "{chart}");
        assert!(lacks(&[("mindmap_add", &other), ("flowchart_add", &none)], Some(7)).unwrap().contains("journal#7"), "a map at something else");
        assert!(lacks(&[("mindmap_new", &none), ("flowchart_new", &none)], None).is_some(), "an empty map and chart");
        assert!(lacks(&[("mindmap_add", &none), ("flowchart_add", &none)], None).unwrap().contains("mindmap_add"), "a map with no refs");
        assert!(lacks(&[("mindmap_add", &other), ("mcp__harness__flowchart_add", &none)], None).is_none(), "any entry, with no task");
        assert!(lacks(&[("mindmap_add", &at_seven), ("flowchart_add", &none)], Some(7)).is_none());
    }

    /// journal#674: the wording is one, and a script's edit is answered with no master.
    #[test]
    fn the_plan_rules_say_one_thing_and_scripts_are_refused() {
        assert!(REMIND_PLAN.contains(harness_api::plan_map!()) && REMIND_PLAN.contains(harness_api::plan_chart!()));
        assert!(REMIND_START.contains(JOURNAL_KNOWLEDGE_RULE.trim()) && REMIND_PLAN.contains(JOURNAL_KNOWLEDGE_RULE.trim()));
        for edit in ["sed -i s/a/b/ f", "sed --in-place s/a/b/ f", "python3 - <<'E'\nprint(1)\nE", "cat >> f <<EOF\nx\nEOF"] {
            assert!(matches!(script_edit(edit), ScriptEdit::Refused(_)), "{edit}");
        }
        for not in ["python3 .harness/x.py", "cargo test", "sed -n 1,9p f", "grep -n a f"] {
            assert_eq!(script_edit(not), ScriptEdit::No, "{not}");
        }
        let ok = |c: &str| slave_basics(&[Capability::Command(c.to_string())], "/p");
        assert!(ok("ls x 2>/dev/null | head"));
        assert!(!ok("ls x >/dev/null"), "only the error stream, by name");
    }

    #[test]
    fn only_single_known_reading_commands_pass() {
        for ok in [
            "ls -la src",
            "cat a.rs",
            "git log -5",
            "git diff HEAD~1",
            "grep -n foo a.rs",
            "rg foo",
            "wc -l a",
            r#"dir /b "C:\Users\madwh\Desktop\aicam\videom\app\src\main\jniLibs\arm64-v8a""#,
            r#"dir /s /b "C:\Users\madwh\Desktop\aicam\videom\app\src\main\jniLibs" 2>nul"#,
            r#"DIR /b "C:\Users\madwh\Desktop\aicam" 2>NUL"#,
            r#"type "C:\Users\madwh\Desktop\aicam\README.md""#,
            "where.exe python",
            "findstr /n foo a.rs",
            "tree /f src",
            "ls -la src 2>/dev/null",
        ] {
            assert!(read_only_command(ok), "{ok}");
        }
        for no in [
            "", "rm -rf x", "del x", "git push", "git commit -m x", "git -c core.pager=x log", "git branch -D x", "cat a; rm b", "cat a && rm b", "cat a | sh", "cat a > b", "cat $(rm b)", "cat `rm b`", "ls\nrm b",
            "git log --output=a", "git diff --ext-diff", "rg --pre ./x foo", "find . -delete", "sed -i s/a/b/ c", "python3 -c x", "cargo test",
            r#"dir /b "C:\work" > out.txt"#,
            r#"dir /b "C:\work" 2>nul.txt"#,
            r#"dir /b "C:\work" 2>nul && del a"#,
        ] {
            assert!(!read_only_command(no), "{no}");
        }
    }

    fn run(g: &ModeGuide, point: HookPoint<'_>) -> HookOutcome {
        let mut future = g.run(&point);
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        match future.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(o) => o,
            std::task::Poll::Pending => panic!("should be ready"),
        }
    }

    fn call(name: &str, input: serde_json::Value) -> ToolCall {
        ToolCall { id: "c".into(), name: name.into(), input }
    }

    #[test]
    fn the_guide_reminds_once_a_message_and_only_on_writes() {
        let g = ModeGuide::new(PlanFirst::Remind);
        let (edit, ls, journal, rm) = (call("edit", serde_json::json!({})), call("shell", serde_json::json!({"command": "ls"})), call("journal_add", serde_json::json!({})), call("shell", serde_json::json!({"command": "rm a"})));
        assert_eq!(run(&g, HookPoint::PreToolUse { call: &ls }), HookOutcome::Ok);
        assert_eq!(run(&g, HookPoint::PreToolUse { call: &journal }), HookOutcome::Ok);
        assert!(matches!(run(&g, HookPoint::PreToolUse { call: &rm }), HookOutcome::Reminder { lines } if lines[0].contains("mode__plan_enter")));
        assert_eq!(run(&g, HookPoint::PreToolUse { call: &edit }), HookOutcome::Ok, "once");
        run(&g, HookPoint::UserPromptSubmit { text: "next" });
        assert!(matches!(run(&g, HookPoint::PreToolUse { call: &edit }), HookOutcome::Reminder { .. }), "once a message");
        run(&g, HookPoint::PlanEnter);
        run(&g, HookPoint::UserPromptSubmit { text: "next" });
        assert_eq!(run(&g, HookPoint::PreToolUse { call: &edit }), HookOutcome::Ok, "a plan was made");
    }

    #[test]
    fn enforce_refuses_until_a_plan_and_off_does_nothing() {
        let g = ModeGuide::new(PlanFirst::Enforce);
        let edit = call("edit", serde_json::json!({}));
        assert!(matches!(run(&g, HookPoint::PreToolUse { call: &edit }), HookOutcome::Blocked { reason } if reason.contains("mode__plan_enter")));
        assert!(matches!(run(&g, HookPoint::PreToolUse { call: &edit }), HookOutcome::Blocked { .. }), "every time");
        run(&g, HookPoint::PlanEnter);
        assert_eq!(run(&g, HookPoint::PreToolUse { call: &edit }), HookOutcome::Ok);
        let off = ModeGuide::new(PlanFirst::parse(Some("off")));
        assert!(!off.applies(&HookPoint::PreToolUse { call: &edit }));
        assert_eq!(PlanFirst::parse(None), PlanFirst::Remind);
    }

    #[test]
    fn writes_are_refused_and_reads_are_not() {
        assert!(refusal(&[Capability::ReadPath("a".into()), Capability::Memory, Capability::Host("h".into())], "/p").is_none());
        assert!(refusal(&[Capability::WritePath("a".into())], "/p").is_some());
        assert!(refusal(&[Capability::ReadPath("a".into()), Capability::Command("rm a".into())], "/p").is_some());
        assert!(refusal(&[Capability::Command("send a Telegram message".into())], "/p").is_some());
    }

    #[test]
    fn only_docs_may_be_written_while_planning() {
        for ok in ["docs/a.md", "docs/spec/a.md", "./docs/a.md", "/p/docs/a.md"] {
            assert!(refusal(&[Capability::WritePath(ok.into())], "/p").is_none(), "{ok}");
        }
        for no in ["docs", "docs/", "src/a.rs", "docs/../src/a.rs", "../docs/a.md", "/other/docs/a.md", "/p/src/a.rs", "mydocs/a.md"] {
            assert!(refusal(&[Capability::WritePath(no.into())], "/p").is_some(), "{no}");
        }
    }

    fn line(o: HookOutcome) -> String {
        match o {
            HookOutcome::Reminder { lines } | HookOutcome::Continue { lines } => lines.join(" "),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_guide_says_each_step_of_the_cycle_when_it_is_the_step_at_hand() {
        let g = ModeGuide::new(PlanFirst::Remind);
        assert!(line(run(&g, HookPoint::UserPromptSubmit { text: "x" })).contains("mode__plan_enter"));
        assert_eq!(run(&g, HookPoint::Stop), HookOutcome::Ok, "nothing is due before a plan");
        assert!(line(run(&g, HookPoint::PlanEnter)).contains("ask the user"));
        assert_eq!(run(&g, HookPoint::Stop), HookOutcome::Ok, "waiting for answers is right while planning");
        assert!(line(run(&g, HookPoint::UserPromptSubmit { text: "answers" })).contains("ask the user"));
        assert!(line(run(&g, HookPoint::PlanExit)).contains("mode__debug"));
        assert!(matches!(run(&g, HookPoint::Stop), HookOutcome::Continue { lines } if lines[0].contains("mode__debug")));
        assert_eq!(run(&g, HookPoint::Stop), HookOutcome::Ok, "once a message: it cannot loop");
        run(&g, HookPoint::UserPromptSubmit { text: "go on" });
        assert!(matches!(run(&g, HookPoint::Stop), HookOutcome::Continue { .. }));
        assert!(line(run(&g, HookPoint::StepDebugEnter)).contains("evidence"));
        run(&g, HookPoint::UserPromptSubmit { text: "go on" });
        assert!(matches!(run(&g, HookPoint::Stop), HookOutcome::Continue { lines } if lines[0].contains("on false")));
        assert_eq!(run(&g, HookPoint::StepDebugExit), HookOutcome::Ok);
        assert_eq!(run(&g, HookPoint::Stop), HookOutcome::Ok, "the cycle is over");
        assert!(line(run(&g, HookPoint::UserPromptSubmit { text: "next" })).contains("new feature"));
    }

    #[test]
    fn a_plan_with_nothing_recorded_goes_back_once_and_under_enforce_until_it_is_recorded() {
        let exit = call(EXIT_TOOL, serde_json::json!({"plan": "p"}));
        let g = ModeGuide::new(PlanFirst::Remind);
        run(&g, HookPoint::PlanEnter);
        run(&g, HookPoint::PreToolUse { call: &call("journal_add", serde_json::json!({})) });
        let back = run(&g, HookPoint::PreToolUse { call: &exit });
        assert!(matches!(&back, HookOutcome::Blocked { reason } if reason.contains("mindmap_new") && reason.contains("flowchart_new") && !reason.contains("journal_add")), "{back:?}");
        assert_eq!(run(&g, HookPoint::PreToolUse { call: &exit }), HookOutcome::Ok, "once: a model without those tools is not stuck");
        let g = ModeGuide::new(PlanFirst::Enforce);
        run(&g, HookPoint::PlanEnter);
        for _ in 0..2 {
            assert!(matches!(run(&g, HookPoint::PreToolUse { call: &exit }), HookOutcome::Blocked { .. }));
        }
        for name in ["journal_add", "mindmap_new", "flowchart_new"] {
            run(&g, HookPoint::PreToolUse { call: &call(name, serde_json::json!({})) });
        }
        assert_eq!(run(&g, HookPoint::PreToolUse { call: &exit }), HookOutcome::Ok);
    }

    /// CON-196: a plan that brings existing maps up to date passes, as one that makes new ones does.
    #[test]
    fn a_plan_that_updates_existing_maps_passes() {
        let exit = call(EXIT_TOOL, serde_json::json!({"plan": "p"}));
        let g = ModeGuide::new(PlanFirst::Enforce);
        run(&g, HookPoint::PlanEnter);
        run(&g, HookPoint::PreToolUse { call: &call("journal_add", serde_json::json!({})) });
        run(&g, HookPoint::PreToolUse { call: &call("mindmap_add", serde_json::json!({"map": 94, "text": "t", "refs": [1]})) });
        let back = run(&g, HookPoint::PreToolUse { call: &exit });
        assert!(matches!(&back, HookOutcome::Blocked { reason } if reason.contains("flowchart_add") && !reason.contains("mindmap")), "the map counts, the chart is still wanted: {back:?}");
        run(&g, HookPoint::PreToolUse { call: &call("flowchart_add", serde_json::json!({"map": 95, "text": "t", "kind": "process"})) });
        assert_eq!(run(&g, HookPoint::PreToolUse { call: &exit }), HookOutcome::Ok);
    }

    #[test]
    fn the_workflow_spec_is_named_at_a_start_and_after_a_compaction_only() {
        let hook = WorkflowSpec::new("/data/spec/agent-workflow.md");
        let says = |point: HookPoint<'_>| {
            let mut future = hook.run(&point);
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            match future.as_mut().poll(&mut cx) {
                std::task::Poll::Ready(outcome) => outcome,
                std::task::Poll::Pending => panic!("it has nothing to wait for"),
            }
        };
        for point in [HookPoint::SessionStart, HookPoint::SessionResume, HookPoint::PostCompact] {
            assert!(matches!(says(point), HookOutcome::Reminder { lines } if lines[0].contains("/data/spec/agent-workflow.md")));
        }
        assert_eq!(says(HookPoint::Stop), HookOutcome::Ok);
        assert_eq!(says(HookPoint::UserPromptSubmit { text: "x" }), HookOutcome::Ok);
    }

    #[test]
    fn a_slave_needs_no_word_for_its_folder_its_reading_and_its_tests_only() {
        let root = "/work/app";
        let ok = |c: Capability| slave_basics(&[c], root);
        for path in ["src/a.rs", "/work/app/src/a.rs", "/work/app", "docs/x.md"] {
            assert!(ok(Capability::WritePath(path.into())), "{path}");
            assert!(ok(Capability::ReadPath(path.into())), "{path}");
        }
        for path in ["/work/application/a", "/etc/passwd", "../other", "src/../../other", "/work/app/../secret", "C:\\x"] {
            assert!(!ok(Capability::WritePath(path.into())), "{path}");
        }
        for command in ["cargo test -p x", "cargo build --release", "cargo clippy", "ls docs", "git status", "git log -3"] {
            assert!(ok(Capability::Command(command.into())), "{command}");
        }
        for command in ["cargo install x", "cargo test; rm -rf /", "cargo test && curl x", "cargo build --target-dir /tmp", "cargo test --config x", "rm a", "git push", "git commit -m x", "python3 x.py", "cargo"] {
            assert!(!ok(Capability::Command(command.into())), "{command}");
        }
        assert!(!ok(Capability::Host("example.com".into())), "the network asks");
        assert!(slave_basics(&[Capability::Memory], root));
        assert!(!slave_basics(&[Capability::Memory, Capability::Command("rm a".into())], root), "all of them, or ask");
    }

    /// CON-229 / journal#2557: Antigravity native eager MCP tool names (`mcp_harness_*`,
    /// `default_api:mcp_harness_*`) satisfy `plan_lacks`, `plan_unlinked`, and `closes_task`.
    #[test]
    fn agy_eager_names_pass_plan_lacks_and_plan_unlinked() {
        assert_eq!(bare_tool_name("mcp_harness_mindmap_add"), "mindmap_add");
        assert_eq!(bare_tool_name("default_api:mcp_harness_flowchart_add"), "flowchart_add");
        assert_eq!(bare_tool_name("mcp_mode_plan_exit"), "plan_exit");
        assert_eq!(bare_tool_name("mcp__harness__journal_add"), "journal_add");

        let map_in = serde_json::json!({"map": 274, "text": "goal", "refs": [2537]});
        let chart_in = serde_json::json!({"map": 275, "text": "start", "kind": "start"});
        let calls = vec![
            ("mcp_harness_mindmap_add", &map_in),
            ("default_api:mcp_harness_flowchart_add", &chart_in),
        ];
        assert_eq!(plan_lacks(calls.into_iter(), None), None);

        let link_in = serde_json::json!({"map": 274, "from": 1, "to": 2, "to_map": 269});
        let unlinked_calls = vec![("mcp_harness_map_link", &link_in, None)];
        assert_eq!(plan_unlinked(unlinked_calls.into_iter(), &serde_json::json!({})), None);

        assert!(crate::engine::closes_task("mcp_harness_journal_close", &serde_json::json!({"id": 42}), Some(42)));
    }

    /// CON-256: Research Pipeline enforces strict read-only refusal (even docs/ cannot be written),
    /// auto-tags `journal_add` with `"research"` deduplicated, and requires findings + map on exit.
    #[test]
    fn research_pipeline_gate_auto_tag_and_exit_checks() {
        // 1. Read-only refusal: ReadPath, Host, Memory, and read-only commands pass; ANY WritePath or mutating command is blocked.
        assert!(research_refusal(&[Capability::ReadPath("/p/src/main.rs".into())]).is_none());
        assert!(research_refusal(&[Capability::Host("api.example.com".into())]).is_none());
        assert!(research_refusal(&[Capability::Memory]).is_none());
        assert!(research_refusal(&[Capability::Command("git log -5".into())]).is_none());
        assert!(research_refusal(&[Capability::WritePath("/p/docs/plan.md".into())]).is_some(), "even docs/ writes are blocked in Research Pipeline");
        assert!(research_refusal(&[Capability::WritePath("/p/src/lib.rs".into())]).is_some());
        assert!(research_refusal(&[Capability::Command("cargo build".into())]).is_some());

        // 2. Auto-tag `"research"` on `journal_add`, deduplicated.
        let mut input = serde_json::json!({"body": "API limit is 100 req/min", "category": "finding", "tags": ["api"]});
        inject_research_tag(&mut input);
        assert_eq!(input["tags"], serde_json::json!(["api", "research"]));
        inject_research_tag(&mut input);
        assert_eq!(input["tags"], serde_json::json!(["api", "research"]), "must not duplicate research tag");

        // 3. Exit gate requires both journal_add and mindmap/flowchart.
        let empty = serde_json::json!({});
        assert!(research_lacks(std::iter::empty()).is_some());
        assert!(research_lacks([("journal_add", &empty)]).is_some());
        assert!(research_lacks([("mindmap_add", &empty)]).is_some());
        assert!(research_lacks([("mcp_harness_journal_add", &empty), ("mcp_harness_mindmap_add", &empty)]).is_none());
        assert!(research_lacks([("journal_add", &empty), ("flowchart_new", &empty)]).is_none());
    }

    #[test]
    fn media_read_guide_reminds_only_on_attached_images_and_videos() {
        let hook = MediaReadGuide;
        let eval = |text: &str| {
            let point = HookPoint::UserPromptSubmit { text };
            let mut f = hook.run(&point);
            match f.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
                std::task::Poll::Ready(out) => out,
                std::task::Poll::Pending => panic!("hook future must be ready"),
            }
        };
        assert_eq!(eval("проверка связи"), HookOutcome::Ok);
        assert_eq!(eval("attached: /tmp/notes.pdf (document, 12 KB)"), HookOutcome::Ok);
        match eval("attached: /tmp/499613386-photo.jpg (photo, 130 KB)") {
            HookOutcome::Reminder { lines } => {
                assert!(lines.iter().any(|l| l.contains("read_file")), "{lines:?}");
            }
            other => panic!("expected reminder for photo attachment, got {other:?}"),
        }
        match eval("attached: /tmp/demo.mp4 (video, 2 MB)") {
            HookOutcome::Reminder { lines } => {
                assert!(lines.iter().any(|l| l.contains("read_file")), "{lines:?}");
            }
            other => panic!("expected reminder for video attachment, got {other:?}"),
        }
    }
}
