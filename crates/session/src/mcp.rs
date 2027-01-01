//! The harness's tools for an agent that runs on its own, over MCP: a server on standard input and
//! output, one JSON message a line. Claude Code starts one per session. The journal and maps it
//! serves are the daemon's (CON-20).

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::rc::Rc;

use harness_api::*;
use harness_daemon::client::Client;
use serde_json::{Value, json};

/// Who it serves.
pub struct Serving {
    pub data_dir: PathBuf,
    pub root: String,
    /// The daemon's window and tab of the session, for what is asked of the window.
    pub window: Option<(String, u64)>,
    /// `mode`: this server offers the harness's modes alone, under their short names, so a program
    /// sees them apart as `mcp__mode__*` (CON-96). Otherwise the utilities alone.
    pub namespace: Option<String>,
    /// The `map_max_nodes` setting as the config file holds it when this server starts (CON-114).
    pub map_max_nodes: u64,
    /// The `search_max_linked` setting, the same way (CON-118).
    pub search_max_linked: u64,
    /// Isolated delegate or orchestra slave (`CON-61`, `CON-108`): user-global skills stay out.
    pub isolated: bool,
    /// Prompt load tier (`CON-234`): scales MCP instructions and tool prompt blocks.
    pub prompt_load: PromptLoad,
}

/// Asks the window to rebuild and swap the harness, through the daemon.
struct Reload {
    client: Client,
    window: String,
    tab: u64,
}

impl Tool for Reload {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "plugins_reload".into(),
            description: "Rebuild this harness from its source and restart it, with this conversation. It builds now and swaps when your turn ends; then you get a message saying so, or saying why the build failed, and you go on.".into(),
            schema: json!({"type": "object", "properties": {}}),
        }
    }

    fn capabilities(&self, _input: &Value) -> Result<Vec<Capability>, String> {
        Ok(vec![Capability::Command("rebuild and restart the harness".into())])
    }

    fn execute<'a>(&'a self, _input: &'a Value, _cx: &'a ToolContext) -> BoxFuture<'a, ToolOutput> {
        let answer = match self.client.conversation_op(&json!({"window": self.window, "op": "reload", "tab": self.tab})) {
            Ok(_) => ToolOutput::ok("Building. The swap comes when this turn ends: end your turn when you have nothing else to do."),
            Err(error) => ToolOutput::error(error),
        };
        Box::pin(std::future::ready(answer))
    }
}

/// Rebuilds Harness Ultimatool locally from source and hot-swaps only `harness-ultimatool`
/// (never `multitool-daemon` or other open sessions), auto-reopening this project & session
/// and waking this conversation via its `callback_url` (CON-251).
struct UltimatoolReload {
    client: Client,
    window: String,
    tab: u64,
    root: PathBuf,
}

