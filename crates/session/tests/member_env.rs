//! CON-225 as amended (journal#2216 p.1, todo journal#2217): on a shared daemon a member's window
//! sends no environment, and its sessions run on that member's own server profile, given by the
//! host's member environment; never another member's or the daemon's own. A local window keeps
//! the environment it sends, as before.
#![cfg(all(unix, feature = "claude-code"))]

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use harness_session::*;
use serde_json::json;

mod common;
use common::*;

/// A Claude Code that answers with the Claude Code folder it was started in.
const FAKE_CLAUDE: &str = r#"#!/usr/bin/env python3
import json, os, sys, uuid
print(json.dumps({"type": "system", "subtype": "init", "session_id": str(uuid.uuid4()), "model": "fake"}), flush=True)
for line in sys.stdin:
    reply = "dir=" + os.environ.get("CLAUDE_CONFIG_DIR", "none") + " key=" + os.environ.get("ANTHROPIC_API_KEY", "none")
    print(json.dumps({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": reply}}}), flush=True)
    print(json.dumps({"type": "result", "is_error": False, "stop_reason": "end_turn", "total_cost_usd": 0.0, "usage": {}}), flush=True)
"#;

#[test]
fn each_members_sessions_run_on_their_own_profile() {
    use harness_session::remote::{DaemonHost, MakeHost, MemberEnv};
    let data = temp_dir("member-env-data");
    let home = temp_dir("member-env-home");
    let fake = format!("{home}/claude-fake");
    std::fs::write(&fake, FAKE_CLAUDE).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = || {
        let mut s = Settings { provider: "claude-code".into(), model: "m".into(), ..Default::default() };
        s.providers.insert("claude-code".into(), json!({"kind": "claude-code", "binary": fake}));
        s
    };

    let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    let host = DaemonHost::new(std::path::Path::new(&data), make_host);
    // As the program gives it: the member's profile folder over the daemon's own environment.
    let profiles = format!("{home}/profiles");
    let member_env: MemberEnv = Arc::new(move |member: &str| {
        let mut env = harness_session::this_environment();
        env.insert("CLAUDE_CONFIG_DIR".into(), format!("{profiles}/{member}/claude"));
        env.remove("ANTHROPIC_API_KEY");
        Ok(env)
    });
    host.with_member_env(member_env);
    daemon.host_conversations(host);
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    let op = |window: &str, op: serde_json::Value| {
        let mut op = op;
        op["window"] = json!(window);
        client.conversation_op(&op).unwrap()
    };
    // The answer a window's first message gets.
    let answer = |window: &str| {
        let (mut after, mut text, end) = (0, String::new(), Instant::now() + Duration::from_secs(20));
        while !text.contains("dir=") && Instant::now() < end {
            for event in client.conversation_events(window, after).unwrap() {
                after = event["seq"].as_u64().unwrap();
                if let Some(t) = event["event"]["entry"]["event"]["text"].as_str() {
                    text.push_str(t);
                }
                text.push_str(&event.to_string());
            }
        }
        text
    };

    // Two members' windows send no environment, as a window on a shared daemon does.
    for (window, member) in [("conv-1-alice", "alice"), ("conv-2-bob", "bob")] {
        let root = temp_dir(&format!("member-env-{member}"));
        op(window, json!({"op": "open", "root": root, "settings": settings(), "env": null, "member": member}));
        op(window, json!({"op": "prompt", "tab": 1, "text": "where am I?"}));
    }
    let (alice, bob) = (answer("conv-1-alice"), answer("conv-2-bob"));
    assert!(alice.contains(&format!("dir={home}/profiles/alice/claude")), "alice's own profile: {alice}");
    assert!(bob.contains(&format!("dir={home}/profiles/bob/claude")), "bob's own profile: {bob}");
    assert!(!alice.contains("profiles/bob") && !bob.contains("profiles/alice"), "never another member's");

    // A local window keeps the environment it sends.
    let root = temp_dir("member-env-local");
    let mut env = harness_session::this_environment();
    env.insert("CLAUDE_CONFIG_DIR".into(), format!("{home}/own-claude"));
    op("conv-3-local", json!({"op": "open", "root": root, "settings": settings(), "env": env}));
    op("conv-3-local", json!({"op": "prompt", "tab": 1, "text": "and me?"}));
    let local = answer("conv-3-local");
    assert!(local.contains(&format!("dir={home}/own-claude")), "a local window's own environment: {local}");
    daemon.shut_down();
}

#[test]
fn a_member_with_no_profiles_to_run_on_is_refused() {
    use harness_session::remote::{DaemonHost, MakeHost};
    let data = temp_dir("member-none-data");
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    daemon.host_conversations(DaemonHost::new(std::path::Path::new(&data), make_host));
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    let root = temp_dir("member-none-root");
    // Never the daemon's own sign-in instead.
    let refused = client.conversation_op(&json!({"window": "conv-9-alice", "op": "open", "root": root, "settings": settings_plain(), "env": null, "member": "alice"}));
    assert!(refused.is_err_and(|e| e.contains("no profiles")), "refused, not run on the daemon's own sign-in");
    daemon.shut_down();
}

fn settings_plain() -> Settings {
    Settings { provider: "anthropic".into(), model: "m".into(), ..Default::default() }
}
