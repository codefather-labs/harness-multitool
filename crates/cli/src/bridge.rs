//! Local JSON-over-HTTP and single-shot CLI RPC bridge exposing `harness-desktop-bridge`
//! (CON-255): lets Android Ultimatool (and any external frontend) run on the exact same
//! Rust backend as Desktop Ultimatool and Multitool TUI inside embedded Debian 13.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use harness_desktop_bridge::{
    BridgeContext, ChatSendRequest, CommsAdminSettingsPatch, CreateHookRequest, RouterRule,
    SettingsDefaultsPatch, authorized_models, callback_approve_and_subscribe, chat_answer,
    chat_attach, chat_delete_session, chat_dump_zip, chat_poll_events_wait, chat_send, chat_stop,
    daemon_ngrok_op, daemon_pair_info, daemon_status, dashboard_tunnel_action, graph_snapshot,
    hooks_create, hooks_delete, hooks_list, hooks_toggle, journal_add_todo, journal_browse,
    journal_delete_entry, journal_edit_entry, journal_get_entry, journal_migrate_bridge,
    monitor_stop, monitors_list, profile_manage, project_callbacks_list,
    project_dashboard_snapshot, project_init, project_map_preview, project_session_messages,
    project_sessions, protocols_list, reload_callbacks, router_rules, save_comms_admin_settings,
    save_provider_api_key, save_router_rules, save_settings_defaults, settings_snapshot,
    sync_mcp_servers, team_manage, telegram_mesh_step_down,
};
use serde_json::{Value, json};

pub const DEFAULT_BRIDGE_BIND: &str = "127.0.0.1:40730";

