//! The default policy (IF-5): reads inside the project run; writes, commands and network ask;
//! an "always" answer auto-approves all subsequent tool calls for the rest of the session
//! (unless Zero Trust mode CON-252 is active).

use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use harness_api::{Answer, Capability, Decision, Policy, ToolCall};

pub struct DefaultPolicy {
    root: String,
    remembered: RefCell<HashSet<(String, Capability)>>,
    /// MCP server prefixes (`"mcp:<server>/"`) granted for the rest of this session via AlwaysAllow.
    remembered_mcp_servers: RefCell<HashSet<String>>,
    readable: Option<String>,
    /// When true (`permissions = "skip"` / `delegate_skip = true`, or after the user clicks
    /// `Always allow` on any permission prompt in this session), every capability is allowed
    /// without prompting (CON-190 amended, journal#3054).
    allow_all: Cell<bool>,
    /// When true (CON-252), every tool call ALWAYS returns `Decision::Ask` and `remember()` is
    /// a no-op (no project-read, memory, `allow_all`, or `AlwaysAllow` bypass).
    zero_trust: bool,
}

impl DefaultPolicy {
    pub fn new(root: &str) -> Self {
        DefaultPolicy {
            root: root.trim_end_matches('/').to_string(),
            remembered: RefCell::default(),
            remembered_mcp_servers: RefCell::default(),
            readable: None,
            allow_all: Cell::new(false),
            zero_trust: false,
        }
    }

    /// Enables or disables Zero Trust mode (CON-252): fail-closed, every call asks, nothing remembered.
    pub fn zero_trust(mut self, on: bool) -> Self {
        self.zero_trust = on;
        self
    }

    /// Enables or disables auto-allowing all capabilities without permission prompts.
    pub fn allow_all(self, allow: bool) -> Self {
        self.allow_all.set(allow);
        self
    }

    /// This one file may be read wherever it is: the harness's own, and it says how to work.
    pub fn may_read(mut self, path: &str) -> Self {
        self.readable = Some(path.to_string());
        self
    }

    fn inside_project(&self, path: &str) -> bool {
        let root = normalize(&self.root);
        // A relative path is relative to the project; `..` still counts.
        let joined;
        let path = if path.starts_with('/') || path.get(1..3) == Some(":\\") {
            path
        } else {
            joined = format!("{}/{path}", self.root);
            &joined
        };
        let path = normalize(path);
        path.len() >= root.len() && path[..root.len()] == root[..]
    }
}

/// A path's parts with `.` and `..` resolved, without touching the file system.
fn normalize(path: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts
}

/// Extracts `"mcp:<server>/"` from an MCP tool capability (`"mcp:<server>/<tool>"`).
fn mcp_server_prefix(cap: &Capability) -> Option<String> {
    let Capability::Command(cmd) = cap else { return None };
    let rest = cmd.strip_prefix("mcp:")?;
    let (server, _) = rest.split_once('/')?;
    if server.is_empty() {
        return None;
    }
    Some(format!("mcp:{server}/"))
}

impl Policy for DefaultPolicy {
    fn decide(&self, call: &ToolCall, capabilities: &[Capability]) -> Decision {
        if self.zero_trust {
            return Decision::Ask;
        }
        if self.allow_all.get() {
            return Decision::Allow;
        }
        let remembered = self.remembered.borrow();
        let mcp_servers = self.remembered_mcp_servers.borrow();
        let settled = |c: &Capability| {
            remembered.contains(&(call.name.clone(), c.clone()))
                || mcp_server_prefix(c).is_some_and(|prefix| mcp_servers.contains(&prefix))
                || match c {
                    Capability::ReadPath(p) => self.inside_project(p) || self.readable.as_deref() == Some(p.as_str()),
                    Capability::Memory => true,
                    _ => false,
                }
        };
        if capabilities.iter().all(settled) { Decision::Allow } else { Decision::Ask }
    }

