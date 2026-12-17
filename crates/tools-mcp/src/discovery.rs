//! Which MCP servers Claude Code and Codex would run in a project (CON-201), read from their own
//! files: nothing is started here.
//!
//! The order is the order of precedence, and the first server of a name wins:
//! 1. the harness's own (`[session.mcp_servers]`);
//! 2. Claude Code's local scope, `projects[<root>].mcpServers` of `.claude.json`;
//! 3. the project's `.mcp.json`, only the servers approved for it, as Claude Code asks for them;
//! 4. Claude Code's user scope, `mcpServers` of `.claude.json`;
//! 5. Claude Code's enabled plugins, as `plugin_<plugin>_<server>`, Claude Code's own name for them;
//! 6. Codex's `config.toml`, `[mcp_servers]`;
//! 7. Antigravity's `<gemini_dir>/config/mcp_config.json` and enabled Antigravity plugins.
//!
//! Both stdio servers (`command`) and HTTP/SSE servers (`url`, `headers`) are supported (CON-201, journal#1660).

use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// One MCP server, as it would be started (stdio command or HTTP/SSE URL, CON-201, journal#1660).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    /// Its name in tool names, `mcp__<name>__<tool>`: only `[A-Za-z0-9_-]`.
    pub name: String,
    /// Where it was found, for the user to see: `claude: user`, `plugin chrome-devtools-mcp`…
    pub source: String,
    pub command: String,
    pub args: Vec<String>,
    /// What it gets over the environment it starts in.
    pub env: BTreeMap<String, String>,
    /// For HTTP/SSE MCP servers (`type: "http" | "streamable-http" | "sse" | "remote"` or `url`): endpoint URL.
    pub url: Option<String>,
    /// HTTP headers sent with every JSON-RPC request for HTTP/SSE MCP servers.
    pub headers: BTreeMap<String, String>,
}

impl Server {
    pub fn is_http(&self) -> bool {
        self.url.is_some()
    }
}

/// The files the servers are read from.
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// The project's root, as Claude Code keys it in `.claude.json`.
    pub root: String,
    /// Claude Code's folder: `CLAUDE_CONFIG_DIR`, else `~/.claude`.
    pub claude_dir: Option<PathBuf>,
    /// The `.claude.json` files, in order: the user's own, then the profile's over it.
    pub claude_jsons: Vec<PathBuf>,
    /// Codex's folder: `CODEX_HOME`, else `~/.codex`.
    pub codex_home: Option<PathBuf>,
    /// Antigravity's Gemini folder: `MULTITOOL_AGY_GEMINI_DIR`, else `~/.gemini`.
    pub agy_gemini_dir: Option<PathBuf>,
    /// OpenCode's config folder: `MULTITOOL_OPENCODE_DIR/config/opencode`, else
    /// `XDG_CONFIG_HOME/opencode`, else `~/.config/opencode` (CON-237).
    pub opencode_config_dir: Option<PathBuf>,
    /// The harness's own servers, `{name: {command, args, env}}`.
    pub own: BTreeMap<String, Value>,
}

impl Places {
    /// Where they are for a session whose environment `read` gives (the window's), in `root`.
    /// `users_claude_json` names the user's own `.claude.json` when the window says it
    /// (`MULTITOOL_USERS_CLAUDE_JSON`, CON-145).
    pub fn from_env(read: &dyn Fn(&str) -> Option<String>, root: &str, own: BTreeMap<String, Value>) -> Places {
        let set = |name: &str| read(name).filter(|v| !v.is_empty());
        let home = set("HOME").or_else(|| set("USERPROFILE")).map(PathBuf::from);
        let claude_dir = set("CLAUDE_CONFIG_DIR").map(PathBuf::from).or_else(|| home.as_ref().map(|h| h.join(".claude")));
        let mut claude_jsons = Vec::new();
        let users = set("MULTITOOL_USERS_CLAUDE_JSON").map(PathBuf::from).or_else(|| match set("CLAUDE_CONFIG_DIR") {
            Some(dir) => Some(PathBuf::from(dir).join(".claude.json")),
            None => home.as_ref().map(|h| h.join(".claude.json")),
        });
        claude_jsons.extend(users);
        if let Some(profile) = set("CLAUDE_CONFIG_DIR").map(|d| PathBuf::from(d).join(".claude.json"))
            && !claude_jsons.contains(&profile)
        {
            claude_jsons.push(profile);
        }
        let codex_home = set("CODEX_HOME").map(PathBuf::from).or_else(|| home.as_ref().map(|h| h.join(".codex")));
        let agy_gemini_dir = set("MULTITOOL_AGY_GEMINI_DIR").map(PathBuf::from).or_else(|| home.as_ref().map(|h| h.join(".gemini")));
        let opencode_config_dir = set("MULTITOOL_OPENCODE_DIR")
            .map(|d| PathBuf::from(d).join("config").join("opencode"))
            .or_else(|| set("XDG_CONFIG_HOME").map(|d| PathBuf::from(d).join("opencode")))
            .or_else(|| home.as_ref().map(|h| h.join(".config").join("opencode")));
        Places { root: root.to_string(), claude_dir, claude_jsons, codex_home, agy_gemini_dir, opencode_config_dir, own }
    }
}

