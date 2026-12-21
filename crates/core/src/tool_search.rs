//! Deferred tools and tool_search (CON-201, journal#1663). A deferred tool, an MCP server's, is
//! not in a request until the conversation has found it or called it: rea alone lists ~208k
//! tokens of schemas (journal#1662). tool_search finds them, as Claude Code's ToolSearch does.
//!
//! What a conversation has found is worked out again from its history, every search being run
//! again over the same tools, so a resumed conversation keeps its tools without a store of its own.

use harness_api::{Content, Message, ToolSpec};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const SEARCH_TOOL: &str = "tool_search";
/// How many tools a keyword search gives when it is not told.
const DEFAULT_RESULTS: usize = 5;
/// Above this count per MCP server, summarize the server instead of dumping every name inline
/// so small local models (Ollama) are not flooded with thousands of tokens of tool names.
const INLINE_SERVER_TOOL_CAP: usize = 40;

/// tool_search's spec: what it does, and the name of every deferred tool, by server.
pub fn spec(deferred: &[ToolSpec]) -> ToolSpec {
    let mut by_server: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for t in deferred {
        let (server, tool) = match t.name.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) {
            Some((server, tool)) => (format!("mcp__{server}__"), tool.to_string()),
            None => (String::new(), t.name.clone()),
        };
        by_server.entry(server).or_default().push(tool);
    }
    let names: String = by_server
        .iter()
        .map(|(server, tools)| {
            if tools.len() > INLINE_SERVER_TOOL_CAP {
                let sample: Vec<&str> = tools.iter().take(12).map(String::as_str).collect();
                format!(
                    "\n- {server} ({} tools, e.g. {}, ... — search by keywords with tool_search)",
                    tools.len(),
                    sample.join(", ")
                )
            } else {
                format!("\n- {server}: {}", tools.join(", "))
            }
        })
        .collect();
    ToolSpec {
        name: SEARCH_TOOL.into(),
        description: format!(
            "Find tools that are not loaded yet and load them: they are usable from then on. Query \"select:<name>,<name>\" loads those tools by their full names; keywords find tools by name and description, best first. Answers with each tool's name, description and input schema; then call it by its name. Not loaded yet, each name being the prefix and the tool:{names}"
        ),
        schema: json!({"type": "object", "properties": {"query": {"type": "string", "description": "\"select:<name>,<name>\", or keywords."}, "max_results": {"type": "integer", "description": "How many tools keywords give, 5 if not said."}}, "required": ["query"]}),
    }
}

/// Platform-specialized tool name tokens penalized when not explicitly requested in the query,
/// so e.g. Windows PE queries rank `inspect_signature` / `inspect_pe_resources` above `inspect_apk_signature`.
const PLATFORM_GROUPS: &[&[&str]] = &[
    &["apk", "android", "adb", "jeb", "apktool"],
    &["ios", "ipa", "macho", "objc", "swift", "apple", "dylib", "plist"],
    &["harmony"],
    &["firmware"],
    &["evm"],
];

fn has_unrequested_platform_tag(tool_name_lower: &str, query_lower: &str) -> bool {
    let name_tokens: Vec<&str> = tool_name_lower.split('_').filter(|s| !s.is_empty()).collect();
    for group in PLATFORM_GROUPS {
        let tool_in_group = group.iter().any(|tag| name_tokens.contains(tag));
        if tool_in_group {
            let query_wants_group = group.iter().any(|tag| query_lower.contains(tag));
            if !query_wants_group {
                return true;
            }
        }
    }
    false
}

/// The tools a query finds among `deferred`.
pub fn search<'a>(deferred: &'a [ToolSpec], input: &Value) -> Vec<&'a ToolSpec> {
    let query = input["query"].as_str().unwrap_or_default().trim();
    if let Some(names) = query.strip_prefix("select:") {
        // A name as the description groups it, `mcp__rea__: tool`, is read as `mcp__rea__tool`: a
        // small model copies the grouping (gemma4:e2b did, journal#1670).
        let wanted: Vec<String> = names.split(',').map(|n| n.trim().replace("__:", "__").replace(' ', "")).filter(|n| !n.is_empty()).collect();
        return wanted.iter().filter_map(|w| deferred.iter().find(|t| t.name == *w).or_else(|| deferred.iter().find(|t| t.name.ends_with(&format!("__{w}"))))).collect();
    }
    let max = input["max_results"].as_u64().map_or(DEFAULT_RESULTS, |m| m.clamp(1, 50) as usize);
    let query_lower = query.to_lowercase();
    let terms: Vec<String> = query_lower.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()).map(String::from).collect();
    let mut scored: Vec<(i32, &ToolSpec)> = deferred
        .iter()
        .filter_map(|t| {
            let (name, description) = (t.name.to_lowercase(), t.description.to_lowercase());
            let base: i32 = terms
                .iter()
                .map(|term| if name.contains(term.as_str()) { 4 } else if description.contains(term.as_str()) { 1 } else { 0 })
                .sum();
            if base == 0 {
                return None;
            }
            let adjusted = if has_unrequested_platform_tag(&name, &query_lower) {
                (base - 3).max(1)
            } else {
                base
            };
            Some((adjusted, t))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    scored.into_iter().take(max).map(|(_, t)| t).collect()
}

/// tool_search's answer.
pub fn answer(found: &[&ToolSpec]) -> String {
    if found.is_empty() {
        return "No tool matched. Try other keywords, or select:<name> with a name from tool_search's description.".into();
    }
    let tools: Vec<Value> = found.iter().map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.schema})).collect();
    format!("Loaded; call them by name.\n{}", json!(tools))
}

