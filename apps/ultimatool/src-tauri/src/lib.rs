//! Thin Tauri v2 native shell for **Harness Ultimatool** (CON-243).
//! Delegates 100% of business logic to `harness-desktop-bridge` (zero duplicated logic).
//! Every I/O and daemon RPC command runs off the UI thread via `spawn_blocking` so the
//! WebView stays 60fps responsive at all times.

use std::path::PathBuf;

use harness_desktop_bridge::{
    BridgeContext, ChatSendRequest, CommsAdminSettingsPatch, CreateHookRequest, SettingsDefaultsPatch,
};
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
async fn project_graph_search(
    ctx: BridgeContext,
    query: Option<String>,
    scope: Option<String>,
    limit: Option<usize>,
) -> Result<Value, String> {
    blocking(move || {
        harness_desktop_bridge::project_graph_search(
            &ctx,
            query.as_deref(),
            scope.as_deref(),
            limit.unwrap_or(20),
        )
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
async fn hooks_toggle(
    ctx: BridgeContext,
    name: String,
    scope: String,
    enabled: bool,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::hooks_toggle(&ctx, &name, &scope, enabled)).await?
}

#[tauri::command]
async fn save_comms_admin_settings(
    ctx: BridgeContext,
    patch: CommsAdminSettingsPatch,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::save_comms_admin_settings(&ctx, patch)).await?
}

#[tauri::command]
async fn telegram_mesh_step_down(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::telegram_mesh_step_down(&ctx)).await?
}

#[tauri::command]
async fn profile_manage(
    ctx: BridgeContext,
    action: String,
    name: String,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::profile_manage(&ctx, &action, &name)).await?
}

#[tauri::command]
async fn team_manage(
    ctx: BridgeContext,
    action: String,
    name: Option<String>,
    admin: Option<bool>,
    remote: Option<String>,
) -> Result<Value, String> {
    blocking(move || {
        harness_desktop_bridge::team_manage(
            &ctx,
            &action,
            name.as_deref(),
            admin.unwrap_or(false),
            remote.as_deref(),
        )
    })
    .await?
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
async fn monitor_stop(data_dir: PathBuf, id: String) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::monitor_stop(&data_dir, &id)).await?
}

#[tauri::command]
async fn skills_list(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::skills_list(&ctx)).await
}

#[tauri::command]
async fn project_init(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::project_init(&ctx)).await?
}

#[tauri::command]
async fn session_control_op(
    ctx: BridgeContext,
    tab_id: u64,
    op: String,
    payload: Value,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::session_control_op(&ctx, tab_id, &op, payload)).await?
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
async fn prompts_list(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::prompts_list(&ctx)).await
}

#[tauri::command]
async fn prompt_save(ctx: BridgeContext, input: Value) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::prompt_save(&ctx, &input)).await?
}

#[tauri::command]
async fn prompt_reset(ctx: BridgeContext, input: Value) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::prompt_reset(&ctx, &input)).await?
}

#[tauri::command]
async fn save_provider_api_key(
    ctx: BridgeContext,
    provider: String,
    key: String,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::save_provider_api_key(&ctx, &provider, &key)).await?
}

#[tauri::command]
async fn sync_mcp_servers(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::sync_mcp_servers(&ctx)).await?
}

#[tauri::command]
async fn install_chrome_bridge(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::install_chrome_bridge(&ctx)).await?
}

#[tauri::command]
async fn project_callbacks_list(ctx: BridgeContext, tab_id: Option<u64>) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::project_callbacks_list(&ctx, tab_id)).await
}

#[tauri::command]
async fn callback_approve_and_subscribe(
    ctx: BridgeContext,
    tab_id: u64,
    name: String,
    on: bool,
    approve: bool,
) -> Result<Value, String> {
    blocking(move || {
        harness_desktop_bridge::callback_approve_and_subscribe(&ctx, tab_id, &name, on, approve)
    })
    .await?
}

#[tauri::command]
async fn reload_callbacks(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::reload_callbacks(&ctx)).await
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

#[tauri::command]
fn set_window_fullscreen(window: tauri::Window, fullscreen: bool) -> Result<(), String> {
    window
        .set_fullscreen(fullscreen)
        .map_err(|e| format!("set_fullscreen failed: {e}"))
}

#[tauri::command]
fn pick_chat_zip() -> Option<String> {
    rfd::FileDialog::new()
        .set_title("Import Chat Archive (.zip)")
        .add_filter("Chat Archive", &["zip"])
        .pick_file()
        .map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
async fn chat_dump_zip(ctx: BridgeContext, session_id: String) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::chat_dump_zip(&ctx, &session_id)).await?
}

#[tauri::command]
async fn chat_load_zip(ctx: BridgeContext, zip_path: PathBuf) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::chat_load_zip(&ctx, &zip_path)).await?
}