/// A name as Claude Code puts it in a tool's name: what is not a letter, a digit, `_` or `-`
/// becomes `_`.
pub fn tool_safe(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect()
}

fn json_file(path: &Path) -> Option<Value> {
    let raw = std::fs::read_to_string(path).ok()?;
    // Strip UTF-8 BOM (common on Windows when files are written by PowerShell 5.1 / Notepad).
    serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()
}

/// `${NAME}` and `${NAME:-default}` in `text`, from `vars`; a name it does not know is left.
pub fn expand(text: &str, vars: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("${") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 2..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[at..]);
            return out;
        };
        let inner = &after[..end];
        let (name, default) = match inner.split_once(":-") {
            Some((n, d)) => (n, Some(d)),
            None => (inner, None),
        };
        match vars(name).or_else(|| default.map(String::from)) {
            Some(value) => out.push_str(&value),
            None => out.push_str(&rest[at..at + 3 + end]),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// A server from its configuration: stdio (`{command, args, env}`) or HTTP/SSE (`{url, headers}`, journal#1660).
fn stdio(name: &str, source: &str, config: &Value, vars: &dyn Fn(&str) -> Option<String>) -> Option<Server> {
    let kind = config.get("type").and_then(Value::as_str);
    let is_http = matches!(kind, Some("http" | "streamable-http" | "sse" | "remote"))
        || (kind.is_none() && config.get("command").is_none() && config.get("url").and_then(Value::as_str).is_some());
    if is_http {
        let url = expand(config.get("url")?.as_str()?.trim(), vars);
        if url.is_empty() {
            return None;
        }
        let headers = config
            .get("headers")
            .and_then(Value::as_object)
            .map(|h| h.iter().filter_map(|(k, v)| Some((k.clone(), expand(v.as_str()?, vars)))).collect())
            .unwrap_or_default();
        return Some(Server {
            name: tool_safe(name),
            source: source.to_string(),
            command: String::new(),
            args: Vec::new(),
            env: BTreeMap::new(),
            url: Some(url),
            headers,
        });
    }
    if kind.is_some_and(|t| t != "stdio") {
        return None;
    }
    let command = config.get("command")?.as_str()?;
    let args = config.get("args").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(|s| expand(s, vars)).collect()).unwrap_or_default();
    let env = config.get("env").and_then(Value::as_object).map(|e| e.iter().filter_map(|(k, v)| Some((k.clone(), expand(v.as_str()?, vars)))).collect()).unwrap_or_default();
    Some(Server { name: tool_safe(name), source: source.to_string(), command: expand(command, vars), args, env, url: None, headers: BTreeMap::new() })
}

/// The servers of a `.mcp.json`-shaped file: `{mcpServers: {…}}`, or the map itself.
fn server_map(v: &Value) -> Map<String, Value> {
    match v.get("mcpServers").and_then(Value::as_object) {
        Some(map) => map.clone(),
        None => v.as_object().cloned().unwrap_or_default(),
    }
}

/// Claude Code's settings files for `root`, in order: the user's, the project's, its local one.
fn settings(places: &Places) -> Vec<Value> {
    let root = Path::new(&places.root);
    places.claude_dir.iter().map(|d| d.join("settings.json")).chain([root.join(".claude").join("settings.json"), root.join(".claude").join("settings.local.json")]).filter_map(|p| json_file(&p)).collect()
}

/// Whether a server of the project's `.mcp.json` was approved, as Claude Code keeps it: every one
/// (`enableAllProjectMcpServers`), or by name (`enabledMcpjsonServers`), and not refused
/// (`disabledMcpjsonServers`); in its settings or in the project's entry of `.claude.json`.
fn approved(name: &str, sources: &[Value]) -> bool {
    let names = |key: &str| sources.iter().any(|s| s[key].as_array().is_some_and(|a| a.iter().any(|n| n.as_str() == Some(name))));
    if names("disabledMcpjsonServers") {
        return false;
    }
    sources.iter().any(|s| s["enableAllProjectMcpServers"] == true) || names("enabledMcpjsonServers")
}