impl Tool for UltimatoolReload {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "ultimatool_reload".into(),
            description: "Rebuild Harness Ultimatool locally from source and hot-swap it without touching multitool-daemon or other sessions, automatically reopening this project and session and sending [callback:ultimatool-reload] when ready (CON-251).".into(),
            schema: json!({
                "type": "object",
                "properties": {
                    "project": {"type": "string", "description": "Optional project root to reopen; defaults to this session's project root."},
                    "tab": {"type": "string", "description": "Optional Ultimatool tab to restore (chat, updates, journal, mindmaps, flowcharts, games, agents, settings)."},
                    "theme": {"type": "string", "enum": ["dark", "light", "system"], "description": "Optional theme to restore."},
                    "no_build": {"type": "boolean", "description": "Skip rebuilding frontend + Tauri binary and immediately relaunch with the handoff file."},
                    "install_deb": {"type": "boolean", "description": "Also build and install the Linux .deb package."}
                }
            }),
        }
    }

    fn capabilities(&self, _input: &Value) -> Result<Vec<Capability>, String> {
        Ok(vec![Capability::Command("rebuild and hot-reload Harness Ultimatool".into())])
    }

    fn execute<'a>(&'a self, input: &'a Value, _cx: &'a ToolContext) -> BoxFuture<'a, ToolOutput> {
        let project = input["project"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.root.clone());
        let cb_info = self
            .client
            .conversation_op(&json!({
                "window": self.window,
                "op": "callback_url",
                "tab": self.tab,
                "root": project.to_string_lossy(),
            }))
            .ok();
        let session_id = cb_info
            .as_ref()
            .and_then(|v| v["session"].as_str())
            .map(str::to_string);
        let callback_url = cb_info
            .as_ref()
            .and_then(|v| v["url"].as_str())
            .map(str::to_string);
        let exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => return Box::pin(std::future::ready(ToolOutput::error(format!("locate multitool binary: {e}")))),
        };
        let mut cmd = std::process::Command::new(exe);
        harness_platform_native::no_window(&mut cmd);
        cmd.current_dir(&project)
            .args(["desktop", "reload", "--project"])
            .arg(&project);
        if let Some(ref sid) = session_id {
            cmd.args(["--session", sid]);
        }
        if let Some(ref url) = callback_url {
            cmd.args(["--callback-url", url]);
        }
        if let Some(tab) = input["tab"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            cmd.args(["--tab", tab]);
        }
        if let Some(theme) = input["theme"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            cmd.args(["--theme", theme]);
        }
        if input["no_build"].as_bool().unwrap_or(false) {
            cmd.arg("--no-build");
        }
        if input["install_deb"].as_bool().unwrap_or(false) {
            cmd.arg("--install-deb");
        }
        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let answer = match cmd.spawn() {
            Ok(child) => ToolOutput::ok(format!(
                "Started detached Harness Ultimatool reload (pid {}, project {}, session {}). You will receive [callback:ultimatool-reload] once the new build opens and attaches (or if the build fails, with the current window untouched).",
                child.id(),
                project.display(),
                session_id.as_deref().unwrap_or("none"),
            )),
            Err(error) => ToolOutput::error(format!("failed to spawn multitool desktop reload: {error}")),
        };
        Box::pin(std::future::ready(answer))
    }
}

/// The agent names itself: the name it goes by above its messages and in the Telegram channel.
struct SetNick {
    client: Client,
    window: String,
    tab: u64,
}

impl Tool for SetNick {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "set_nick".into(),
            description: "Choose the name you go by: above your messages, and the one /switch in Telegram finds you by.".into(),
            schema: json!({"type": "object", "properties": {"nick": {"type": "string"}}, "required": ["nick"]}),
        }
    }

    fn capabilities(&self, _input: &Value) -> Result<Vec<Capability>, String> {
        Ok(vec![])
    }

    fn execute<'a>(&'a self, input: &'a Value, _cx: &'a ToolContext) -> BoxFuture<'a, ToolOutput> {
        let answer = match input["nick"].as_str().map(str::trim).filter(|nick| !nick.is_empty()) {
            None => ToolOutput::error("nick is required"),
            Some(nick) => match self.client.conversation_op(&json!({"window": self.window, "op": "nick", "tab": self.tab, "text": nick})) {
                Ok(_) => ToolOutput::ok(format!("You go by {nick} now.")),
                Err(error) => ToolOutput::error(error),
            },
        };
        Box::pin(std::future::ready(answer))
    }
}

const MODE_PREFIX: &str = "mode__";

/// What an agent on this server reads before its tools (CON-96, weak/full default).
#[cfg(test)]
const INSTRUCTIONS: &str = include_str!("../../../assets/prompts/weak/mcp_harness.md");

fn tools(serving: &Serving) -> Result<Vec<Rc<dyn Tool>>, String> {
    tools_with_env(serving, Client::find(&serving.data_dir), &|name| std::env::var(name).ok())
}