#[tauri::command]
async fn chat_edit_cards(ctx: BridgeContext, session_id: String) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::chat_edit_cards(&ctx, &session_id)).await?
}

#[tauri::command]
async fn chat_edit_save(
    ctx: BridgeContext,
    session_id: String,
    name: String,
    deleted_indices: Vec<usize>,
    text_edits: Option<std::collections::HashMap<usize, String>>,
) -> Result<Value, String> {
    let edits = text_edits.unwrap_or_default();
    blocking(move || {
        harness_desktop_bridge::chat_edit_save_with_edits(&ctx, &session_id, &name, &deleted_indices, &edits)
    })
    .await?
}

#[tauri::command]
async fn session_leave(
    ctx: BridgeContext,
    tab_id: u64,
    mode: String,
    remember: bool,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::session_leave(&ctx, tab_id, &mode, remember)).await?
}

#[tauri::command]
async fn rooms_list(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::rooms_list(&ctx)).await
}

#[tauri::command]
async fn room_read(ctx: BridgeContext, room_id: String) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::room_read(&ctx, &room_id)).await
}

#[tauri::command]
async fn room_post(ctx: BridgeContext, room_id: String, text: String) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::room_post(&ctx, &room_id, &text)).await?
}

#[tauri::command]
async fn room_close(ctx: BridgeContext, room_id: String, summary: String) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::room_close(&ctx, &room_id, &summary)).await?
}

#[tauri::command]
async fn provider_auth_status(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::provider_auth_status(&ctx)).await
}

#[tauri::command]
async fn provider_oauth_login(
    ctx: BridgeContext,
    provider: String,
    profile: Option<String>,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::provider_oauth_login(&ctx, &provider, profile.as_deref())).await?
}

#[tauri::command]
async fn provider_oauth_logout(ctx: BridgeContext, provider: String) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::provider_oauth_logout(&ctx, &provider)).await?
}

#[tauri::command]
async fn dashboard_tunnel_action(ctx: BridgeContext, action: String) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::dashboard_tunnel_action(&ctx, &action)).await?
}

#[tauri::command]
async fn voice_status_and_test(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::voice_status_and_test(&ctx)).await
}

#[tauri::command]
async fn voice_transcribe_audio(
    ctx: BridgeContext,
    audio_base64: String,
    mime_type: String,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::voice_transcribe_audio(&ctx, &audio_base64, &mime_type)).await?
}

#[tauri::command]
async fn voice_download_model(ctx: BridgeContext, model: String) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::voice_download_model(&ctx, &model)).await?
}

#[tauri::command]
async fn router_rules(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::router_rules(&ctx)).await
}

#[tauri::command]
async fn save_router_rules(
    ctx: BridgeContext,
    rules: Vec<harness_desktop_bridge::RouterRule>,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::save_router_rules(&ctx, &rules)).await?
}

#[tauri::command]
async fn journal_migrate(
    ctx: BridgeContext,
    adapter: String,
    url: String,
    database: String,
    user: String,
    password: String,
) -> Result<Value, String> {
    blocking(move || {
        harness_desktop_bridge::journal_migrate_bridge(&ctx, &adapter, &url, &database, &user, &password)
    })
    .await?
}

#[tauri::command]
async fn chat_delete_session(ctx: BridgeContext, session_id: String) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::chat_delete_session(&ctx, &session_id)).await?
}

#[tauri::command]
async fn orchestra_subagents(ctx: BridgeContext) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::orchestra_subagents(&ctx)).await
}

#[tauri::command]
async fn orchestra_answer_permission(
    ctx: BridgeContext,
    nick: String,
    answer: String,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::orchestra_answer_permission(&ctx, &nick, &answer)).await?
}

#[tauri::command]
async fn orchestra_toggle(ctx: BridgeContext, tab_id: u64, on: bool) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::orchestra_toggle(&ctx, tab_id, on)).await?
}

#[tauri::command]
async fn orchestra_spawn_slave(
    ctx: BridgeContext,
    tab_id: u64,
    nick: String,
    adapter: String,
    model: String,
    task: u64,
) -> Result<Value, String> {
    blocking(move || {
        harness_desktop_bridge::orchestra_spawn_slave(&ctx, tab_id, &nick, &adapter, &model, task)
    })
    .await?
}

#[tauri::command]
async fn orchestra_read_slave(
    ctx: BridgeContext,
    tab_id: u64,
    nick: String,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::orchestra_read_slave(&ctx, tab_id, &nick)).await?
}

#[tauri::command]
async fn orchestra_close_slave(
    ctx: BridgeContext,
    tab_id: u64,
    nick: String,
) -> Result<Value, String> {
    blocking(move || harness_desktop_bridge::orchestra_close_slave(&ctx, tab_id, &nick)).await?
}