/// Every server found, by precedence; the first of a name wins.
pub fn servers(places: &Places, env: &dyn Fn(&str) -> Option<String>) -> Vec<Server> {
    let root = places.root.clone();
    let vars = |name: &str| if name == "CLAUDE_PROJECT_DIR" { Some(root.clone()) } else { env(name) };
    let mut found: Vec<Server> = Vec::new();
    let mut add = |server: Option<Server>| {
        if let Some(s) = server
            && !found.iter().any(|f| f.name == s.name)
            && s.name != "harness"
            && s.name != "mode"
        {
            found.push(s);
        }
    };
    for (name, config) in &places.own {
        add(stdio(name, "harness", config, &vars));
    }
    let jsons: Vec<Value> = places.claude_jsons.iter().filter_map(|p| json_file(p)).collect();
    // A profile's .claude.json is over the user's: its servers come first.
    for json in jsons.iter().rev() {
        for (name, config) in server_map(&json["projects"][&places.root]) {
            add(stdio(&name, "claude: local", &config, &vars));
        }
    }
    let settings = settings(places);
    if let Some(project) = json_file(&Path::new(&places.root).join(".mcp.json")) {
        let mut sources = settings.clone();
        sources.extend(jsons.iter().map(|j| j["projects"][&places.root].clone()));
        for (name, config) in server_map(&project) {
            if approved(&name, &sources) {
                add(stdio(&name, "claude: project .mcp.json", &config, &vars));
            }
        }
    }
    for json in jsons.iter().rev() {
        for (name, config) in json["mcpServers"].as_object().cloned().unwrap_or_default() {
            add(stdio(&name, "claude: user", &config, &vars));
        }
    }
    for plugin in plugins(places, &settings) {
        for server in plugin_servers(&plugin, &vars) {
            add(Some(server));
        }
    }
    if let Some(codex) = &places.codex_home {
        for server in codex_servers(&codex.join("config.toml"), &vars) {
            add(Some(server));
        }
    }
    if let Some(gemini) = &places.agy_gemini_dir {
        for server in agy_servers(&gemini.join("config").join("mcp_config.json"), "agy", &vars) {
            add(Some(server));
        }
    }
    for plugin in enabled_agy_plugins(places) {
        let p_root = plugin.root.to_string_lossy().into_owned();
        let p_vars = |name: &str| if name == "PLUGIN_ROOT" { Some(p_root.clone()) } else { vars(name) };
        for server in agy_servers(&plugin.root.join("mcp_config.json"), &format!("agy plugin {}", plugin.name), &p_vars) {
            add(Some(server));
        }
    }
    for server in opencode_servers(&Path::new(&places.root).join("opencode.json"), "opencode: project", &vars) {
        add(Some(server));
    }
    if let Some(oc) = &places.opencode_config_dir {
        for server in opencode_servers(&oc.join("opencode.json"), "opencode", &vars) {
            add(Some(server));
        }
    }
    found
}

