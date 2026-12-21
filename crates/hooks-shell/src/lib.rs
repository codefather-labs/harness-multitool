//! A hook that runs a shell command (IF-6, CON-201, journal#1607, journal#1660).
//!
//! The command sees `HOOK_EVENT`, `HOOK_INPUT` (Claude Code-compatible JSON, also piped on stdin
//! on Unix), and for tool/prompt events `HOOK_CALL` / `HOOK_PROMPT`.
//! - Exit 0: if stdout is Claude Code JSON (`decision: "block"` / `continue: false` -> veto;
//!   `hookSpecificOutput.additionalContext` / `additionalContext` / `systemMessage` -> context),
//!   otherwise its stdout lines join the agent's context.
//! - Exit 2: a veto, with stderr as the reason.
//! - Anything else: failed, and it blocks nothing.

use std::rc::Rc;

use harness_api::event::{HookOutcome, HookPointKind};
use harness_api::platform::Process;
use harness_api::*;
use serde_json::{Value, json};

pub struct ShellHook {
    name: String,
    on: Option<HookPointKind>,
    matcher: Option<String>,
    command: String,
    root: String,
    process: Option<Rc<dyn Process>>,
}

/// The event name in the configuration.
pub fn point_kind(name: &str) -> Option<HookPointKind> {
    Some(match name {
        "SessionStart" => HookPointKind::SessionStart,
        "SessionResume" => HookPointKind::SessionResume,
        "UserPromptSubmit" => HookPointKind::UserPromptSubmit,
        "PreToolUse" => HookPointKind::PreToolUse,
        "PostToolUse" => HookPointKind::PostToolUse,
        "Stop" => HookPointKind::Stop,
        "PostCompact" => HookPointKind::PostCompact,
        "PlanEnter" => HookPointKind::PlanEnter,
        "StepDebugEnter" => HookPointKind::StepDebugEnter,
        _ => return None,
    })
}

/// Matches a tool name against a Claude Code-style matcher (`""` / `"*"` = any, `"Edit|Write"` = any alternative).
pub fn matcher_matches(matcher: &str, tool_name: &str) -> bool {
    let m = matcher.trim();
    if m.is_empty() || m == "*" || m == ".*" {
        return true;
    }
    m.split('|').any(|part| {
        let p = part.trim();
        !p.is_empty() && (p == "*" || tool_name.eq_ignore_ascii_case(p) || tool_name.contains(p))
    })
}

impl ShellHook {
    /// `event: None` runs on every event.
    pub fn new(name: &str, event: Option<HookPointKind>, command: &str, root: &str, process: Option<Rc<dyn Process>>) -> Self {
        ShellHook {
            name: name.to_string(),
            on: event,
            matcher: None,
            command: command.to_string(),
            root: root.to_string(),
            process,
        }
    }

    pub fn with_matcher(mut self, matcher: Option<String>) -> Self {
        self.matcher = matcher.filter(|m| !m.trim().is_empty());
        self
    }
}

fn parse_stdout(stdout: &str) -> HookOutcome {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return HookOutcome::Ok;
    }
    if trimmed.starts_with('{')
        && let Ok(v) = serde_json::from_str::<Value>(trimmed)
        && v.is_object()
    {
        if v["decision"].as_str().is_some_and(|d| d.eq_ignore_ascii_case("block")) || v["continue"] == false {
            let reason = v["reason"]
                .as_str()
                .or_else(|| v["stopReason"].as_str())
                .unwrap_or("blocked by hook")
                .to_string();
            return HookOutcome::Blocked { reason };
        }
        let ctx = v["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .or_else(|| v["additionalContext"].as_str())
            .or_else(|| v["systemMessage"].as_str());
        if let Some(text) = ctx.filter(|s| !s.trim().is_empty()) {
            return HookOutcome::Context { lines: text.lines().map(str::to_string).collect() };
        }
        return HookOutcome::Ok;
    }
    let lines: Vec<String> = stdout.lines().map(str::to_string).collect();
    if lines.is_empty() { HookOutcome::Ok } else { HookOutcome::Context { lines } }
}

/// Normalizes Windows PowerShell `-File "C:\path\without\spaces.ps1"` commands so `cmd /C`
/// does not pass literal quotes into PowerShell's `-File` parser (`Illegal characters in path`).
pub fn normalize_windows_command(command: &str) -> String {
    let lower = command.trim_start().to_ascii_lowercase();
    if !(lower.starts_with("powershell") || lower.starts_with("pwsh")) {
        return command.to_string();
    }
    let mut out = String::with_capacity(command.len());
    let mut rest = command;
    while let Some(idx) = rest.to_ascii_lowercase().find("-file \"") {
        out.push_str(&rest[..idx + 6]);
        let after_quote = &rest[idx + 7..];
        if let Some(end_q) = after_quote.find('"') {
            let path = &after_quote[..end_q];
            if !path.contains(' ') {
                out.push_str(path);
            } else {
                out.push('"');
                out.push_str(path);
                out.push('"');
            }
            rest = &after_quote[end_q + 1..];
        } else {
            out.push('"');
            rest = after_quote;
            break;
        }
    }
    out.push_str(rest);
    out
}