fn url_encode_param(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[tauri::command]
async fn spawn_slave_window(
    app: tauri::AppHandle,
    nick: String,
    session_id: Option<String>,
    project_root: String,
    adapter: Option<String>,
    model: Option<String>,
    task_id: Option<u64>,
) -> Result<Value, String> {
    use tauri::Manager;
    let label = harness_desktop_bridge::slave_window_label(&nick);
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.unminimize();
        let _ = existing.set_focus();
        return Ok(serde_json::json!({ "ok": true, "label": label, "reused": true }));
    }
    let query = format!(
        "index.html?slave=1&nick={}&session={}&root={}&adapter={}&model={}&task={}",
        url_encode_param(&nick),
        url_encode_param(session_id.as_deref().unwrap_or("")),
        url_encode_param(&project_root),
        url_encode_param(adapter.as_deref().unwrap_or("")),
        url_encode_param(model.as_deref().unwrap_or("")),
        task_id.map(|t| t.to_string()).unwrap_or_default(),
    );
    let title = format!("Slave @{nick} — Harness Ultimatool");
    tauri::WebviewWindowBuilder::new(&app, &label, tauri::WebviewUrl::App(query.into()))
        .title(&title)
        .inner_size(860.0, 680.0)
        .min_inner_size(520.0, 400.0)
        .resizable(true)
        .build()
        .map_err(|e| format!("spawn_slave_window {label}: {e}"))?;
    Ok(serde_json::json!({ "ok": true, "label": label, "reused": false }))
}

#[tauri::command]
async fn daemon_pair_info(data_dir: Option<String>) -> Result<Value, String> {
    let dir = data_dir
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(harness_desktop_bridge::default_data_dir);
    blocking(move || harness_desktop_bridge::daemon_pair_info(&dir)).await?
}

#[tauri::command]
async fn daemon_ngrok_op(
    data_dir: Option<String>,
    op: String,
    authtoken: Option<String>,
) -> Result<Value, String> {
    let dir = data_dir
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(harness_desktop_bridge::default_data_dir);
    blocking(move || harness_desktop_bridge::daemon_ngrok_op(&dir, &op, authtoken.as_deref())).await?
}

#[tauri::command]
async fn close_slave_window(app: tauri::AppHandle, nick: String) -> Result<Value, String> {
    use tauri::Manager;
    let label = harness_desktop_bridge::slave_window_label(&nick);
    if let Some(win) = app.get_webview_window(&label) {
        let _ = win.close();
        return Ok(serde_json::json!({ "ok": true, "label": label, "closed": true }));
    }
    Ok(serde_json::json!({ "ok": true, "label": label, "closed": false }))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _debug = harness_desktop_bridge::start_debug_router_if_enabled("127.0.0.1:40729", None).ok().flatten();
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            daemon_status,
            daemon_pair_info,
            daemon_ngrok_op,
            project_dashboard_snapshot,
            journal_browse,
            journal_get_entry,
            journal_edit_entry,
            journal_delete_entry,
            journal_add_todo,
            graph_snapshot,
            project_graph_search,
            project_map_preview,
            hooks_list,
            hooks_create,
            hooks_delete,
            hooks_toggle,
            save_comms_admin_settings,
            telegram_mesh_step_down,
            profile_manage,
            team_manage,
            protocols_list,
            session_op,
            chrome_status,
            computer_status,
            computer_stop,
            computer_resume,
            monitors_list,
            monitor_stop,
            skills_list,
            project_init,
            session_control_op,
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
            prompts_list,
            prompt_save,
            prompt_reset,
            save_provider_api_key,
            sync_mcp_servers,
            install_chrome_bridge,
            project_callbacks_list,
            callback_approve_and_subscribe,
            reload_callbacks,
            project_dashboard_url,
            save_clipboard_image,
            pick_attachments,
            inspect_attachments,
            pick_project_folder,
            set_window_fullscreen,
            pick_chat_zip,
            chat_dump_zip,
            chat_load_zip,
            chat_edit_cards,
            chat_edit_save,
            session_leave,
            rooms_list,
            room_read,
            room_post,
            room_close,
            provider_auth_status,
            provider_oauth_login,
            provider_oauth_logout,
            dashboard_tunnel_action,
            voice_status_and_test,
            voice_transcribe_audio,
            voice_download_model,
            router_rules,
            save_router_rules,
            journal_migrate,
            chat_delete_session,
            orchestra_subagents,
            orchestra_answer_permission,
            orchestra_toggle,
            orchestra_spawn_slave,
            orchestra_read_slave,
            orchestra_close_slave,
            spawn_slave_window,
            close_slave_window,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Harness Ultimatool");
}