/// Names of stdio MCP servers that `delegate` already loads natively from its own configuration
/// files (`claude-code`, `codex`, `agy`, `opencode`), so `multitool` never injects a duplicate
/// alongside the delegate's native copy (CON-237).
pub fn native_server_names(places: &Places, delegate: &str, env: &dyn Fn(&str) -> Option<String>) -> BTreeSet<String> {
    let root = places.root.clone();
    let vars = |name: &str| if name == "CLAUDE_PROJECT_DIR" { Some(root.clone()) } else { env(name) };
    let mut names = BTreeSet::new();
    match delegate {
        "claude-code" => {
            let jsons: Vec<Value> = places.claude_jsons.iter().filter_map(|p| json_file(p)).collect();
            for json in jsons.iter().rev() {
                for (name, config) in server_map(&json["projects"][&places.root]) {
                    if let Some(s) = stdio(&name, "claude: local", &config, &vars) {
                        names.insert(s.name);
                    }
                }
            }
            let st = settings(places);
            if let Some(project) = json_file(&Path::new(&places.root).join(".mcp.json")) {
                let mut sources = st.clone();
                sources.extend(jsons.iter().map(|j| j["projects"][&places.root].clone()));
                for (name, config) in server_map(&project) {
                    if approved(&name, &sources)
                        && let Some(s) = stdio(&name, "claude: project .mcp.json", &config, &vars)
                    {
                        names.insert(s.name);
                    }
                }
            }
            for json in jsons.iter().rev() {
                for (name, config) in json["mcpServers"].as_object().cloned().unwrap_or_default() {
                    if let Some(s) = stdio(&name, "claude: user", &config, &vars) {
                        names.insert(s.name);
                    }
                }
            }
            for plugin in plugins(places, &st) {
                for server in plugin_servers(&plugin, &vars) {
                    names.insert(server.name);
                }
            }
        }
        "codex" => {
            if let Some(codex) = &places.codex_home {
                for server in codex_servers(&codex.join("config.toml"), &vars) {
                    names.insert(server.name);
                }
            }
        }
        "agy" => {
            if let Some(gemini) = &places.agy_gemini_dir {
                for server in agy_servers(&gemini.join("config").join("mcp_config.json"), "agy", &vars) {
                    names.insert(server.name);
                }
            }
            for plugin in enabled_agy_plugins(places) {
                let p_root = plugin.root.to_string_lossy().into_owned();
                let p_vars = |name: &str| if name == "PLUGIN_ROOT" { Some(p_root.clone()) } else { vars(name) };
                for server in agy_servers(&plugin.root.join("mcp_config.json"), &format!("agy plugin {}", plugin.name), &p_vars) {
                    names.insert(server.name);
                }
            }
        }
        "opencode" => {
            for server in opencode_servers(&Path::new(&places.root).join("opencode.json"), "opencode: project", &vars) {
                names.insert(server.name);
            }
            if let Some(oc) = &places.opencode_config_dir {
                for server in opencode_servers(&oc.join("opencode.json"), "opencode", &vars) {
                    names.insert(server.name);
                }
            }
        }
        _ => {}
    }
    names
}

/// Discovered + `[session.mcp_servers]` MCP servers to inject into `delegate`, excluding any
/// server whose name `delegate` already loads natively (CON-237).
pub fn servers_for_delegate(places: &Places, delegate: &str, env: &dyn Fn(&str) -> Option<String>) -> Vec<Server> {
    let native = native_server_names(places, delegate, env);
    servers(places, env).into_iter().filter(|s| !native.contains(&s.name)).collect()
}

/// A plugin of Claude Code that is on for the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plugin {
    pub name: String,
    pub marketplace: String,
    /// Where it is installed: `CLAUDE_PLUGIN_ROOT`.
    pub root: PathBuf,
    /// Its data folder: `CLAUDE_PLUGIN_DATA`.
    pub data: PathBuf,
}

/// The plugins on for the project: `enabledPlugins` of the settings (a later file over an earlier
/// one), each where `installed_plugins.json` says, for the user or for this project.
pub fn enabled_plugins(places: &Places) -> Vec<Plugin> {
    plugins(places, &settings(places))
}

fn plugins(places: &Places, settings: &[Value]) -> Vec<Plugin> {
    let Some(dir) = &places.claude_dir else { return Vec::new() };
    let mut on: BTreeMap<String, bool> = BTreeMap::new();
    for s in settings {
        for (id, value) in s["enabledPlugins"].as_object().cloned().unwrap_or_default() {
            on.insert(id, value == true);
        }
    }
    let installed = json_file(&dir.join("plugins").join("installed_plugins.json")).unwrap_or_default();
    let root = Path::new(&places.root);
    on.into_iter()
        .filter(|(_, on)| *on)
        .filter_map(|(id, _)| {
            let (name, marketplace) = id.split_once('@')?;
            let entries = installed["plugins"][&id].as_array()?;
            let entry = entries.iter().find(|e| e["scope"] == "user").or_else(|| entries.iter().find(|e| e["projectPath"].as_str().is_some_and(|p| root.starts_with(p))))?;
            let at = PathBuf::from(entry["installPath"].as_str()?);
            Some(Plugin { name: name.to_string(), marketplace: marketplace.to_string(), data: dir.join("plugins").join("data").join(format!("{name}-{marketplace}")), root: at })
        })
        .collect()
}