/// The deferred tools a conversation has found or called.
pub fn found(messages: &[Message], deferred: &[ToolSpec]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for message in messages {
        for content in &message.content {
            if let Content::ToolUse { name, input, .. } = content {
                if name == SEARCH_TOOL {
                    names.extend(search(deferred, input).into_iter().map(|t| t.name.clone()));
                } else if deferred.iter().any(|t| &t.name == name) {
                    names.insert(name.clone());
                }
            }
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str, description: &str) -> ToolSpec {
        ToolSpec { name: name.into(), description: description.into(), schema: json!({"type": "object"}) }
    }

    #[test]
    fn select_and_keywords_find_and_history_remembers() {
        let deferred = [tool("mcp__rea__list_architectures", "Lists the CPU architectures"), tool("mcp__rea__open_binary", "Opens a binary"), tool("mcp__web__open_page", "Opens a page in a browser")];
        let s = spec(&deferred);
        assert!(s.description.contains("- mcp__rea__: list_architectures, open_binary") && s.description.contains("- mcp__web__: open_page"), "{}", s.description);
        let names = |input: Value| search(&deferred, &input).iter().map(|t| t.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(json!({"query": "select:mcp__web__open_page, list_architectures, nope"})), ["mcp__web__open_page", "mcp__rea__list_architectures"]);
        assert_eq!(names(json!({"query": "select:mcp__rea__:list_architectures, mcp__web__: open_page"})), ["mcp__rea__list_architectures", "mcp__web__open_page"], "the description's grouping, copied");
        assert_eq!(names(json!({"query": "open browser"})), ["mcp__web__open_page", "mcp__rea__open_binary"], "a name and a description beat a name");
        assert_eq!(names(json!({"query": "open", "max_results": 1})).len(), 1);
        assert!(names(json!({"query": "zzz"})).is_empty());
        assert!(answer(&[]).starts_with("No tool matched"));
        assert!(answer(&search(&deferred, &json!({"query": "select:open_binary"}))).contains("\"input_schema\""));
        let said = Message { role: harness_api::Role::Assistant, content: vec![Content::ToolUse { id: "1".into(), name: SEARCH_TOOL.into(), input: json!({"query": "select:open_binary"}) }, Content::ToolUse { id: "2".into(), name: "mcp__web__open_page".into(), input: json!({}) }, Content::ToolUse { id: "3".into(), name: "read".into(), input: json!({}) }] };
        assert_eq!(found(&[said], &deferred).into_iter().collect::<Vec<_>>(), ["mcp__rea__open_binary", "mcp__web__open_page"]);

        // Large MCP server (>40 tools like REA) is summarized concisely instead of dumping every name.
        let many: Vec<ToolSpec> = (0..55).map(|i| tool(&format!("mcp__rea__tool_{i:02}"), "RE tool")).collect();
        let compact = spec(&many);
        assert!(compact.description.contains("mcp__rea__ (55 tools, e.g."), "{}", compact.description);
        assert!(!compact.description.contains("tool_54"), "{}", compact.description);
    }

    #[test]
    fn platform_ranking_deprioritizes_unrequested_mobile_tools_and_compaction_slice_evicts_old() {
        let deferred = [
            tool("mcp__rea__inspect_apk_signature", "Inspect APK signature"),
            tool("mcp__rea__inspect_signature", "Inspect binary Authenticode or code signature"),
            tool("mcp__rea__inspect_pe_resources", "Inspect Windows PE resources"),
            tool("mcp__rea__open_binary", "Opens a binary"),
        ];
        // Generic PE query must rank generic/PE tools above APK tool.
        let hits: Vec<String> = search(&deferred, &json!({"query": "signature resource open_binary"}))
            .into_iter()
            .map(|t| t.name.clone())
            .collect();
        assert_ne!(hits[0], "mcp__rea__inspect_apk_signature", "APK tool must not rank first: {hits:?}");
        assert_eq!(hits.last().map(String::as_str), Some("mcp__rea__inspect_apk_signature"), "{hits:?}");

        // Explicit APK query still ranks APK tool first.
        let apk_hits: Vec<String> = search(&deferred, &json!({"query": "apk signature"}))
            .into_iter()
            .map(|t| t.name.clone())
            .collect();
        assert_eq!(apk_hits[0], "mcp__rea__inspect_apk_signature", "{apk_hits:?}");

        // Compaction eviction: slicing messages from compacted_upto drops earlier tool_search loads.
        let old_msg = Message {
            role: harness_api::Role::Assistant,
            content: vec![Content::ToolUse {
                id: "1".into(),
                name: SEARCH_TOOL.into(),
                input: json!({"query": "select:inspect_apk_signature"}),
            }],
        };
        let new_msg = Message {
            role: harness_api::Role::Assistant,
            content: vec![Content::ToolUse {
                id: "2".into(),
                name: SEARCH_TOOL.into(),
                input: json!({"query": "select:open_binary"}),
            }],
        };
        let all = [old_msg, new_msg];
        assert_eq!(found(&all[1..], &deferred).into_iter().collect::<Vec<_>>(), ["mcp__rea__open_binary"]);
    }
}