impl Hook for ShellHook {
    fn name(&self) -> &str {
        &self.name
    }

    fn applies(&self, point: &HookPoint<'_>) -> bool {
        if !self.on.is_none_or(|on| on == point.kind()) {
            return false;
        }
        if let Some(matcher) = &self.matcher {
            match point {
                HookPoint::PreToolUse { call } | HookPoint::PostToolUse { call, .. } => {
                    return matcher_matches(matcher, &call.name);
                }
                _ => {}
            }
        }
        true
    }

    fn run<'a>(&'a self, point: &'a HookPoint<'a>) -> BoxFuture<'a, HookOutcome> {
        Box::pin(async move {
            let Some(process) = &self.process else {
                return HookOutcome::Failed { message: "this platform has no processes".into() };
            };
            let event_name = format!("{:?}", point.kind());
            let mut env = vec![("HOOK_EVENT".to_string(), event_name.clone())];
            let payload = match point {
                HookPoint::PreToolUse { call } | HookPoint::PostToolUse { call, .. } => {
                    env.push(("HOOK_CALL".to_string(), json!({"name": call.name, "input": call.input}).to_string()));
                    json!({
                        "hook_event_name": event_name,
                        "cwd": self.root,
                        "tool_name": call.name,
                        "tool_input": call.input,
                    })
                }
                HookPoint::UserPromptSubmit { text } => {
                    env.push(("HOOK_PROMPT".to_string(), text.to_string()));
                    json!({
                        "hook_event_name": event_name,
                        "cwd": self.root,
                        "prompt": text,
                    })
                }
                _ => json!({
                    "hook_event_name": event_name,
                    "cwd": self.root,
                }),
            };
            env.push(("HOOK_INPUT".to_string(), payload.to_string()));
            #[cfg(unix)]
            let result = {
                env.push(("HOOK_CMD".to_string(), self.command.clone()));
                process.run(r#"printf '%s' "$HOOK_INPUT" | sh -c "$HOOK_CMD""#, Some(&self.root), &env).await
            };
            #[cfg(not(unix))]
            let result = {
                let normalized = normalize_windows_command(&self.command);
                process.run(&normalized, Some(&self.root), &env).await
            };
            match result {
                Ok(out) => match out.code {
                    Some(0) => parse_stdout(&out.stdout),
                    Some(2) => HookOutcome::Blocked { reason: out.stderr.trim().to_string() },
                    code => HookOutcome::Failed { message: format!("exit {}: {}", code.map_or("none".to_string(), |c| c.to_string()), out.stderr.trim()) },
                },
                Err(e) => HookOutcome::Failed { message: e.to_string() },
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matcher_handles_wildcards_and_alternatives() {
        assert!(matcher_matches("*", "Bash"));
        assert!(matcher_matches("", "Edit"));
        assert!(matcher_matches("Edit|Write", "Edit"));
        assert!(matcher_matches("Edit|Write", "Write"));
        assert!(!matcher_matches("Edit|Write", "Read"));
        assert!(matcher_matches("bash", "Bash"));
    }

    #[test]
    fn stdout_parses_plain_lines_and_claude_code_json() {
        assert_eq!(parse_stdout("hello\nworld\n"), HookOutcome::Context { lines: vec!["hello".into(), "world".into()] });
        assert_eq!(
            parse_stdout(r#"{"hookSpecificOutput":{"additionalContext":"remember CON-100"}}"#),
            HookOutcome::Context { lines: vec!["remember CON-100".into()] }
        );
        assert_eq!(
            parse_stdout(r#"{"decision":"block","reason":"forbidden tool"}"#),
            HookOutcome::Blocked { reason: "forbidden tool".into() }
        );
        assert_eq!(parse_stdout("{}"), HookOutcome::Ok);
    }

    #[test]
    fn windows_powershell_file_quotes_are_normalized() {
        let raw = r#"powershell -NoProfile -ExecutionPolicy Bypass -File "C:\Users\madwh\.claude\hooks\harness-selfcheck-reminder.ps1""#;
        assert_eq!(
            normalize_windows_command(raw),
            r"powershell -NoProfile -ExecutionPolicy Bypass -File C:\Users\madwh\.claude\hooks\harness-selfcheck-reminder.ps1"
        );
        let spaced = r#"powershell -File "C:\Program Files\hook.ps1""#;
        assert_eq!(normalize_windows_command(spaced), spaced);
    }
}