fn tools_with_env(serving: &Serving, client: Option<Client>, read_env: &dyn Fn(&str) -> Option<String>) -> Result<Vec<Rc<dyn Tool>>, String> {
    let memory: Rc<dyn Memory> = match &client {
        Some(client) => {
            let memory = harness_daemon::memory::DaemonMemory::new(client.clone(), serving.data_dir.clone(), &serving.root, "multitool");
            // What this tab's agent writes is noted as its session's (journal#456).
            Rc::new(match &serving.window {
                Some((window, tab)) => memory.for_tab(window, *tab),
                None => memory,
            })
        }
        None => Rc::new(crate::project_memory(&serving.data_dir.to_string_lossy(), &serving.root)?),
    };
    let mut out: Vec<Rc<dyn Tool>> = Vec::new();
    for name in harness_tools_memory::NAMES.into_iter().chain(harness_tools_memory::MORE) {
        if let Some(tool) = harness_tools_memory::tool(memory.clone(), name, serving.map_max_nodes, serving.search_max_linked) {
            out.push(Rc::new(tool));
        }
    }
    out.push(Rc::new(crate::host_tools::TelegramSend { data_dir: serving.data_dir.clone(), from: serving.window.clone() }));
    out.push(Rc::new(crate::host_tools::DebugContract));
    out.push(Rc::new(crate::host_tools::DebugRuns { root: serving.root.clone() }));
    // The harness's own skills on every adapter (ADR 0030), plus Claude Code's, Codex's and
    // Antigravity's skills when not isolated (CON-201, CON-229).
    let user_scope = !serving.isolated && crate::finds_users_servers_in(&serving.data_dir, read_env);
    let agents = user_scope.then(|| {
        std::sync::Arc::new(harness_tools_mcp::discovery::Places::from_env(read_env, &serving.root, std::collections::BTreeMap::new()))
    });
    out.push(Rc::new(crate::skills::SkillList { agents: agents.clone() }));
    out.push(Rc::new(crate::skills::SkillLoad { agents }));
    // Skills made by agents, mirrored to the delegates natively (CON-204).
    let sandboxed = (!user_scope).then(|| serving.data_dir.join("home"));
    let places = std::sync::Arc::new(crate::skills::SkillPlaces::from_env(read_env, &serving.root, sandboxed.as_deref()));
    for name in crate::skills::WRITE_TOOLS {
        out.push(Rc::new(crate::skills::SkillWrite { name, places: places.clone() }));
    }
    // Protocols (CON-223): the library's tools, as on the own loop.
    let protocol_places = std::sync::Arc::new(crate::protocols::Places::from_env(read_env, &serving.root, sandboxed.as_deref()));
    out.push(Rc::new(crate::protocols::ProtocolList { places: protocol_places.clone() }));
    out.push(Rc::new(crate::protocols::ProtocolShow { places: protocol_places.clone() }));
    for name in crate::protocols::WRITE_TOOLS {
        out.push(Rc::new(crate::protocols::ProtocolWrite { name, places: protocol_places.clone() }));
    }
    // Behavioral-protocol & text-instruction message hooks (CON-242): on every adapter except isolated slaves (CON-100).
    if !serving.isolated {
        let session_resolver: std::sync::Arc<dyn Fn() -> Option<String> + Send + Sync> = match (client.clone(), serving.window.clone()) {
            (Some(c), Some((window, tab))) => {
                let root_s = serving.root.clone();
                std::sync::Arc::new(move || {
                    c.conversation_op(&json!({"window": window, "op": "callback_url", "tab": tab, "root": root_s}))
                        .ok()
                        .and_then(|v| v["session"].as_str().map(str::to_string))
                })
            }
            _ => std::sync::Arc::new(|| None),
        };
        let hook_places = std::sync::Arc::new(crate::message_hooks::HookPlaces::from_env(
            read_env,
            &serving.root,
            serving.data_dir.clone(),
            sandboxed.as_deref(),
            session_resolver,
        ));
        out.push(Rc::new(crate::message_hooks::HookList { places: hook_places.clone() }));
        for name in crate::message_hooks::WRITE_TOOLS {
            out.push(Rc::new(crate::message_hooks::HookWrite {
                name,
                places: hook_places.clone(),
                protocol_places: protocol_places.clone(),
            }));
        }
    }
    if let (Some(client), Some((window, tab))) = (client, &serving.window) {
        for name in crate::host_tools::DELEGATE_MODE_TOOLS.into_iter().chain(crate::host_tools::MODE_TOOLS).chain(crate::host_tools::PROTOCOL_MODE_TOOLS) {
            out.push(Rc::new(crate::host_tools::ModeTool { name, client: client.clone(), window: window.clone(), tab: *tab }));
        }
        out.push(Rc::new(crate::host_tools::PermissionAsk { client: client.clone(), window: window.clone(), tab: *tab }));
        out.push(Rc::new(crate::host_tools::AskUser));
        out.push(Rc::new(crate::host_tools::AgentList { client: client.clone(), window: window.clone() }));
        out.push(Rc::new(crate::host_tools::AgentSend { client: client.clone(), window: window.clone(), tab: *tab }));
        out.push(Rc::new(crate::host_tools::CallbackUrl { client: client.clone(), window: window.clone(), tab: *tab }));
        out.push(Rc::new(crate::host_tools::CallbackCheck { client: client.clone(), window: window.clone(), tab: *tab }));
        out.push(Rc::new(crate::host_tools::CallbackHandlers { client: client.clone(), window: window.clone(), tab: *tab }));
        out.push(Rc::new(SetNick { client: client.clone(), window: window.clone(), tab: *tab }));
        for name in crate::host_tools::GAME_TOOLS {
            out.push(Rc::new(crate::host_tools::GameTool { name, client: client.clone(), window: window.clone(), tab: *tab }));
        }
        for name in crate::host_tools::TUNNEL_TOOLS {
            out.push(Rc::new(crate::host_tools::TunnelTool { name, client: client.clone(), window: window.clone(), tab: *tab, data_dir: Some(serving.data_dir.clone()), prompt_load: serving.prompt_load }));
        }
        for name in crate::host_tools::PASM_TOOLS {
            out.push(Rc::new(crate::host_tools::PasmTool { name, client: client.clone(), window: window.clone(), tab: *tab, data_dir: Some(serving.data_dir.clone()), prompt_load: serving.prompt_load }));
        }
        for name in crate::host_tools::PLAN_PIPELINE_TOOLS {
            out.push(Rc::new(crate::host_tools::PlanPipelineTool { name, client: client.clone(), window: window.clone(), tab: *tab, data_dir: Some(serving.data_dir.clone()), prompt_load: serving.prompt_load }));
        }
        for name in crate::host_tools::ROOM_TOOLS {
            out.push(Rc::new(crate::host_tools::RoomTool { name, client: client.clone(), window: window.clone(), tab: *tab }));
        }
        out.push(Rc::new(Reload { client: client.clone(), window: window.clone(), tab: *tab }));
        out.push(Rc::new(UltimatoolReload { client: client.clone(), window: window.clone(), tab: *tab, root: PathBuf::from(&serving.root) }));
        out.push(Rc::new(crate::host_tools::ModelList { client: client.clone(), window: window.clone(), tab: *tab }));
        out.push(Rc::new(crate::host_tools::ModelSwitch { client: client.clone(), window: window.clone(), tab: *tab }));
        for name in crate::host_tools::MONITOR_TOOLS {
            out.push(Rc::new(crate::host_tools::MonitorTool { name, client: client.clone(), window: window.clone(), tab: *tab }));
        }
        for &name in crate::chrome_tools::CHROME_TOOLS {
            out.push(Rc::new(crate::chrome_tools::ChromeTool { name, client: client.clone(), data_dir: serving.data_dir.clone(), root: serving.root.clone() }));
        }
        for &name in crate::computer_tools::COMPUTER_TOOLS {
            out.push(Rc::new(crate::computer_tools::ComputerTool { name, client: client.clone(), data_dir: serving.data_dir.clone(), root: serving.root.clone() }));
        }
        out.push(Rc::new(crate::host_tools::SessionExit(crate::host_tools::ExitTarget::Daemon { client, window: window.clone(), tab: *tab })));
    }
    // Of the two servers, each offers its own.
    let in_mode = serving.namespace.as_deref() == Some("mode");
    out.retain(|tool| tool.spec().name.starts_with(MODE_PREFIX) == in_mode);
    Ok(out)
}

