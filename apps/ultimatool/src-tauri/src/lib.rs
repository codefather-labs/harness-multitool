//! Thin Tauri v2 native shell for **Harness Ultimatool** (CON-243).
//! Delegates 100% of business logic to `harness-desktop-bridge` (zero duplicated logic).
//! Every I/O and daemon RPC command runs off the UI thread via `spawn_blocking` so the
//! WebView stays 60fps responsive at all times.

use std::path::PathBuf;

use harness_desktop_bridge::{BridgeContext, ChatSendRequest, CreateHookRequest, SettingsDefaultsPatch};
use serde_json::Value;

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| format!("background task failed: {e}"))
}

#[tauri::command]
async fn daemon_status(data_dir: PathBuf) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::daemon_status(&data_dir)).await
}

#[tauri::command]
async fn project_dashboard_snapshot(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::project_dashboard_snapshot(&ctx)).await
}

#[tauri::command]
async fn journal_browse(
    ctx: BridgeContext,
    query: Option<String>,
    flag: Option<String>,
    open: Option<bool>,
    limit: Option<usize>,
) -> Result<Value, String> {
    blocking(move || {
        harness_desktop_bridge::journal_browse(&ctx, query.as_deref(), flag.as_deref(), open, limit.unwrap_or(60))
    })
    .await
}

#[tauri::command]
async fn journal_get_entry(ctx: BridgeContext, id: u64) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::journal_get_entry(&ctx, id)).await?
}

#[tauri::command]
async fn journal_edit_entry(
    ctx: BridgeContext,
    id: u64,
    body: String,
    tags: Option<Vec<String>>,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::journal_edit_entry(&ctx, id, body, tags)).await?
}

#[tauri::command]
async fn journal_delete_entry(ctx: BridgeContext, id: u64) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::journal_delete_entry(&ctx, id)).await?
}

#[tauri::command]
async fn journal_add_todo(
    ctx: BridgeContext,
    body: String,
    tags: Vec<String>,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::journal_add_todo(&ctx, body, tags)).await?
}

#[tauri::command]
async fn graph_snapshot(
    ctx: BridgeContext,
    map_id: Option<u64>,
    query: Option<String>,
    also: Option<Vec<String>>,
) -> Result<Value, String> {
    blocking(move || {
        harness_desktop_bridge::graph_snapshot(&ctx, map_id, query.as_deref(), also.unwrap_or_default())
    })
    .await
}

#[tauri::command]
async fn project_map_preview(ctx: BridgeContext, map_id: u64) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::project_map_preview(&ctx, map_id)).await
}

#[tauri::command]
async fn hooks_list(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::hooks_list(&ctx)).await
}

#[tauri::command]
async fn hooks_create(ctx: BridgeContext, req: CreateHookRequest) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::hooks_create(&ctx, req)).await?
}

#[tauri::command]
async fn hooks_delete(ctx: BridgeContext, name: String, scope: String) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::hooks_delete(&ctx, &name, &scope)).await?
}

#[tauri::command]
async fn protocols_list(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::protocols_list(&ctx)).await
}

#[tauri::command]
async fn session_op(data_dir: PathBuf, op: Value) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::session_op(&data_dir, &op)).await?
}

#[tauri::command]
async fn chrome_status(data_dir: PathBuf) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::chrome_status(&data_dir)).await
}

#[tauri::command]
async fn computer_status(data_dir: PathBuf) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::computer_status(&data_dir)).await
}

#[tauri::command]
async fn computer_stop(data_dir: PathBuf) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::computer_stop(&data_dir)).await?
}

#[tauri::command]
async fn computer_resume(data_dir: PathBuf) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::computer_resume(&data_dir)).await?
}

#[tauri::command]
async fn monitors_list(data_dir: PathBuf) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::monitors_list(&data_dir)).await
}

#[tauri::command]
async fn verifier_gate_status(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::verifier_gate_status(&ctx)).await
}

#[tauri::command]
async fn project_active_plan(
    ctx: BridgeContext,
    session_id: Option<String>,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::project_active_plan(&ctx, session_id.as_deref())).await
}

