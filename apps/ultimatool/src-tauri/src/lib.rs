//! Thin Tauri v2 native shell for **Harness Ultimatool** (CON-243).
//! Delegates 100% of business logic to `harness-desktop-bridge` (zero duplicated logic).

use std::path::PathBuf;

use harness_desktop_bridge::{BridgeContext, CreateHookRequest};
use serde_json::Value;

#[tauri::command]
fn daemon_status(data_dir: PathBuf) -> Value {
    harness_desktop_bridge::daemon_status(&data_dir)
}

#[tauri::command]
fn project_dashboard_snapshot(ctx: BridgeContext) -> Value {
    harness_desktop_bridge::project_dashboard_snapshot(&ctx)
}

#[tauri::command]
fn graph_snapshot(ctx: BridgeContext, map_id: Option<u64>, query: Option<String>, also: Option<Vec<String>>) -> Value {
    harness_desktop_bridge::graph_snapshot(&ctx, map_id, query.as_deref(), also.unwrap_or_default())
}

#[tauri::command]
fn hooks_list(ctx: BridgeContext) -> Value {
    harness_desktop_bridge::hooks_list(&ctx)
}

#[tauri::command]
fn hooks_create(ctx: BridgeContext, req: CreateHookRequest) -> Result<Value, String> {
    harness_desktop_bridge::hooks_create(&ctx, req)
}

#[tauri::command]
fn hooks_delete(ctx: BridgeContext, name: String, scope: String) -> Result<Value, String> {
    harness_desktop_bridge::hooks_delete(&ctx, &name, &scope)
}

#[tauri::command]
fn protocols_list(ctx: BridgeContext) -> Value {
    harness_desktop_bridge::protocols_list(&ctx)
}

#[tauri::command]
fn session_op(data_dir: PathBuf, op: Value) -> Result<Value, String> {
    harness_desktop_bridge::session_op(&data_dir, &op)
}

#[tauri::command]
fn chrome_status(data_dir: PathBuf) -> Value {
    harness_desktop_bridge::chrome_status(&data_dir)
}

#[tauri::command]
fn monitors_list(data_dir: PathBuf) -> Value {
    harness_desktop_bridge::monitors_list(&data_dir)
}

#[tauri::command]
fn verifier_gate_status(ctx: BridgeContext) -> Value {
    harness_desktop_bridge::verifier_gate_status(&ctx)
}

#[tauri::command]
fn default_data_dir() -> String {
    harness_desktop_bridge::default_data_dir().to_string_lossy().into_owned()
}

#[tauri::command]
fn inspect_project(root: PathBuf) -> Value {
    harness_desktop_bridge::inspect_project(&root)
}

#[tauri::command]
fn project_sessions(ctx: BridgeContext) -> Value {
    harness_desktop_bridge::project_sessions(&ctx)
}

#[tauri::command]
fn project_session_messages(ctx: BridgeContext, session_id: String, limit: Option<usize>) -> Value {
    harness_desktop_bridge::project_session_messages(&ctx, &session_id, limit.unwrap_or(150))
}

#[tauri::command]
fn pick_project_folder() -> Option<Value> {
    let picked = rfd::FileDialog::new()
        .set_title("Open Project Folder (.harness or any directory)")
        .pick_folder()?;
    Some(harness_desktop_bridge::inspect_project(&picked))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _debug = harness_desktop_bridge::start_debug_router_if_enabled("127.0.0.1:40729", None).ok().flatten();
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            daemon_status,
            project_dashboard_snapshot,
            graph_snapshot,
            hooks_list,
            hooks_create,
            hooks_delete,
            protocols_list,
            session_op,
            chrome_status,
            monitors_list,
            verifier_gate_status,
            default_data_dir,
            inspect_project,
            project_sessions,
            project_session_messages,
            pick_project_folder,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Harness Ultimatool");
}