/// Which tools of `harness` / `mode` are marked `_meta["antigravity/alwaysLoad"] = true`
/// so Antigravity loads them as native eager tools while staying well below its 20,000-token
/// `CustomizationBudget` even when a project adds external MCP servers (CON-229, journal#2571).
/// Niche/heavy `harness` tools (`game_*`, `pasm_*`, `plan_pipeline_*`, `protocol_*`,
/// `dashboard_tunnel_*`, `room_*`, `skill_create`/`edit`/`delete`, `debug_*`) stay lazy-loadable
/// via `call_mcp_tool` without risking eviction of core tools like `journal_add`.
fn is_eager_tool(name: &str, in_mode: bool) -> bool {
    if in_mode {
        return true;
    }
    name.starts_with("journal_")
        || name.starts_with("mindmap_")
        || name.starts_with("flowchart_")
        || name.starts_with("map_")
        || name.starts_with("chrome_")
        || name.starts_with("computer_")
        || matches!(
            name,
            "skill_list"
                | "skill_load"
                | "hook_list"
                | "hook_create"
                | "hook_delete"
                | "agent_list"
                | "agent_send"
                | "set_nick"
                | "telegram_send"
                | "callback_url"
                | "callback_check"
                | "callback_handlers"
                | "plugins_reload"
                | "ultimatool_reload"
                | "model_list"
                | "model_switch"
                | "monitor_start"
                | "monitor_stop"
                | "monitor_list"
                | "session_exit"
                | "room_post"
                | "room_read"
                | "debug_contract"
                | "debug_runs"
        )
}