#[tauri::command]
async fn take_relaunch_state(data_dir: PathBuf) -> Result<Value, String> {
    blocking(move || {
        harness_desktop_bridge::take_relaunch_state(&data_dir)
            .and_then(|s| serde_json::to_value(s).ok())
            .unwrap_or(Value::Null)
    })
    .await
}

#[tauri::command]
async fn notify_relaunch_callback(
    callback_url: String,
    label: String,
    text: String,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::notify_relaunch_callback(&callback_url, &label, &text))
        .await?
}

#[tauri::command]
fn default_data_dir() -> String {
    harness_desktop_bridge::default_data_dir().to_string_lossy().into_owned()
}

#[tauri::command]
async fn inspect_project(root: PathBuf) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::inspect_project(&root)).await
}

#[tauri::command]
async fn project_sessions(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::project_sessions(&ctx)).await
}

#[tauri::command]
async fn project_session_messages(
    ctx: BridgeContext,
    session_id: String,
    limit: Option<usize>,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::project_session_messages(&ctx, &session_id, limit.unwrap_or(150))).await
}

#[tauri::command]
async fn live_sessions(data_dir: PathBuf) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::live_sessions(&data_dir)).await
}

#[tauri::command]
async fn authorized_models(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::authorized_models(&ctx)).await
}

#[tauri::command]
async fn chat_attach(ctx: BridgeContext, tab_id: u64, session_id: String) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::chat_attach(&ctx, tab_id, &session_id)).await?
}

#[tauri::command]
async fn chat_send(ctx: BridgeContext, req: ChatSendRequest) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::chat_send(&ctx, req)).await?
}

#[tauri::command]
async fn chat_stop(ctx: BridgeContext, tab_id: u64) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::chat_stop(&ctx, tab_id)).await?
}

#[tauri::command]
async fn chat_answer(ctx: BridgeContext, tab_id: u64, answer: String) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::chat_answer(&ctx, tab_id, &answer)).await?
}

#[tauri::command]
async fn chat_poll_events(ctx: BridgeContext, after_seq: u64) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::chat_poll_events(&ctx, after_seq)).await
}

#[tauri::command]
async fn settings_snapshot(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::settings_snapshot(&ctx)).await
}

#[tauri::command]
async fn save_settings_defaults(
    ctx: BridgeContext,
    patch: SettingsDefaultsPatch,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::save_settings_defaults(&ctx, patch)).await?
}

#[tauri::command]
async fn project_dashboard_url(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::project_dashboard_url(&ctx)).await
}

#[tauri::command]
async fn save_clipboard_image(
    data_dir: PathBuf,
    base64_data: String,
    ext: String,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::save_clipboard_image(&data_dir, &base64_data, &ext)).await?
}

#[tauri::command]
fn pick_attachments() -> Vec<Value> {
    rfd::FileDialog::new()
        .set_title("Attach Images or Files")
        .pick_files()
        .unwrap_or_default()
        .into_iter()
        .map(|p| harness_desktop_bridge::inspect_attachment(&p))
        .collect()
}

#[tauri::command]
async fn inspect_attachments(paths: Vec<PathBuf>) -> Result<Vec<Value>, String> {
    blocking(move || {
        paths
            .into_iter()
            .filter(|p| p.exists())
            .map(|p| harness_desktop_bridge::inspect_attachment(&p))
            .collect()
    })
    .await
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
            journal_browse,
            journal_get_entry,
            journal_edit_entry,
            journal_delete_entry,
            journal_add_todo,
            graph_snapshot,
            project_map_preview,
            hooks_list,
            hooks_create,
            hooks_delete,
            protocols_list,
            session_op,
            chrome_status,
            computer_status,
            computer_stop,
            computer_resume,
            monitors_list,
            verifier_gate_status,
            project_active_plan,
            take_relaunch_state,
            notify_relaunch_callback,
            default_data_dir,
            inspect_project,
            project_sessions,
            project_session_messages,
            live_sessions,
            authorized_models,
            chat_attach,
            chat_send,
            chat_stop,
            chat_answer,
            chat_poll_events,
            settings_snapshot,
            save_settings_defaults,
            project_dashboard_url,
            save_clipboard_image,
            pick_attachments,
            inspect_attachments,
            pick_project_folder,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Harness Ultimatool");
}