/// A plugin's servers: its `plugin.json` `mcpServers` (a map, or a file by its path), else its
/// `.mcp.json`, else its `mcp.json`.
fn plugin_servers(plugin: &Plugin, vars: &dyn Fn(&str) -> Option<String>) -> Vec<Server> {
    let root = plugin.root.to_string_lossy().into_owned();
    let data = plugin.data.to_string_lossy().into_owned();
    let vars = |name: &str| match name {
        "CLAUDE_PLUGIN_ROOT" => Some(root.clone()),
        "CLAUDE_PLUGIN_DATA" => Some(data.clone()),
        _ => vars(name),
    };
    let declared = json_file(&plugin.root.join(".claude-plugin").join("plugin.json")).and_then(|p| p.get("mcpServers").cloned());
    let map = match declared {
        Some(Value::Object(map)) => map,
        Some(Value::String(file)) => json_file(&plugin.root.join(expand(&file, &vars))).map(|v| server_map(&v)).unwrap_or_default(),
        _ => [".mcp.json", "mcp.json"].iter().find_map(|f| json_file(&plugin.root.join(f))).map(|v| server_map(&v)).unwrap_or_default(),
    };
    map.iter()
        .filter_map(|(name, config)| {
            let mut server = stdio(&format!("plugin_{}_{}", plugin.name, name), &format!("plugin {}", plugin.name), config, &vars)?;
            server.env.entry("CLAUDE_PLUGIN_ROOT".into()).or_insert_with(|| root.clone());
            server.env.entry("CLAUDE_PLUGIN_DATA".into()).or_insert_with(|| data.clone());
            Some(server)
        })
        .collect()
}

/// Codex's servers, `[mcp_servers.<name>]` with `command`, `args` and `env`; one with
/// `enabled = false` is left out.
fn codex_servers(file: &Path, vars: &dyn Fn(&str) -> Option<String>) -> Vec<Server> {
    let Some(text) = std::fs::read_to_string(file).ok() else { return Vec::new() };
    let Ok(config) = text.parse::<toml::Table>() else { return Vec::new() };
    let Some(servers) = config.get("mcp_servers").and_then(toml::Value::as_table) else { return Vec::new() };
    servers
        .iter()
        .filter_map(|(name, server)| {
            let json = serde_json::to_value(server).ok()?;
            if json["enabled"] == false {
                return None;
            }
            stdio(name, "codex", &json, vars)
        })
        .collect()
}

/// An enabled Antigravity plugin (`<root>/.agents/plugins/<dir>` or `<gemini>/config/plugins/<dir>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgyPlugin {
    pub name: String,
    pub root: PathBuf,
}

/// Antigravity plugins enabled for this workspace or user (`config.json` `plugins.<dir>.enabled`
/// overriding `plugin.json` `disabled`, workspace plugins before global ones).
pub fn enabled_agy_plugins(places: &Places) -> Vec<AgyPlugin> {
    let config = places
        .agy_gemini_dir
        .as_ref()
        .and_then(|g| json_file(&g.join("config").join("config.json")))
        .unwrap_or_default();
    let mut dirs = vec![Path::new(&places.root).join(".agents").join("plugins")];
    if let Some(g) = &places.agy_gemini_dir {
        dirs.push(g.join("config").join("plugins"));
    }
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for base in dirs {
        let Ok(entries) = std::fs::read_dir(&base) else { continue };
        let mut items: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        items.sort();
        for folder in items {
            let Some(dir_name) = folder.file_name().and_then(|n| n.to_str()).map(str::to_string) else { continue };
            let manifest = json_file(&folder.join("plugin.json")).unwrap_or_default();
            let default_on = manifest.get("disabled").and_then(Value::as_bool) != Some(true);
            let enabled = config["plugins"][&dir_name]
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(default_on);
            if !enabled {
                continue;
            }
            let name = manifest.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(&dir_name).to_string();
            if !seen.contains(&name) {
                seen.push(name.clone());
                out.push(AgyPlugin { name, root: folder });
            }
        }
    }
    out
}

/// Antigravity's stdio MCP servers from `mcp_config.json` (`disabled: true` is skipped).
fn agy_servers(file: &Path, source: &str, vars: &dyn Fn(&str) -> Option<String>) -> Vec<Server> {
    let Some(v) = json_file(file) else { return Vec::new() };
    server_map(&v)
        .into_iter()
        .filter(|(_, cfg)| cfg.get("disabled").and_then(Value::as_bool) != Some(true))
        .filter_map(|(name, cfg)| stdio(&name, source, &cfg, vars))
        .collect()
}