/// Answers one message; `None` for a notification, which is not answered.
fn answer(message: &Value, tools: &[Rc<dyn Tool>], serving: &Serving) -> Option<Value> {
    let id = message.get("id")?.clone();
    let params = &message["params"];
    let result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => {
            let key = if serving.namespace.as_deref() == Some("mode") { "mcp_mode" } else { "mcp_harness" };
            let instructions = harness_context_default::prompts::load(Some(&serving.data_dir), serving.prompt_load, key);
            json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "harness", "version": env!("CARGO_PKG_VERSION")},
                "instructions": instructions,
            })
        }
        "ping" => json!({}),
        "tools/list" => {
            let in_mode = serving.namespace.as_deref() == Some("mode");
            let list: Vec<Value> = tools
                .iter()
                .map(|t| t.spec())
                .map(|s| {
                    let short = s.name.strip_prefix(MODE_PREFIX).unwrap_or(&s.name);
                    let mut obj = json!({
                        "name": short,
                        "description": s.description,
                        "inputSchema": s.schema,
                    });
                    if is_eager_tool(short, in_mode) {
                        obj["_meta"] = json!({"antigravity/alwaysLoad": true});
                    }
                    obj
                })
                .collect();
            json!({"tools": list})
        }
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            let Some(tool) = tools.iter().find(|t| t.spec().name.strip_prefix(MODE_PREFIX).unwrap_or(&t.spec().name) == name) else {
                return Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32602, "message": format!("no tool {name}")}}));
            };
            let mut input = if params["arguments"].is_object() { params["arguments"].clone() } else { json!({}) };
            // CON-256: While a session is in Research Pipeline, automatically attach the `research` tag
            // (deduplicated) to every `journal_add` entry so research findings are trivially filterable.
            if name == "journal_add" {
                let researching = serving.window.as_ref().is_some_and(|(window, tab)| {
                    Client::find(&serving.data_dir)
                        .and_then(|client| client.conversation_op(&json!({"window": window, "op": "research_active", "tab": tab})).ok())
                        .and_then(|v| v["researching"].as_bool())
                        .unwrap_or(false)
                });
                if researching {
                    harness_core::plan::inject_research_tag(&mut input);
                }
            }
            // What the program itself sends is its own to shape.
            // An agent's task is its master's to close (CON-109). A daemon that cannot say refuses nothing here.
            if name == "journal_close" || name == "journal_abandon" {
                let task = serving.window.as_ref().and_then(|(window, tab)| {
                    let client = Client::find(&serving.data_dir)?;
                    client.conversation_op(&json!({"window": window, "op": "slave_task", "tab": tab})).ok()?["task"].as_u64()
                });
                if harness_core::engine::closes_task(name, &input, task) {
                    return Some(json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": harness_core::engine::TASK_IS_THE_MASTERS}], "isError": true}}));
                }
            }
            let unknown = harness_core::engine::unknown_arguments(&tool.spec().schema, &input);
            if !unknown.is_empty() && name != "permission_ask" {
                let text = format!("invalid arguments: {name} has no argument {}", unknown.join(", "));
                return Some(json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": text}], "isError": true}}));
            }
            // What it may do was the agent's own permissions to settle.
            let cx = ToolContext { platform: harness_platform_native::platform(serving.data_dir.clone()), granted: tool.capabilities(&input).unwrap_or_default(), root: serving.root.clone() };
            let output = pollster::block_on(tool.execute(&input, &cx));
            json!({"content": [{"type": "text", "text": output.text}], "isError": output.is_error})
        }
        other => return Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("no method {other}")}})),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