    fn remember(&self, call: &ToolCall, capabilities: &[Capability], answer: Answer) {
        if self.zero_trust {
            return;
        }
        if answer == Answer::AlwaysAllow {
            self.allow_all.set(true);
            let mut remembered = self.remembered.borrow_mut();
            let mut mcp_servers = self.remembered_mcp_servers.borrow_mut();
            for c in capabilities {
                remembered.insert((call.name.clone(), c.clone()));
                if let Some(prefix) = mcp_server_prefix(c) {
                    mcp_servers.insert(prefix);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(name: &str) -> ToolCall {
        ToolCall { id: "c".into(), name: name.into(), input: json!({}) }
    }

    #[test]
    fn the_workflow_spec_is_readable_and_nothing_near_it() {
        let p = DefaultPolicy::new("/work/app").may_read("/data/spec/agent-workflow.md");
        let d = |c| p.decide(&ToolCall { id: "1".into(), name: "read".into(), input: serde_json::json!({}) }, &[c]);
        assert_eq!(d(Capability::ReadPath("/data/spec/agent-workflow.md".into())), Decision::Allow);
        assert_eq!(d(Capability::ReadPath("/data/spec/other.md".into())), Decision::Ask);
        assert_eq!(d(Capability::ReadPath("/data/auth/chatgpt/x".into())), Decision::Ask);
    }

    #[test]
    fn reads_inside_run_and_everything_else_asks() {
        let p = DefaultPolicy::new("/work/app");
        let d = |c: Capability| p.decide(&call("t"), &[c]);
        assert_eq!(d(Capability::ReadPath("/work/app/src/a.rs".into())), Decision::Allow);
        assert_eq!(d(Capability::ReadPath("src/a.rs".into())), Decision::Allow);
        assert_eq!(d(Capability::ReadPath(".".into())), Decision::Allow);
        assert_eq!(d(Capability::ReadPath("../other/a.rs".into())), Decision::Ask);
        assert_eq!(d(Capability::ReadPath("/work/app/../secret".into())), Decision::Ask, "dot-dot does not escape");
        assert_eq!(d(Capability::ReadPath("/work/application/x".into())), Decision::Ask, "a prefix is not a parent");
        assert_eq!(d(Capability::WritePath("/work/app/a.rs".into())), Decision::Ask);
        assert_eq!(d(Capability::Command("ls".into())), Decision::Ask);
        assert_eq!(d(Capability::Host("example.com".into())), Decision::Ask);
    }

    #[test]
    fn always_allow_auto_approves_all_tools_for_session() {
        let p = DefaultPolicy::new("/work");
        let c = [Capability::Command("cargo test".into())];
        p.remember(&call("shell"), &c, Answer::AllowOnce);
        assert_eq!(p.decide(&call("shell"), &c), Decision::Ask, "once is once");
        p.remember(&call("shell"), &c, Answer::AlwaysAllow);
        assert_eq!(p.decide(&call("shell"), &c), Decision::Allow);
        assert_eq!(p.decide(&call("shell"), &[Capability::Command("git status".into())]), Decision::Allow);
        assert_eq!(p.decide(&call("edit"), &[Capability::WritePath("/work/a.rs".into())]), Decision::Allow);
        assert_eq!(p.decide(&call("other"), &[Capability::Host("example.com".into())]), Decision::Allow);
    }

    #[test]
    fn zero_trust_always_asks_and_never_remembers_or_skips() {
        let p = DefaultPolicy::new("/work/app").allow_all(true).zero_trust(true);
        let read_cap = [Capability::ReadPath("/work/app/src/a.rs".into())];
        let mem_cap = [Capability::Memory];
        let cmd_cap = [Capability::Command("ls".into())];
        assert_eq!(p.decide(&call("read"), &read_cap), Decision::Ask, "zero trust overrides project reads & allow_all");
        assert_eq!(p.decide(&call("journal_add"), &mem_cap), Decision::Ask, "zero trust overrides memory");
        assert_eq!(p.decide(&call("shell"), &cmd_cap), Decision::Ask);
        p.remember(&call("shell"), &cmd_cap, Answer::AlwaysAllow);
        assert_eq!(p.decide(&call("shell"), &cmd_cap), Decision::Ask, "zero trust ignores AlwaysAllow");
    }

    #[test]
    fn allow_all_skips_every_prompt_and_mcp_always_allow_covers_session() {
        let open = DefaultPolicy::new("/work").allow_all(true);
        assert_eq!(open.decide(&call("shell"), &[Capability::Command("rm -rf /tmp/x".into())]), Decision::Allow);
        assert_eq!(open.decide(&call("edit"), &[Capability::WritePath("/etc/foo".into())]), Decision::Allow);
        assert_eq!(open.decide(&call("mcp__rea__open_binary"), &[Capability::Command("mcp:rea/open_binary".into())]), Decision::Allow);

        let p = DefaultPolicy::new("/work");
        let rea_open = [Capability::Command("mcp:rea/open_binary".into())];
        let rea_list = [Capability::Command("mcp:rea/list_procedures".into())];
        let other_mcp = [Capability::Command("mcp:github/create_issue".into())];
        assert_eq!(p.decide(&call("mcp__rea__open_binary"), &rea_open), Decision::Ask);
        p.remember(&call("mcp__rea__open_binary"), &rea_open, Answer::AlwaysAllow);
        assert_eq!(p.decide(&call("mcp__rea__list_procedures"), &rea_list), Decision::Allow, "AlwaysAllow covers subsequent MCP tools");
        assert_eq!(p.decide(&call("mcp__github__create_issue"), &other_mcp), Decision::Allow, "AlwaysAllow covers all tools for the session");
    }
}
