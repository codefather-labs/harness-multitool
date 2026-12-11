//! The names of tools across adapters (CON-191). Each program names its tools its own way, and a
//! model imitates the history it is given: a conversation moved from Claude Code to the own loop
//! holds `Read {file_path}` where the own loop has `read {path}`. One table maps a past call and its
//! arguments, so a request or a form speaks the names of the program it goes to. The log keeps
//! what was said (INV-5).

use serde_json::{Map, Value, json};

/// Claude Code's built-in tools and the own loop's, with their argument names: (Claude Code, own
/// loop, [(Claude Code's argument, the own loop's)]).
/// A pair of tool names with its argument names: (Claude Code, own loop, [(Claude Code's, own)]).
type Pair = (&'static str, &'static str, &'static [(&'static str, &'static str)]);

const PAIRS: &[Pair] = &[
    ("Read", "read", &[("file_path", "path")]),
    ("Edit", "edit", &[("file_path", "path"), ("old_string", "old_text"), ("new_string", "new_text")]),
    ("Bash", "shell", &[("command", "command"), ("run_in_background", "run_in_background")]),
    ("Grep", "search", &[("pattern", "text"), ("path", "path")]),
    ("WebFetch", "fetch", &[("url", "url")]),
    // Deferred tools are found the same way on both (CON-201).
    ("ToolSearch", "tool_search", &[("query", "query"), ("max_results", "max_results")]),
];

/// Antigravity CLI's (`agy`) built-in tools and the own loop's, with their argument names.
const AGY_PAIRS: &[Pair] = &[
    ("read_file", "read", &[("Path", "path")]),
    ("edit_file", "edit", &[("Path", "path"), ("Target", "old_text"), ("Replacement", "new_text")]),
    ("run_command", "shell", &[("CommandLine", "command"), ("IsDaemon", "run_in_background")]),
    ("grep_search", "search", &[("Query", "text"), ("SearchPath", "path")]),
    ("read_url_content", "fetch", &[("Url", "url")]),
];

/// Built-in tool names of `agy` that have no MCP wrapper.
const AGY_BUILTINS: &[&str] = &[
    "read_file",
    "edit_file",
    "write_file",
    "run_command",
    "grep_search",
    "find_by_name",
    "list_dir",
    "search_web",
    "read_url_content",
    "update_steps",
    "ask_question",
    "call_mcp_tool",
];

/// The prefixes the harness's MCP servers give its tools in Claude Code.
const HARNESS_PREFIX: &str = "mcp__harness__";
const MODE_PREFIX: &str = "mcp__mode__";
/// The prefixes Antigravity (`agy`) gives eagerly loaded `harness` and `mode` MCP tools (`mcp_<server>_<tool>`, CON-229).
const AGY_HARNESS_PREFIX: &str = "mcp_harness_";
const AGY_MODE_PREFIX: &str = "mcp_mode_";
/// The prefix Codex gives the harness's tools (CON-191).
const CODEX_HARNESS_PREFIX: &str = "harness__";

fn renamed(input: &Value, args: &[(&str, &str)], forward: bool) -> Value {
    let Some(object) = input.as_object() else { return input.clone() };
    let mut out = Map::new();
    for (key, value) in object {
        let to = args.iter().find(|(a, b)| if forward { a == key } else { b == key }).map(|(a, b)| if forward { *b } else { *a });
        // An argument the other side has no word for is left out: it would only mislead.
        if let Some(to) = to {
            out.insert(to.to_string(), value.clone());
        }
    }
    Value::Object(out)
}

fn strip_agy_tool_summary(input: &Value) -> Value {
    let Some(obj) = input.as_object() else { return json!({}) };
    let mut clean = obj.clone();
    clean.remove("toolSummary");
    Value::Object(clean)
}

/// Normalizes Antigravity (`agy`) MCP tool invocations — both native eager tool declarations
/// (`mcp_harness_<tool>`, `mcp_mode_<tool>`) and lazy `call_mcp_tool` meta-calls
/// (`{ServerName, ToolName, Arguments}`) — into the canonical `mcp__<server>__<tool>` name and
/// inner arguments object (stripping an optional `default_api:` namespace prefix and Antigravity's
/// synthetic `toolSummary` wrapper field on `harness`/`mode` calls); returns any other call with
/// `default_api:` stripped.
pub fn normalize_agy_mcp(raw_name: &str, input: &Value) -> (String, Value) {
    let name = raw_name.strip_prefix("default_api:").unwrap_or(raw_name);
    if name == "call_mcp_tool"
        && let (Some(server), Some(tool)) = (input["ServerName"].as_str(), input["ToolName"].as_str())
        && !server.is_empty()
        && !tool.is_empty()
    {
        let args = if matches!(server, "harness" | "mode") {
            strip_agy_tool_summary(&input["Arguments"])
        } else if input["Arguments"].is_object() {
            input["Arguments"].clone()
        } else {
            json!({})
        };
        return (format!("mcp__{server}__{tool}"), args);
    }
    if let Some(tool) = name.strip_prefix(AGY_HARNESS_PREFIX).filter(|t| !t.is_empty()) {
        return (format!("{HARNESS_PREFIX}{tool}"), strip_agy_tool_summary(input));
    }
    if let Some(tool) = name.strip_prefix(AGY_MODE_PREFIX).filter(|t| !t.is_empty()) {
        return (format!("{MODE_PREFIX}{tool}"), strip_agy_tool_summary(input));
    }
    (name.to_string(), input.clone())
}

/// A delegate call (Claude Code, Codex, or `agy`) as the own loop names it, when there is an equivalent.
pub fn to_own_loop(raw_name: &str, input: &Value) -> Option<(String, Value)> {
    let name = raw_name.strip_prefix("default_api:").unwrap_or(raw_name);
    if name == "call_mcp_tool" || name.starts_with(AGY_HARNESS_PREFIX) || name.starts_with(AGY_MODE_PREFIX) {
        let (unwrapped, args) = normalize_agy_mcp(name, input);
        if unwrapped != name {
            return to_own_loop(&unwrapped, &args).or(Some((unwrapped, args)));
        }
    }
    if let Some((_, own, args)) = PAIRS.iter().find(|(cc, _, _)| *cc == name) {
        return Some((own.to_string(), renamed(input, args, true)));
    }
    if let Some((_, own, args)) = AGY_PAIRS.iter().find(|(agy, _, _)| *agy == name) {
        return Some((own.to_string(), renamed(input, args, true)));
    }
    if name == "Write" {
        // The own loop's edit with old_text empty writes the whole file.
        return Some(("edit".to_string(), json!({"path": input["file_path"], "old_text": "", "new_text": input["content"]})));
    }
    if name == "write_file" {
        return Some(("edit".to_string(), json!({"path": input["Path"], "old_text": "", "new_text": input["Content"]})));
    }
    // ask_user is the own loop's own tool, without mode__ (CON-200).
    if is_ask_user(name) && name != "ask_user" {
        return Some(("ask_user".to_string(), input.clone()));
    }
    if let Some(rest) = name.strip_prefix(MODE_PREFIX) {
        return Some((format!("mode__{rest}"), input.clone()));
    }
    if let Some(rest) = name.strip_prefix(HARNESS_PREFIX) {
        return Some((rest.to_string(), input.clone()));
    }
    // Codex names an MCP server's tool <server>__<tool>: its mode__<n> is already the own loop's.
    if let Some(rest) = name.strip_prefix(CODEX_HARNESS_PREFIX) {
        return Some((rest.to_string(), input.clone()));
    }
    if raw_name != name {
        return Some((name.to_string(), input.clone()));
    }
    None
}

/// An own-loop (or other delegate's) call as Claude Code names it. A name already Claude Code's stays.
pub fn to_claude_code(raw_name: &str, input: &Value) -> (String, Value) {
    let name = raw_name.strip_prefix("default_api:").unwrap_or(raw_name);
    // Normalize `agy` or Codex calls through the own loop first so cross-delegate moves speak native names.
    if (name == "call_mcp_tool"
        || name == "write_file"
        || name.starts_with(AGY_HARNESS_PREFIX)
        || name.starts_with(AGY_MODE_PREFIX)
        || name.starts_with(CODEX_HARNESS_PREFIX)
        || AGY_PAIRS.iter().any(|(agy, _, _)| *agy == name))
        && let Some((own, own_in)) = to_own_loop(name, input)
    {
        if name == "write_file" {
            return ("Write".to_string(), json!({"file_path": input["Path"], "content": input["Content"]}));
        }
        return to_claude_code(&own, &own_in);
    }
    if let Some((cc, _, args)) = PAIRS.iter().find(|(_, own, _)| *own == name) {
        return (cc.to_string(), renamed(input, args, false));
    }
    if name == "ask_user" {
        return (format!("{MODE_PREFIX}ask_user"), input.clone());
    }
    let claude_codes = name.starts_with("mcp__") || name.chars().next().is_some_and(char::is_uppercase);
    if claude_codes {
        return (name.to_string(), input.clone());
    }
    if let Some(rest) = name.strip_prefix("mode__") {
        return (format!("{MODE_PREFIX}{rest}"), input.clone());
    }
    (format!("{HARNESS_PREFIX}{name}"), input.clone())
}

/// A history call (from the own loop, Claude Code, Codex, or `agy`) as `agy` names and shapes it:
/// built-in file/command tools use `agy`'s PascalCase argument schemas, eagerly loaded `harness`
/// and `mode` tools use `mcp_harness_<tool>` and `mcp_mode_<tool>` (`CON-229`), and external lazy
/// MCP tools use `call_mcp_tool`.
pub fn to_agy(raw_name: &str, input: &Value) -> (String, Value) {
    let name = raw_name.strip_prefix("default_api:").unwrap_or(raw_name);
    if AGY_BUILTINS.contains(&name) {
        return (name.to_string(), input.clone());
    }
    if (name.starts_with(AGY_HARNESS_PREFIX) && name.len() > AGY_HARNESS_PREFIX.len())
        || (name.starts_with(AGY_MODE_PREFIX) && name.len() > AGY_MODE_PREFIX.len())
    {
        let args = if input.is_object() { input.clone() } else { json!({}) };
        return (name.to_string(), args);
    }
    if name == "Write" {
        return ("write_file".to_string(), json!({"Path": input["file_path"], "Content": input["content"], "Overwrite": true}));
    }
    let (own_name, own_input) = to_own_loop(name, input).unwrap_or_else(|| (name.to_string(), input.clone()));
    if own_name == "edit" && own_input["old_text"].as_str().is_some_and(str::is_empty) {
        return ("write_file".to_string(), json!({"Path": own_input["path"], "Content": own_input["new_text"], "Overwrite": true}));
    }
    if let Some((agy, _, args)) = AGY_PAIRS.iter().find(|(_, own, _)| *own == own_name) {
        return (agy.to_string(), renamed(&own_input, args, false));
    }
    let args = if own_input.is_object() { own_input } else { json!({}) };
    if own_name == "ask_user" {
        return (format!("{AGY_MODE_PREFIX}ask_user"), args);
    }
    if let Some(rest) = own_name.strip_prefix("mode__") {
        return (format!("{AGY_MODE_PREFIX}{rest}"), args);
    }
    if let Some(rest) = own_name.strip_prefix("mcp__")
        && let Some((server, tool)) = rest.split_once("__")
    {
        return match server {
            "harness" => (format!("{AGY_HARNESS_PREFIX}{tool}"), args),
            "mode" => (format!("{AGY_MODE_PREFIX}{tool}"), args),
            _ => ("call_mcp_tool".to_string(), json!({"ServerName": server, "ToolName": tool, "Arguments": args})),
        };
    }
    (format!("{AGY_HARNESS_PREFIX}{own_name}"), args)
}

/// Whether a call is ask_user under any adapter's name for it: the own loop's `ask_user`, Claude
/// Code's `mcp__mode__ask_user`, Antigravity's `mcp_mode_ask_user`, Codex's `mode__ask_user` (CON-200).
pub fn is_ask_user(name: &str) -> bool {
    let clean = name.strip_prefix("default_api:").unwrap_or(name);
    matches!(clean, "ask_user" | "mode__ask_user" | "mcp__mode__ask_user" | "mcp_mode_ask_user")
}

/// For an unknown tool's answer: the tool this session has for it, with its arguments.
pub fn unknown_hint(name: &str, offered: &[&str]) -> Option<String> {
    let meant = to_own_loop(name, &Value::Null).map(|(n, _)| n).filter(|n| offered.contains(&n.as_str())).or_else(|| offered.iter().find(|o| o.eq_ignore_ascii_case(name)).map(|o| o.to_string()))?;
    let args = PAIRS.iter().find(|(_, own, _)| *own == meant).map(|(_, _, args)| args.iter().map(|(_, b)| *b).collect::<Vec<_>>().join(", "));
    Some(match args {
        Some(args) => format!("this session's tool for it is {meant} {{{args}}}"),
        None => format!("this session's tool for it is {meant}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_pair_maps_both_ways_with_its_arguments() {
        let cases = [
            ("Read", json!({"file_path": "/p/a.txt"}), "read", json!({"path": "/p/a.txt"})),
            ("Edit", json!({"file_path": "a", "old_string": "x", "new_string": "y"}), "edit", json!({"path": "a", "old_text": "x", "new_text": "y"})),
            ("Bash", json!({"command": "ls", "run_in_background": true}), "shell", json!({"command": "ls", "run_in_background": true})),
            ("Grep", json!({"pattern": "alpha", "path": "src"}), "search", json!({"text": "alpha", "path": "src"})),
            ("WebFetch", json!({"url": "http://x"}), "fetch", json!({"url": "http://x"})),
            ("mcp__harness__journal_add", json!({"body": "b"}), "journal_add", json!({"body": "b"})),
            ("mcp__mode__plan_enter", json!({}), "mode__plan_enter", json!({})),
        ];
        for (cc, cc_in, own, own_in) in cases {
            assert_eq!(to_own_loop(cc, &cc_in), Some((own.to_string(), own_in.clone())), "{cc}");
            assert_eq!(to_claude_code(own, &own_in), (cc.to_string(), cc_in.clone()), "{own}");
        }
    }

    #[test]
    fn what_has_no_word_on_the_other_side() {
        // Write becomes an edit with old_text empty, one way.
        assert_eq!(to_own_loop("Write", &json!({"file_path": "n.txt", "content": "hi"})), Some(("edit".to_string(), json!({"path": "n.txt", "old_text": "", "new_text": "hi"}))));
        // An argument with no equivalent is left out; a name with no row stays.
        assert_eq!(to_own_loop("WebFetch", &json!({"url": "u", "prompt": "summarise"})).unwrap().1, json!({"url": "u"}));
        assert_eq!(to_own_loop("Glob", &json!({"pattern": "*"})), None);
        // Codex's name for a harness tool.
        assert_eq!(to_own_loop("harness__journal_add", &json!({"body": "b"})), Some(("journal_add".to_string(), json!({"body": "b"}))));
        assert_eq!(to_own_loop("read", &json!({"path": "a"})), None, "already the own loop's");
        // Claude Code's own names stay as they are going to Claude Code.
        assert_eq!(to_claude_code("Read", &json!({"file_path": "a"})).0, "Read");
        assert_eq!(to_claude_code("mcp__harness__journal_get", &json!({})).0, "mcp__harness__journal_get");
        assert_eq!(to_claude_code("set_nick", &json!({"nick": "x"})).0, "mcp__harness__set_nick");
    }

    #[test]
    fn ask_user_is_known_by_every_adapters_name() {
        for name in ["ask_user", "mode__ask_user", "mcp__mode__ask_user", "mcp_mode_ask_user", "default_api:mcp_mode_ask_user"] {
            assert!(is_ask_user(name), "{name}");
        }
        assert!(!is_ask_user("mcp__harness__ask_user") && !is_ask_user("mcp_harness_ask_user") && !is_ask_user("AskUserQuestion"));
        assert_eq!(to_own_loop("mcp__mode__ask_user", &json!({"question": "q"})), Some(("ask_user".to_string(), json!({"question": "q"}))));
        assert_eq!(to_own_loop("mcp_mode_ask_user", &json!({"question": "q"})), Some(("ask_user".to_string(), json!({"question": "q"}))));
        assert_eq!(to_own_loop("mode__ask_user", &json!({})).unwrap().0, "ask_user", "Codex's name");
        assert_eq!(to_claude_code("ask_user", &json!({})).0, "mcp__mode__ask_user");
        assert_eq!(to_claude_code("mcp_mode_ask_user", &json!({"question": "q"})), ("mcp__mode__ask_user".to_string(), json!({"question": "q"})));
    }

    #[test]
    fn an_unknown_tool_is_answered_with_the_one_meant() {
        let offered = ["read", "edit", "shell", "journal_add"];
        assert_eq!(unknown_hint("Read", &offered).as_deref(), Some("this session's tool for it is read {path}"));
        assert_eq!(unknown_hint("mcp__harness__journal_add", &offered).as_deref(), Some("this session's tool for it is journal_add"));
        assert_eq!(unknown_hint("SHELL", &offered).as_deref(), Some("this session's tool for it is shell {command, run_in_background}"));
        assert_eq!(unknown_hint("Glob", &offered), None);
        assert_eq!(unknown_hint("read_file", &offered).as_deref(), Some("this session's tool for it is read {path}"));
    }

    #[test]
    fn agy_tools_and_call_mcp_tool_map_across_every_adapter() {
        assert_eq!(to_own_loop("read_file", &json!({"Path": "/p/a.rs", "StartLine": 1})), Some(("read".to_string(), json!({"path": "/p/a.rs"}))));
        assert_eq!(to_own_loop("edit_file", &json!({"Path": "a.rs", "Target": "old", "Replacement": "new"})), Some(("edit".to_string(), json!({"path": "a.rs", "old_text": "old", "new_text": "new"}))));
        assert_eq!(to_own_loop("write_file", &json!({"Path": "b.rs", "Content": "fn main() {}"})), Some(("edit".to_string(), json!({"path": "b.rs", "old_text": "", "new_text": "fn main() {}"}))));
        assert_eq!(to_own_loop("run_command", &json!({"CommandLine": "cargo test", "IsDaemon": false, "WaitMsBeforeAsync": 5000})), Some(("shell".to_string(), json!({"command": "cargo test", "run_in_background": false}))));
        // Native eager `mcp_harness_*` and `mcp_mode_*` calls unwrap, strip Antigravity's synthetic `toolSummary`, and map cleanly across adapters.
        assert_eq!(
            normalize_agy_mcp("mcp_harness_journal_get", &json!({"id": 1, "toolSummary": "Get journal entry 1"})),
            ("mcp__harness__journal_get".to_string(), json!({"id": 1}))
        );
        assert_eq!(normalize_agy_mcp("mcp_harness_journal_add", &json!({"body": "note"})), ("mcp__harness__journal_add".to_string(), json!({"body": "note"})));
        assert_eq!(normalize_agy_mcp("default_api:mcp_harness_journal_get", &json!({"id": 7})), ("mcp__harness__journal_get".to_string(), json!({"id": 7})));
        assert_eq!(normalize_agy_mcp("mcp_mode_plan_enter", &json!({"toolSummary": "Enter plan mode"})), ("mcp__mode__plan_enter".to_string(), json!({})));
        assert_eq!(to_own_loop("mcp_harness_journal_add", &json!({"body": "note", "toolSummary": "Add note"})), Some(("journal_add".to_string(), json!({"body": "note"}))));
        assert_eq!(to_own_loop("mcp_mode_plan_enter", &json!({"toolSummary": "Plan"})), Some(("mode__plan_enter".to_string(), json!({}))));
        assert_eq!(to_claude_code("mcp_harness_journal_add", &json!({"body": "note", "toolSummary": "Add note"})), ("mcp__harness__journal_add".to_string(), json!({"body": "note"})));
        assert_eq!(to_claude_code("mcp_mode_plan_enter", &json!({})), ("mcp__mode__plan_enter".to_string(), json!({})));

        // Legacy / lazy `call_mcp_tool` invocations continue to unwrap identically.
        let mcp_call = json!({"ServerName": "harness", "ToolName": "journal_add", "Arguments": {"body": "note"}});
        assert_eq!(normalize_agy_mcp("call_mcp_tool", &mcp_call), ("mcp__harness__journal_add".to_string(), json!({"body": "note"})));
        assert_eq!(to_own_loop("call_mcp_tool", &mcp_call), Some(("journal_add".to_string(), json!({"body": "note"}))));
        let ask_call = json!({"ServerName": "mode", "ToolName": "ask_user", "Arguments": {"question": "which?"}});
        assert_eq!(to_own_loop("call_mcp_tool", &ask_call), Some(("ask_user".to_string(), json!({"question": "which?"}))));

        assert_eq!(to_agy("Read", &json!({"file_path": "/p/a.rs"})), ("read_file".to_string(), json!({"Path": "/p/a.rs"})));
        assert_eq!(to_agy("Write", &json!({"file_path": "b.rs", "content": "hi"})), ("write_file".to_string(), json!({"Path": "b.rs", "Content": "hi", "Overwrite": true})));
        assert_eq!(to_agy("edit", &json!({"path": "b.rs", "old_text": "", "new_text": "hi"})), ("write_file".to_string(), json!({"Path": "b.rs", "Content": "hi", "Overwrite": true})));
        assert_eq!(to_agy("edit", &json!({"path": "b.rs", "old_text": "a", "new_text": "b"})), ("edit_file".to_string(), json!({"Path": "b.rs", "Target": "a", "Replacement": "b"})));
        assert_eq!(to_agy("Bash", &json!({"command": "ls"})), ("run_command".to_string(), json!({"CommandLine": "ls"})));
        assert_eq!(to_agy("journal_add", &json!({"body": "x"})), ("mcp_harness_journal_add".to_string(), json!({"body": "x"})));
        assert_eq!(to_agy("mcp__harness__journal_get", &json!({"id": 1})), ("mcp_harness_journal_get".to_string(), json!({"id": 1})));
        assert_eq!(to_agy("mode__plan_enter", &json!({})), ("mcp_mode_plan_enter".to_string(), json!({})));
        assert_eq!(to_agy("mcp__mode__plan_exit", &json!({"plan": "p"})), ("mcp_mode_plan_exit".to_string(), json!({"plan": "p"})));
        assert_eq!(to_agy("ask_user", &json!({"question": "q"})), ("mcp_mode_ask_user".to_string(), json!({"question": "q"})));

        assert_eq!(to_claude_code("read_file", &json!({"Path": "a.rs"})), ("Read".to_string(), json!({"file_path": "a.rs"})));
        assert_eq!(to_claude_code("write_file", &json!({"Path": "a.rs", "Content": "hi"})), ("Write".to_string(), json!({"file_path": "a.rs", "content": "hi"})));
        assert_eq!(to_claude_code("run_command", &json!({"CommandLine": "ls"})), ("Bash".to_string(), json!({"command": "ls"})));
        assert_eq!(to_claude_code("call_mcp_tool", &mcp_call), ("mcp__harness__journal_add".to_string(), json!({"body": "note"})));

        // External MCP tools (e.g. Claude Code's `rea` and enabled plugins) round-trip across agy, claude-code and the own loop.
        for (canonical, server, tool, args) in [
            ("mcp__rea__list_architectures", "rea", "list_architectures", json!({"filter": "x86"})),
            ("mcp__plugin_chrome-devtools-mcp_chrome-devtools__list_pages", "plugin_chrome-devtools-mcp_chrome-devtools", "list_pages", json!({})),
        ] {
            let agy_form = json!({"ServerName": server, "ToolName": tool, "Arguments": args});
            assert_eq!(normalize_agy_mcp("call_mcp_tool", &agy_form), (canonical.to_string(), args.clone()));
            assert_eq!(to_agy(canonical, &args), ("call_mcp_tool".to_string(), agy_form.clone()));
            assert_eq!(to_claude_code("call_mcp_tool", &agy_form), (canonical.to_string(), args.clone()));
            assert_eq!(to_own_loop("call_mcp_tool", &agy_form), Some((canonical.to_string(), args.clone())));
        }
    }
}