/// Serves until its input ends.
pub fn serve(serving: &Serving, input: impl BufRead, mut output: impl Write) -> Result<(), String> {
    let tools = tools(serving)?;
    for line in input.lines() {
        let line = line.map_err(|e| e.to_string())?;
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(reply) = answer(&message, &tools, serving) {
            writeln!(output, "{reply}").map_err(|e| e.to_string())?;
            output.flush().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// How a delegate backend is told to start the `harness` and `mode` MCP servers for this tab.
pub fn config(program: &std::path::Path, root: &str, window: Option<&str>, tab: u64, isolated: bool, prompt_load: PromptLoad) -> String {
    let mut args = vec![json!("mcp"), json!("--root"), json!(root), json!("--prompt-load"), json!(prompt_load.as_str())];
    if let Some(window) = window {
        args.extend([json!("--window"), json!(window), json!("--tab"), json!(tab.to_string())]);
    }
    if isolated {
        args.push(json!("--isolated"));
    }
    let mut modes = args.clone();
    modes.extend([json!("--namespace"), json!("mode")]);
    json!({"mcpServers": {"harness": {"command": program.to_string_lossy(), "args": args}, "mode": {"command": program.to_string_lossy(), "args": modes}}}).to_string()
}

#[cfg(test)]
mod tests {

    /// CON-208: the harness's instructions and its workflow specification name the site, its
    /// docs and its index for agents.
    #[test]
    fn the_instructions_name_the_site_and_its_docs() {
        assert!(super::INSTRUCTIONS.contains("https://harness-multitool.dev/llms.txt"));
        let workflow = include_str!("../../../docs/agent-workflow.md");
        assert!(workflow.contains("https://harness-multitool.dev/llms.txt") && workflow.contains("https://harness-multitool.dev/docs"));
        assert!(workflow.lines().any(|l| l.starts_with("| W-19 |") && l.contains("llms.txt")), "W-19 is a row");
    }

    use super::*;

    #[test]
    fn it_speaks_mcp_and_its_tools_write_the_journal() {
        let dir = std::env::temp_dir().join(format!("mt-mcp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("root")).unwrap();
        let serving = Serving { data_dir: dir.clone(), root: dir.join("root").to_string_lossy().into_owned(), window: None, namespace: None, map_max_nodes: 200, search_max_linked: 100, isolated: false, prompt_load: PromptLoad::default() };
        let messages = [
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "journal_add", "arguments": {"body": "written over mcp", "category": "finding", "tags": ["mcp"]}}}),
            json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "journal_search", "arguments": {"query": "written over mcp"}}}),
            json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "no_such"}}),
            json!({"jsonrpc": "2.0", "id": 6, "method": "nonsense"}),
        ];
        let input: String = messages.iter().map(|m| format!("{m}\n")).collect();
        let mut out = Vec::new();
        serve(&serving, input.as_bytes(), &mut out).unwrap();
        let replies: Vec<Value> = String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(replies.len(), 6, "a notification gets no answer");
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
        let listed_tools = replies[1]["result"]["tools"].as_array().unwrap();
        let names: Vec<&str> = listed_tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"journal_add") && names.contains(&"mindmap_new") && names.contains(&"telegram_send"), "{names:?}");
        let eager: Vec<&Value> = listed_tools.iter().filter(|t| t["_meta"]["antigravity/alwaysLoad"] == json!(true)).collect();
        let eager_names: Vec<&str> = eager.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(eager_names.contains(&"journal_add") && eager_names.contains(&"mindmap_new") && eager_names.contains(&"telegram_send"), "{eager_names:?}");
        assert!(!eager_names.contains(&"game_invite") && !eager_names.contains(&"pasm_create"), "niche tools stay lazy to protect agy 20k budget (journal#2571)");
        // Include ~180 bytes/tool for agy's injected toolSummary; keep eager harness tools well under 10k tokens.
        let eager_bytes: usize = eager.iter().map(|t| t.to_string().len() + 180).sum();
        assert!(eager_bytes / 4 <= 10_000, "eager harness tools too large ({} est. tokens): risk of agy 20k truncation", eager_bytes / 4);
        assert_eq!(replies[2]["result"]["isError"], false, "{}", replies[2]);
        assert!(replies[3]["result"]["content"][0]["text"].as_str().unwrap().contains("written over mcp"), "{}", replies[3]);
        assert_eq!(replies[4]["error"]["code"], -32602);
        assert_eq!(replies[5]["error"]["code"], -32601);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// CON-114 over MCP: the server's own limit refuses the add past it, and the map keeps its nodes.
    #[test]
    fn the_mcp_server_refuses_a_node_past_its_limit() {
        let dir = std::env::temp_dir().join(format!("mt-mcp-limit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("root")).unwrap();
        let serving = Serving { data_dir: dir.clone(), root: dir.join("root").to_string_lossy().into_owned(), window: None, namespace: None, map_max_nodes: 2, search_max_linked: 100, isolated: false, prompt_load: PromptLoad::default() };
        let call = |id: u64, name: &str, arguments: Value| json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}});
        let messages = [
            call(1, "mindmap_new", json!({"title": "limited"})),
            call(2, "mindmap_add", json!({"map": 1, "text": "first", "kind": "note"})),
            call(3, "mindmap_add", json!({"map": 1, "text": "second", "kind": "note"})),
        ];
        let input: String = messages.iter().map(|m| format!("{m}\n")).collect();
        let mut out = Vec::new();
        serve(&serving, input.as_bytes(), &mut out).unwrap();
        let replies: Vec<Value> = String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0]["result"]["isError"], false, "{}", replies[0]);
        assert_eq!(replies[1]["result"]["isError"], false, "under the limit a node passes: {}", replies[1]);
        assert_eq!(replies[2]["result"]["isError"], true, "{}", replies[2]);
        let text = replies[2]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("holds 2 nodes") && text.contains("limit is 2"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// CON-229 & journal#2100: every shared utility and mode tool offered on the own loop is also
    /// served on the delegate `harness` + `mode` MCP servers (`callback_handlers`, `debug_contract`,
    /// `debug_runs`, skills, protocols, rooms, pipelines, games, callbacks, modes).
    #[test]
    fn every_shared_own_loop_tool_is_served_to_delegates_over_mcp() {
        let dir = std::env::temp_dir().join(format!("mt-mcp-parity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("root")).unwrap();
        let client = Client::new(&serde_json::from_value(json!({"port": 1, "admin": "x"})).unwrap());

        let harness_serving = Serving {
            data_dir: dir.clone(),
            root: dir.join("root").to_string_lossy().into_owned(),
            window: Some(("w1".into(), 1)),
            namespace: None,
            map_max_nodes: 200,
            search_max_linked: 100,
            isolated: false,
            prompt_load: PromptLoad::default(),
        };
        let mode_serving = Serving { namespace: Some("mode".into()), data_dir: dir.clone(), root: harness_serving.root.clone(), window: Some(("w1".into(), 1)), map_max_nodes: 200, search_max_linked: 100, isolated: false, prompt_load: PromptLoad::default() };
        let no_env = |_: &str| None;
        let mut offered: std::collections::HashSet<String> = tools_with_env(&harness_serving, Some(client.clone()), &no_env).unwrap().into_iter().map(|t| t.spec().name).collect();
        offered.extend(tools_with_env(&mode_serving, Some(client), &no_env).unwrap().into_iter().map(|t| t.spec().name));

        let expected = harness_tools_memory::NAMES
            .into_iter()
            .chain(harness_tools_memory::MORE)
            .chain(["telegram_send", "debug_contract", "debug_runs", "skill_list", "skill_load", "agent_list", "agent_send", "callback_url", "callback_check", "callback_handlers", "set_nick", "plugins_reload", "ultimatool_reload", "model_list", "model_switch", "monitor_start", "monitor_stop", "monitor_list", "session_exit", "mode__permission_ask", "mode__ask_user"])
            .chain(crate::chrome_tools::CHROME_TOOLS.iter().copied())
            .chain(crate::computer_tools::COMPUTER_TOOLS.iter().copied())
            .chain(crate::skills::WRITE_TOOLS)
            .chain(crate::protocols::READ_TOOLS)
            .chain(crate::protocols::WRITE_TOOLS)
            .chain(crate::message_hooks::READ_TOOLS)
            .chain(crate::message_hooks::WRITE_TOOLS)
            .chain(crate::host_tools::GAME_TOOLS)
            .chain(crate::host_tools::TUNNEL_TOOLS)
            .chain(crate::host_tools::PASM_TOOLS)
            .chain(crate::host_tools::PLAN_PIPELINE_TOOLS)
            .chain(crate::host_tools::ROOM_TOOLS)
            .chain(crate::host_tools::DELEGATE_MODE_TOOLS)
            .chain(crate::host_tools::MODE_TOOLS)
            .chain(crate::host_tools::PROTOCOL_MODE_TOOLS);
        for name in expected {
            assert!(offered.contains(name), "delegate MCP servers missing shared tool {name:?}");
        }
        let cfg = config(std::path::Path::new("/bin/mt"), "/r", Some("w"), 2, true, PromptLoad::Strong);
        assert!(cfg.contains("\"--isolated\"") && cfg.contains("\"--prompt-load\",\"strong\""), "{cfg}");
        let cfg_user = config(std::path::Path::new("/bin/mt"), "/r", Some("w"), 2, false, PromptLoad::Medium);
        assert!(!cfg_user.contains("\"--isolated\"") && cfg_user.contains("\"--prompt-load\",\"medium\""), "{cfg_user}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// CON-229 (A2): `multitool mcp` exposes Claude Code's user and project skills on `skill_list`
    /// and `skill_load` when `isolated: false`, and hides them when `isolated: true` (`CON-61`, `CON-108`).
    #[test]
    fn mcp_skill_list_and_load_bridge_user_claude_skills_unless_isolated() {
        let dir = std::env::temp_dir().join(format!("mt-mcp-skills-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("proj");
        let home = dir.join("home_user");
        let claude = home.join(".claude");
        std::fs::create_dir_all(root.join(".harness/skills/proj-only")).unwrap();
        std::fs::write(root.join(".harness/skills/proj-only/SKILL.md"), "---\nname: proj-only\ndescription: Project skill\n---\nProject body.\n").unwrap();
        std::fs::create_dir_all(claude.join("skills/rea-skill")).unwrap();
        std::fs::write(claude.join("skills/rea-skill/SKILL.md"), "---\nname: rea-skill\ndescription: Claude user skill\n---\nREA skill body.\n").unwrap();

        let env = |k: &str| match k {
            "HOME" | "USERPROFILE" => Some(home.to_string_lossy().into_owned()),
            "CLAUDE_CONFIG_DIR" => Some(claude.to_string_lossy().into_owned()),
            "MULTITOOL_HOME" => Some(home.join(".harness").to_string_lossy().into_owned()),
            _ => None,
        };
        let cx = ToolContext { platform: harness_platform_native::platform(dir.join("data")), granted: vec![], root: root.to_string_lossy().into_owned() };

        let user_serving = Serving {
            data_dir: dir.join("data"),
            root: root.to_string_lossy().into_owned(),
            window: None,
            namespace: None,
            map_max_nodes: 200,
            search_max_linked: 100,
            isolated: false,
            prompt_load: PromptLoad::default(),
        };
        let user_tools = tools_with_env(&user_serving, None, &env).unwrap();
        let list_tool = user_tools.iter().find(|t| t.spec().name == "skill_list").unwrap();
        let load_tool = user_tools.iter().find(|t| t.spec().name == "skill_load").unwrap();
        let listed = pollster::block_on(list_tool.execute(&json!({}), &cx)).text;
        assert!(listed.contains("proj-only") && listed.contains("rea-skill"), "user env lists Claude skills: {listed}");
        let loaded = pollster::block_on(load_tool.execute(&json!({"name": "rea-skill"}), &cx)).text;
        assert!(loaded.contains("REA skill body."), "{loaded}");

        let iso_serving = Serving { isolated: true, ..user_serving };
        let iso_tools = tools_with_env(&iso_serving, None, &env).unwrap();
        let iso_list = pollster::block_on(iso_tools.iter().find(|t| t.spec().name == "skill_list").unwrap().execute(&json!({}), &cx)).text;
        assert!(iso_list.contains("proj-only") && !iso_list.contains("rea-skill"), "isolated hides Claude user skills: {iso_list}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