/// OpenCode's stdio MCP servers from `opencode.json` (`mcp.<name>` with `type: "local"` or
/// `command: [bin, ...args]` and optional `environment` map; `enabled: false` is skipped, CON-237).
fn opencode_servers(file: &Path, source: &str, vars: &dyn Fn(&str) -> Option<String>) -> Vec<Server> {
    let Some(v) = json_file(file) else { return Vec::new() };
    let Some(map) = v.get("mcp").and_then(Value::as_object) else { return Vec::new() };
    map.iter()
        .filter_map(|(name, cfg)| {
            if cfg.get("enabled").and_then(Value::as_bool) == Some(false) {
                return None;
            }
            if cfg.get("type").and_then(Value::as_str).is_some_and(|t| matches!(t, "remote" | "http" | "sse" | "streamable-http"))
                || (cfg.get("command").is_none() && cfg.get("url").and_then(Value::as_str).is_some())
            {
                let url = expand(cfg.get("url")?.as_str()?.trim(), vars);
                if url.is_empty() {
                    return None;
                }
                let headers = cfg
                    .get("headers")
                    .and_then(Value::as_object)
                    .map(|h| h.iter().filter_map(|(k, val)| Some((k.clone(), expand(val.as_str()?, vars)))).collect())
                    .unwrap_or_default();
                return Some(Server {
                    name: tool_safe(name),
                    source: source.to_string(),
                    command: String::new(),
                    args: Vec::new(),
                    env: BTreeMap::new(),
                    url: Some(url),
                    headers,
                });
            }
            if cfg.get("type").and_then(Value::as_str).is_some_and(|t| t != "local" && t != "stdio") {
                return None;
            }
            let (command, args) = if let Some(arr) = cfg.get("command").and_then(Value::as_array) {
                let mut items = arr.iter().filter_map(Value::as_str).map(|s| expand(s, vars));
                let cmd = items.next()?;
                (cmd, items.collect())
            } else {
                let cmd = expand(cfg.get("command")?.as_str()?, vars);
                let args = cfg
                    .get("args")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).map(|s| expand(s, vars)).collect())
                    .unwrap_or_default();
                (cmd, args)
            };
            let env = cfg
                .get("environment")
                .or_else(|| cfg.get("env"))
                .and_then(Value::as_object)
                .map(|e| e.iter().filter_map(|(k, val)| Some((k.clone(), expand(val.as_str()?, vars)))).collect())
                .unwrap_or_default();
            Some(Server { name: tool_safe(name), source: source.to_string(), command, args, env, url: None, headers: BTreeMap::new() })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn every_source_is_found_by_precedence_and_disabled_ones_are_not() {
        let t = tempfile::tempdir().unwrap();
        let (claude, codex, root) = (t.path().join("claude"), t.path().join("codex"), t.path().join("app"));
        let root_s = root.to_string_lossy().into_owned();
        let users_json = t.path().join(".claude.json");
        write(
            &users_json,
            &json!({
                "mcpServers": {"rea": {"command": "npx", "args": ["-y", "rea"], "env": {"K": "${HOME_X:-dflt}"}}, "web": {"type": "http", "url": "https://x"}, "dup": {"command": "user-dup"}, "harness": {"command": "no"}},
                "projects": {root_s.clone(): {"mcpServers": {"dup": {"command": "local-dup"}}, "enabledMcpjsonServers": ["ok"]}}
            })
            .to_string(),
        );
        write(&root.join(".mcp.json"), &json!({"mcpServers": {"ok": {"command": "proj", "args": ["${CLAUDE_PROJECT_DIR}/x"]}, "unasked": {"command": "evil"}}}).to_string());
        write(&claude.join("settings.json"), &json!({"enabledPlugins": {"cd@m": true, "uv@m": true, "off@m": false, "gone@m": true}}).to_string());
        let installed = |name: &str| claude.join(format!("plugins/cache/m/{name}/1"));
        write(
            &claude.join("plugins/installed_plugins.json"),
            &json!({"version": 2, "plugins": {
                "cd@m": [{"scope": "user", "installPath": installed("cd")}],
                "uv@m": [{"scope": "project", "projectPath": t.path(), "installPath": installed("uv")}],
                "off@m": [{"scope": "user", "installPath": installed("off")}]
            }})
            .to_string(),
        );
        write(&installed("cd").join(".claude-plugin/plugin.json"), &json!({"name": "cd", "mcpServers": {"chrome-devtools": {"command": "npx", "args": ["${CLAUDE_PLUGIN_ROOT}/s.js"]}}}).to_string());
        write(&installed("cd").join(".mcp.json"), &json!({"ignored": {"command": "no"}}).to_string());
        write(&installed("uv").join(".mcp.json"), &json!({"browser-use": {"command": "uvx", "args": ["${CLAUDE_PLUGIN_DATA}"]}}).to_string());
        write(&installed("off").join(".mcp.json"), &json!({"x": {"command": "no"}}).to_string());
        write(&codex.join("config.toml"), "[mcp_servers.cx]\ncommand = \"codex-srv\"\nargs = [\"a\"]\n[mcp_servers.cx.env]\nT = \"1\"\n[mcp_servers.dead]\ncommand = \"d\"\nenabled = false\n");
        let agy = t.path().join("gemini");
        write(&agy.join("config/mcp_config.json"), &json!({"mcpServers": {"agy-srv": {"command": "agy-mcp", "args": ["--x"]}, "agy-off": {"command": "no", "disabled": true}}}).to_string());
        write(&agy.join("config/plugins/my-plug/plugin.json"), &json!({"name": "my-plug"}).to_string());
        write(&agy.join("config/plugins/my-plug/mcp_config.json"), &json!({"mcpServers": {"plug-srv": {"command": "${PLUGIN_ROOT}/bin"}}}).to_string());
        write(&agy.join("config/plugins/off-plug/plugin.json"), &json!({"name": "off-plug", "disabled": true}).to_string());
        write(&agy.join("config/plugins/off-plug/mcp_config.json"), &json!({"mcpServers": {"dead-plug": {"command": "no"}}}).to_string());
        let places = Places { root: root_s.clone(), claude_dir: Some(claude.clone()), claude_jsons: vec![users_json], codex_home: Some(codex), agy_gemini_dir: Some(agy.clone()), opencode_config_dir: None, own: [("mine".to_string(), json!({"command": "own"}))].into() };
        let found = servers(&places, &|_| None);
        let names: Vec<(&str, &str, &str)> = found.iter().map(|s| (s.name.as_str(), s.source.as_str(), s.command.as_str())).collect();
        assert_eq!(
            names,
            [
                ("mine", "harness", "own"),
                ("dup", "claude: local", "local-dup"),
                ("ok", "claude: project .mcp.json", "proj"),
                ("rea", "claude: user", "npx"),
                ("web", "claude: user", ""),
                ("plugin_cd_chrome-devtools", "plugin cd", "npx"),
                ("plugin_uv_browser-use", "plugin uv", "uvx"),
                ("cx", "codex", "codex-srv"),
                ("agy-srv", "agy", "agy-mcp"),
                ("plug-srv", "agy plugin my-plug", &format!("{}/bin", agy.join("config").join("plugins").join("my-plug").display())),
            ]
        );
        let get = |n: &str| found.iter().find(|s| s.name == n).unwrap().clone();
        assert_eq!(get("rea").env["K"], "dflt", "a default of an unset variable");
        assert_eq!(get("web").url.as_deref(), Some("https://x"), "HTTP MCP server discovered");
        assert_eq!(get("ok").args, [format!("{root_s}/x")]);
        assert_eq!(get("plugin_cd_chrome-devtools").args, [format!("{}/s.js", installed("cd").display())]);
        assert_eq!(get("plugin_uv_browser-use").args, [claude.join("plugins").join("data").join("uv-m").to_string_lossy().into_owned()]);
        assert_eq!(get("plugin_uv_browser-use").env["CLAUDE_PLUGIN_ROOT"], installed("uv").to_string_lossy());
        assert_eq!(get("cx").env["T"], "1");
    }

    #[test]
    fn places_follow_the_window_environment() {
        let env: BTreeMap<&str, &str> = [("HOME", "/h"), ("CLAUDE_CONFIG_DIR", "/p/claude"), ("MULTITOOL_USERS_CLAUDE_JSON", "/h/.claude.json")].into();
        let p = Places::from_env(&|n| env.get(n).map(|v| v.to_string()), "/app", BTreeMap::new());
        assert_eq!(p.claude_dir, Some(PathBuf::from("/p/claude")));
        assert_eq!(p.claude_jsons, [PathBuf::from("/h/.claude.json"), PathBuf::from("/p/claude/.claude.json")]);
        assert_eq!(p.codex_home, Some(PathBuf::from("/h/.codex")));
        let plain: BTreeMap<&str, &str> = [("HOME", "/h")].into();
        let p = Places::from_env(&|n| plain.get(n).map(|v| v.to_string()), "/app", BTreeMap::new());
        assert_eq!((p.claude_dir, p.claude_jsons), (Some(PathBuf::from("/h/.claude")), vec![PathBuf::from("/h/.claude.json")]));
    }

    #[test]
    fn names_and_variables() {
        assert_eq!(tool_safe("plugin:a b:c"), "plugin_a_b_c");
        let vars = |n: &str| (n == "A").then(|| "1".to_string());
        assert_eq!(expand("x${A}y${B}z${B:-2}${", &vars), "x1y${B}z2${");
        // Windows PowerShell / Notepad UTF-8 BOM must not break JSON discovery (CON-237).
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("bom.json");
        std::fs::write(&p, "\u{feff}{\"mcpServers\":{\"rea\":{\"command\":\"npx.cmd\"}}}").unwrap();
        assert_eq!(json_file(&p).unwrap()["mcpServers"]["rea"]["command"], "npx.cmd");
    }

    #[test]
    fn opencode_discovery_and_per_delegate_native_deduplication() {
        let t = tempfile::tempdir().unwrap();
        let (claude, codex, agy, oc, root) = (
            t.path().join("claude"),
            t.path().join("codex"),
            t.path().join("gemini"),
            t.path().join("opencode-cfg"),
            t.path().join("app"),
        );
        let root_s = root.to_string_lossy().into_owned();
        let users_json = t.path().join(".claude.json");
        write(&users_json, &json!({"mcpServers": {"rea": {"command": "npx", "args": ["-y", "rea-agents", "mcp"]}}}).to_string());
        write(&codex.join("config.toml"), "[mcp_servers.cx]\ncommand = \"codex-srv\"\n");
        write(&agy.join("config/mcp_config.json"), &json!({"mcpServers": {"agy-srv": {"command": "agy-mcp"}}}).to_string());
        write(
            &oc.join("opencode.json"),
            &json!({
                "mcp": {
                    "oc-srv": {"type": "local", "command": ["npx", "-y", "oc-mcp"], "environment": {"K": "V"}},
                    "oc-remote": {"type": "remote", "url": "https://example.com"},
                    "oc-off": {"type": "local", "command": ["no"], "enabled": false}
                }
            })
            .to_string(),
        );
        // Simulate `rea` also synced into `[session.mcp_servers]` (multitool level).
        let mut own = BTreeMap::new();
        own.insert("rea".into(), json!({"command": "npx", "args": ["-y", "rea-agents", "mcp"]}));
        own.insert("mt-only".into(), json!({"command": "mt-bin"}));

        let places = Places {
            root: root_s,
            claude_dir: Some(claude),
            claude_jsons: vec![users_json],
            codex_home: Some(codex),
            agy_gemini_dir: Some(agy),
            opencode_config_dir: Some(oc),
            own,
        };

        let all = servers(&places, &|_| None);
        let oc_srv = all.iter().find(|s| s.name == "oc-srv").expect("opencode local MCP discovered");
        assert_eq!(oc_srv.command, "npx");
        assert_eq!(oc_srv.args, ["-y", "oc-mcp"]);
        assert_eq!(oc_srv.env.get("K").map(String::as_str), Some("V"));
        let oc_remote = all.iter().find(|s| s.name == "oc-remote").expect("opencode remote HTTP MCP discovered");
        assert_eq!(oc_remote.url.as_deref(), Some("https://example.com"));
        assert!(!all.iter().any(|s| s.name == "oc-off"));

        let names_for = |delegate: &str| -> Vec<String> {
            servers_for_delegate(&places, delegate, &|_| None).into_iter().map(|s| s.name).collect()
        };
        // Claude Code already loads `rea` natively -> excluded; gets `mt-only`, `cx`, `agy-srv`, `oc-srv`.
        let for_claude = names_for("claude-code");
        assert!(!for_claude.contains(&"rea".to_string()), "must not duplicate claude native rea: {for_claude:?}");
        assert!(for_claude.contains(&"mt-only".to_string()) && for_claude.contains(&"cx".to_string()) && for_claude.contains(&"agy-srv".to_string()) && for_claude.contains(&"oc-srv".to_string()));

        // Codex excludes `cx`, gets `rea`, `mt-only`, `agy-srv`, `oc-srv`.
        let for_codex = names_for("codex");
        assert!(!for_codex.contains(&"cx".to_string()), "{for_codex:?}");
        assert!(for_codex.contains(&"rea".to_string()) && for_codex.contains(&"oc-srv".to_string()));

        // Antigravity excludes `agy-srv`, gets `rea`, `mt-only`, `cx`, `oc-srv`.
        let for_agy = names_for("agy");
        assert!(!for_agy.contains(&"agy-srv".to_string()), "{for_agy:?}");
        assert!(for_agy.contains(&"rea".to_string()) && for_agy.contains(&"oc-srv".to_string()));

        // OpenCode excludes `oc-srv`, gets `rea`, `mt-only`, `cx`, `agy-srv`.
        let for_oc = names_for("opencode");
        assert!(!for_oc.contains(&"oc-srv".to_string()), "{for_oc:?}");
        assert!(for_oc.contains(&"rea".to_string()) && for_oc.contains(&"agy-srv".to_string()));
    }
}