/// Dispatches a single bridge RPC operation directly to `harness-desktop-bridge`.
pub fn dispatch_op(ctx: &BridgeContext, op: &str, args: &Value) -> Result<Value, String> {
    match op {
        "daemon_status" => Ok(daemon_status(&ctx.data_dir)),
        "daemon_pair_info" => daemon_pair_info(&ctx.data_dir),
        "daemon_ngrok_op" => {
            let sub_op = args["op"].as_str().ok_or_else(|| "missing args.op".to_string())?;
            let authtoken = args["authtoken"].as_str();
            daemon_ngrok_op(&ctx.data_dir, sub_op, authtoken)
        }
        "authorized_models" => Ok(authorized_models(ctx)),
        "settings_snapshot" => Ok(settings_snapshot(ctx)),
        "save_settings_defaults" => {
            let patch: SettingsDefaultsPatch = serde_json::from_value(args.clone())
                .map_err(|e| format!("invalid SettingsDefaultsPatch: {e}"))?;
            save_settings_defaults(ctx, patch)
        }
        "save_provider_api_key" => {
            let provider = args["provider"].as_str().ok_or_else(|| "missing args.provider".to_string())?;
            let key = args["key"].as_str().unwrap_or("");
            save_provider_api_key(ctx, provider, key)
        }
        "project_init" => project_init(ctx),
        "project_dashboard_snapshot" => Ok(project_dashboard_snapshot(ctx)),
        "project_sessions" => Ok(project_sessions(ctx)),
        "project_session_messages" => {
            let session_id = args["session_id"].as_str().ok_or_else(|| "missing args.session_id".to_string())?;
            let limit = args["limit"].as_u64().unwrap_or(200) as usize;
            Ok(project_session_messages(ctx, session_id, limit))
        }
        "chat_attach" => {
            let tab_id = args["tab_id"].as_u64().unwrap_or(1);
            let session_id = args["session_id"].as_str().ok_or_else(|| "missing args.session_id".to_string())?;
            chat_attach(ctx, tab_id, session_id)
        }
        "chat_send" => {
            let req: ChatSendRequest = serde_json::from_value(args.clone())
                .map_err(|e| format!("invalid ChatSendRequest: {e}"))?;
            chat_send(ctx, req)
        }
        "chat_poll_events" => {
            let after_seq = args["after_seq"].as_u64().unwrap_or(0);
            let wait_ms = args["wait_ms"].as_u64().unwrap_or(0);
            Ok(chat_poll_events_wait(ctx, after_seq, wait_ms))
        }
        "chat_stop" => {
            let tab_id = args["tab_id"].as_u64().unwrap_or(1);
            chat_stop(ctx, tab_id)
        }
        "chat_answer" => {
            let tab_id = args["tab_id"].as_u64().unwrap_or(1);
            let answer = args["answer"].as_str().ok_or_else(|| "missing args.answer".to_string())?;
            chat_answer(ctx, tab_id, answer)
        }
        "journal_browse" => {
            let query = args["query"].as_str();
            let flag = args["flag"].as_str();
            let open = args["open"].as_bool();
            let limit = args["limit"].as_u64().unwrap_or(50) as usize;
            Ok(journal_browse(ctx, query, flag, open, limit))
        }
        "journal_get_entry" => {
            let id = args["id"].as_u64().ok_or_else(|| "missing args.id".to_string())?;
            journal_get_entry(ctx, id)
        }
        "journal_add_todo" => {
            let body = args["body"].as_str().ok_or_else(|| "missing args.body".to_string())?.to_string();
            let tags = args["tags"]
                .as_array()
                .map(|arr| arr.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            journal_add_todo(ctx, body, tags)
        }
        "journal_edit_entry" => {
            let id = args["id"].as_u64().ok_or_else(|| "missing args.id".to_string())?;
            let body = args["body"].as_str().ok_or_else(|| "missing args.body".to_string())?.to_string();
            let tags = args["tags"]
                .as_array()
                .map(|arr| arr.iter().filter_map(|v| v.as_str().map(str::to_string)).collect());
            journal_edit_entry(ctx, id, body, tags)
        }
        "journal_delete_entry" => {
            let id = args["id"].as_u64().ok_or_else(|| "missing args.id".to_string())?;
            journal_delete_entry(ctx, id)
        }
        "graph_snapshot" => {
            let map_id = args["map_id"].as_u64();
            let query = args["query"].as_str();
            let also = args["also"]
                .as_array()
                .map(|arr| arr.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            Ok(graph_snapshot(ctx, map_id, query, also))
        }
        "project_map_preview" => {
            let map_id = args["map_id"].as_u64().ok_or_else(|| "missing args.map_id".to_string())?;
            Ok(project_map_preview(ctx, map_id))
        }
        "hooks_list" => Ok(hooks_list(ctx)),
        "hooks_toggle" => {
            let name = args["name"].as_str().ok_or_else(|| "missing args.name".to_string())?;
            let scope = args["scope"].as_str().unwrap_or("project");
            let enabled = args["enabled"].as_bool().unwrap_or(true);
            hooks_toggle(ctx, name, scope, enabled)
        }
        "hooks_create" => {
            let req: CreateHookRequest = serde_json::from_value(args.clone())
                .map_err(|e| format!("invalid CreateHookRequest: {e}"))?;
            hooks_create(ctx, req)
        }
        "hooks_delete" => {
            let name = args["name"].as_str().ok_or_else(|| "missing args.name".to_string())?;
            let scope = args["scope"].as_str().unwrap_or("project");
            hooks_delete(ctx, name, scope)
        }
        "protocols_list" => Ok(protocols_list(ctx)),
        "monitors_list" => Ok(monitors_list(&ctx.data_dir)),
        "monitor_stop" => {
            let id = args["id"].as_str().ok_or_else(|| "missing args.id".to_string())?;
            monitor_stop(&ctx.data_dir, id)
        }
        "sync_mcp_servers" => sync_mcp_servers(ctx),
        "project_callbacks_list" => {
            let tab_id = args["tab_id"].as_u64();
            Ok(project_callbacks_list(ctx, tab_id))
        }
        "callback_approve_and_subscribe" => {
            let tab_id = args["tab_id"].as_u64().unwrap_or(1);
            let name = args["name"].as_str().ok_or_else(|| "missing args.name".to_string())?;
            let on = args["on"].as_bool().unwrap_or(true);
            let approve = args["approve"].as_bool().unwrap_or(false);
            callback_approve_and_subscribe(ctx, tab_id, name, on, approve)
        }
        "reload_callbacks" => Ok(reload_callbacks(ctx)),
        "save_comms_admin_settings" => {
            let patch: CommsAdminSettingsPatch = serde_json::from_value(args.clone())
                .map_err(|e| format!("invalid CommsAdminSettingsPatch: {e}"))?;
            save_comms_admin_settings(ctx, patch)
        }
        "telegram_mesh_step_down" => telegram_mesh_step_down(ctx),
        "profile_manage" => {
            let action = args["action"].as_str().ok_or_else(|| "missing args.action".to_string())?;
            let name = args["name"].as_str().unwrap_or("");
            profile_manage(ctx, action, name)
        }
        "team_manage" => {
            let action = args["action"].as_str().ok_or_else(|| "missing args.action".to_string())?;
            let name = args["name"].as_str();
            let admin = args["admin"].as_bool().unwrap_or(false);
            let remote = args["remote"].as_str();
            team_manage(ctx, action, name, admin, remote)
        }
        "dashboard_tunnel_action" => {
            let action = args["action"].as_str().unwrap_or("status");
            dashboard_tunnel_action(ctx, action)
        }
        "router_rules" => Ok(router_rules(ctx)),
        "save_router_rules" => {
            let rules: Vec<RouterRule> = serde_json::from_value(args["rules"].clone())
                .map_err(|e| format!("invalid args.rules: {e}"))?;
            save_router_rules(ctx, &rules)
        }
        "journal_migrate_bridge" => {
            let adapter = args["adapter"].as_str().unwrap_or("postgres");
            let url = args["url"].as_str().unwrap_or("");
            let database = args["database"].as_str().unwrap_or("");
            let user = args["user"].as_str().unwrap_or("");
            let password = args["password"].as_str().unwrap_or("");
            journal_migrate_bridge(ctx, adapter, url, database, user, password)
        }
        "chat_delete_session" => {
            let session_id = args["session_id"].as_str().ok_or_else(|| "missing args.session_id".to_string())?;
            chat_delete_session(ctx, session_id)
        }
        "chat_dump_zip" => {
            let session_id = args["session_id"].as_str().ok_or_else(|| "missing args.session_id".to_string())?;
            chat_dump_zip(ctx, session_id)
        }
        other => Err(format!("unknown bridge op: {other}")),
    }
}

/// Runs a single bridge operation synchronously and prints JSON to stdout.
pub fn call_once(op: &str, json_args: Option<&str>, data_dir: PathBuf, project: PathBuf) -> Result<()> {
    let args: Value = match json_args {
        Some(raw) if !raw.trim().is_empty() => {
            serde_json::from_str(raw).context("invalid --json payload")?
        }
        _ => json!({}),
    };
    let ctx = BridgeContext { data_dir, root: project, session_id: None };
    match dispatch_op(&ctx, op, &args) {
        Ok(data) => {
            println!("{}", serde_json::to_string(&json!({ "ok": true, "data": data }))?);
            Ok(())
        }
        Err(err) => {
            println!("{}", serde_json::to_string(&json!({ "ok": false, "error": err }))?);
            Err(anyhow!(err))
        }
    }
}

/// Serves `harness-desktop-bridge` over local HTTP (`/health`, `POST /rpc`).
pub fn serve_http(bind: &str, data_dir: PathBuf, default_project: PathBuf) -> Result<()> {
    ensure_daemon_background(&data_dir);
    let listener = TcpListener::bind(bind).with_context(|| format!("bind bridge on {bind}"))?;
    let addr = listener.local_addr()?;
    eprintln!(
        "multitool bridge listening on http://{addr} (data_dir={}, project={})",
        data_dir.display(),
        default_project.display()
    );
    serve_listener(listener, data_dir, default_project)
}

fn ensure_daemon_background(data_dir: &std::path::Path) {
    if harness_daemon::client::Client::find(data_dir).is_some() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe)
            .arg("daemon")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

pub(crate) fn serve_listener(
    listener: TcpListener,
    data_dir: PathBuf,
    default_project: PathBuf,
) -> Result<()> {
    let data_dir = Arc::new(data_dir);
    let default_project = Arc::new(default_project);
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let data_dir = Arc::clone(&data_dir);
        let default_project = Arc::clone(&default_project);
        std::thread::spawn(move || {
            let _ = handle_connection(stream, &data_dir, &default_project);
        });
    }
    Ok(())
}

fn handle_connection(
    mut stream: TcpStream,
    data_dir: &std::path::Path,
    default_project: &std::path::Path,
) -> Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let mut reader = BufReader::new(stream.try_clone()?);
    let mut req_line = String::new();
    if reader.read_line(&mut req_line)? == 0 {
        return Ok(());
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/");

    let mut content_length: usize = 0;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
            && let Ok(len) = v.trim().parse::<usize>()
        {
            content_length = len.min(8 * 1024 * 1024);
        }
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body)?;
    }

    let (status, payload) = match (method, path) {
        ("GET", "/health") => (
            200,
            json!({
                "ok": true,
                "version": crate::CLI_VERSION,
                "data_dir": data_dir.to_string_lossy(),
                "project": default_project.to_string_lossy(),
                "daemon_connected": harness_daemon::client::Client::find(data_dir).is_some(),
            }),
        ),
        ("POST", "/rpc") => match serde_json::from_slice::<Value>(&body) {
            Ok(req) => {
                let op = req["op"].as_str().unwrap_or("");
                let root = req["project"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| default_project.to_path_buf());
                let session_id = req["session_id"].as_str().map(str::to_string);
                let args = req.get("args").cloned().unwrap_or_else(|| json!({}));
                let ctx = BridgeContext { data_dir: data_dir.to_path_buf(), root, session_id };
                match dispatch_op(&ctx, op, &args) {
                    Ok(data) => (200, json!({ "ok": true, "data": data })),
                    Err(err) => (400, json!({ "ok": false, "error": err })),
                }
            }
            Err(e) => (400, json!({ "ok": false, "error": format!("invalid JSON body: {e}") })),
        },
        _ => (404, json!({ "ok": false, "error": format!("not found: {method} {path}") })),
    };

    let body_bytes = serde_json::to_vec(&payload)?;
    let status_text = match status {
        200 => "OK",
        400 => "Bad Request",
        _ => "Not Found",
    };
    let header = format!(
        "HTTP/1.1 {status} {status_text}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body_bytes.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(&body_bytes)?;
    stream.flush()?;
    let _ = stream.shutdown(std::net::Shutdown::Write);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn http_request(addr: std::net::SocketAddr, method: &str, path: &str, body: Option<&str>) -> (u16, Value) {
        let mut s = TcpStream::connect(addr).expect("connect bridge");
        let b = body.unwrap_or("");
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}",
            b.len()
        );
        s.write_all(req.as_bytes()).unwrap();
        s.flush().unwrap();
        let _ = s.shutdown(std::net::Shutdown::Write);
        let mut reader = BufReader::new(s);
        let mut status_line = String::new();
        reader.read_line(&mut status_line).expect("http status line");
        let status: u16 = status_line.split_whitespace().nth(1).unwrap().parse().unwrap();
        let mut content_length: usize = 0;
        loop {
            let mut line = String::new();
            let n = reader.read_line(&mut line).expect("http header line");
            if n == 0 || line == "\r\n" || line == "\n" {
                break;
            }
            if let Some((k, v)) = line.split_once(':')
                && k.trim().eq_ignore_ascii_case("content-length")
                && let Ok(len) = v.trim().parse::<usize>()
            {
                content_length = len;
            }
        }
        let mut body_buf = vec![0u8; content_length];
        if content_length > 0 {
            reader.read_exact(&mut body_buf).expect("http body");
        }
        let json: Value = serde_json::from_slice(&body_buf).expect("json body");
        (status, json)
    }

    #[test]
    fn bridge_health_and_rpc_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let data_dir = dir.path().join("data");
        let project = dir.path().join("workspace");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&project).unwrap();

        let d2 = data_dir.clone();
        let p2 = project.clone();
        std::thread::spawn(move || {
            let _ = serve_listener(listener, d2, p2);
        });

        let (st, health) = http_request(addr, "GET", "/health", None);
        assert_eq!(st, 200);
        assert_eq!(health["ok"], true);

        let (st, hooks) = http_request(addr, "POST", "/rpc", Some(r#"{"op":"hooks_list","args":{}}"#));
        assert_eq!(st, 200);
        assert_eq!(hooks["ok"], true);
        assert!(hooks["data"]["hooks"].is_array());

        let (st, protos) = http_request(addr, "POST", "/rpc", Some(r#"{"op":"protocols_list","args":{}}"#));
        assert_eq!(st, 200);
        assert_eq!(protos["ok"], true);

        let (st, mons) = http_request(addr, "POST", "/rpc", Some(r#"{"op":"monitors_list","args":{}}"#));
        assert_eq!(st, 200);
        assert_eq!(mons["ok"], true);
        assert!(mons["data"]["monitors"].is_array());

        let (st, rules) = http_request(addr, "POST", "/rpc", Some(r#"{"op":"router_rules","args":{}}"#));
        assert_eq!(st, 200);
        assert_eq!(rules["ok"], true);
        assert!(rules["data"]["rules"].is_array());

        let (st, team) = http_request(addr, "POST", "/rpc", Some(r#"{"op":"team_manage","args":{"action":"get"}}"#));
        assert_eq!(st, 200);
        assert_eq!(team["ok"], true);
        assert!(team["data"]["team"]["members"].is_array());

        let (st, created) = http_request(
            addr,
            "POST",
            "/rpc",
            Some(r#"{"op":"hooks_create","args":{"name":"test-rule","event":"pre-message","scope":"project","text":"Stay sharp"}}"#),
        );
        assert_eq!(st, 200);
        assert_eq!(created["ok"], true);

        let (st, deleted) = http_request(
            addr,
            "POST",
            "/rpc",
            Some(r#"{"op":"hooks_delete","args":{"name":"test-rule","scope":"project"}}"#),
        );
        assert_eq!(st, 200);
        assert_eq!(deleted["ok"], true);

        let (st, err) = http_request(addr, "POST", "/rpc", Some(r#"{"op":"nope","args":{}}"#));
        assert_eq!(st, 400);
        assert_eq!(err["ok"], false);
        assert!(err["error"].as_str().unwrap().contains("unknown bridge op"));
    }
}
