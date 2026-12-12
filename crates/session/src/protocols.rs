//! Protocols (CON-223, journal#2087, journal#2093, journal#2094): one portable Markdown file a person
//! who is not an engineer hands to an agent, to get one concrete result done the right way.
//!
//! `<name>/PROTOCOL.md` starts with YAML frontmatter between `---` lines (`protocol: 1`, `name`,
//! `title`, `description`, optional `author` and `version`), then plain sections, each a `## `
//! heading: Goal and Result (a checklist) are required; Ask first, Rules, Steps and Alternatives are
//! not. A protocol grants nothing: it is text, shown to the person before it binds a session.
//!
//! They live in `<project>/.harness/protocols/` and the user's `~/.harness/protocols/` (MULTITOOL_HOME's
//! when set); the project's wins on a name. Five tools serve them on every adapter: `protocol_list`,
//! `protocol_show`, and `protocol_create`, `protocol_edit`, `protocol_delete`, which ask the user.

use std::path::{Path, PathBuf};

use harness_api::*;
pub use harness_protocols::{FILE, FORMAT, MAX_BYTES, Protocol, compose, frontmatter, parse, skeleton, valid_name};
use serde_json::{Value, json};

/// One protocol found in a library.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub protocol: Protocol,
    /// "project" or "user".
    pub from: String,
    pub path: PathBuf,
}

/// Where the user's own protocols are: MULTITOOL_HOME's, else `~/.harness`'s.
pub fn users_dir(read: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let set = |n: &str| read(n).filter(|v| !v.is_empty());
    set("MULTITOOL_HOME").map(|d| PathBuf::from(d).join("protocols")).or_else(|| set("HOME").or_else(|| set("USERPROFILE")).map(|h| PathBuf::from(h).join(".harness").join("protocols")))
}

/// A project's protocols folder.
pub fn project_dir(root: &str) -> PathBuf {
    Path::new(root).join(".harness").join("protocols")
}

fn read_dir(dir: &Path, from: &str) -> Vec<Found> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<Found> = entries
        .flatten()
        .map(|e| e.path())
        .map(|folder| folder.join(FILE))
        .filter(|path| path.is_file())
        .filter_map(|path| {
            let text = std::fs::read_to_string(&path).ok()?;
            let protocol = parse(&text).ok()?;
            Some(Found { protocol, from: from.to_string(), path })
        })
        .collect();
    out.sort_by(|a, b| a.protocol.name.cmp(&b.protocol.name));
    out
}

/// The public protocols of harness-multitool's repository (protocols/, journal#2095), in this binary
/// (journal#2102): the library's last, after the project's and the user's.
pub const BUILT_IN: &[(&str, &str)] = &[
    ("creator-one-page-site", include_str!("../../../protocols/creator-one-page-site/PROTOCOL.md")),
    ("event-landing-rsvp", include_str!("../../../protocols/event-landing-rsvp/PROTOCOL.md")),
    ("personal-cv-portfolio", include_str!("../../../protocols/personal-cv-portfolio/PROTOCOL.md")),
    ("reverse-engineering", include_str!("../../../protocols/reverse-engineering/PROTOCOL.md")),
    ("service-price-list", include_str!("../../../protocols/service-price-list/PROTOCOL.md")),
    ("telegram-faq-intake-bot", include_str!("../../../protocols/telegram-faq-intake-bot/PROTOCOL.md")),
];

fn built_in() -> Vec<Found> {
    BUILT_IN
        .iter()
        .filter_map(|(name, text)| Some(Found { protocol: parse(text).ok()?, from: "multitool".to_string(), path: PathBuf::from(format!("multitool's protocols/{name}/{FILE}")) }))
        .collect()
}

/// The library: the project's protocols, then the user's, then multitool's own, each only where the
/// ones before have not taken its name.
pub fn library(root: &str, users: Option<&Path>) -> Vec<Found> {
    let mut out = read_dir(&project_dir(root), "project");
    let more = users.map(|u| read_dir(u, "user")).unwrap_or_default().into_iter().chain(built_in());
    for found in more {
        if !out.iter().any(|f| f.protocol.name == found.protocol.name) {
            out.push(found);
        }
    }
    out
}

/// A protocol by its name in the library, or by a file's path (relative to the project or absolute).
pub fn find(root: &str, users: Option<&Path>, wanted: &str) -> Result<Found, String> {
    let wanted = wanted.trim();
    let as_path = {
        let p = Path::new(wanted);
        if p.is_absolute() { p.to_path_buf() } else { Path::new(root).join(p) }
    };
    if wanted.contains('/') || wanted.contains('\\') || wanted.ends_with(".md") {
        // A protocol's folder names its PROTOCOL.md.
        let as_path = if as_path.is_dir() { as_path.join(FILE) } else { as_path };
        let bytes = std::fs::metadata(&as_path).map_err(|e| format!("{}: {e}", as_path.display()))?.len();
        if bytes as usize > MAX_BYTES {
            return Err(format!("a protocol is at most {} KB: {} is {} KB", MAX_BYTES / 1024, as_path.display(), bytes.div_ceil(1024)));
        }
        let text = std::fs::read_to_string(&as_path).map_err(|e| format!("{}: {e}", as_path.display()))?;
        let protocol = parse(&text).map_err(|e| format!("{}: {e}", as_path.display()))?;
        return Ok(Found { protocol, from: "file".into(), path: as_path });
    }
    let all = library(root, users);
    all.iter().find(|f| f.protocol.name == wanted).cloned().ok_or_else(|| {
        if all.is_empty() {
            format!("no protocol {wanted:?}: there is none in .harness/protocols of the project or of the user")
        } else {
            format!("no protocol {wanted:?}; there are: {}", all.iter().map(|f| f.protocol.name.as_str()).collect::<Vec<_>>().join(", "))
        }
    })
}

/// Default live catalogue URL pointing directly to `protocols/index.json` in the public
/// `harness-multitool` repository so protocol updates reach users without upgrading the binary
/// (CON-223 amended, journal#2659).
pub const SITE_CATALOGUE_URL: &str = "https://raw.githubusercontent.com/codefather-labs/harness-multitool/main/protocols/index.json";
const MAX_CATALOGUE_BYTES: usize = 256 * 1024;

/// One protocol summary returned by the live site catalogue (`GET /protocols/index.json`).
#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct RemoteEntry {
    pub name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub url: String,
    #[serde(default, alias = "raw_url")]
    pub file_url: String,
}

/// Resolve the live catalogue URL from `MULTITOOL_PROTOCOLS_URL` (default `SITE_CATALOGUE_URL`;
/// `"off"`, `"0"`, or `"none"` disables remote fetching).
pub fn catalogue_url_from_env() -> Option<String> {
    match std::env::var("MULTITOOL_PROTOCOLS_URL") {
        Ok(v) => {
            let v = v.trim();
            if v.is_empty() {
                Some(SITE_CATALOGUE_URL.to_string())
            } else if matches!(v.to_ascii_lowercase().as_str(), "off" | "0" | "none") {
                None
            } else {
                Some(v.to_string())
            }
        }
        Err(_) => Some(SITE_CATALOGUE_URL.to_string()),
    }
}

/// Rewrite browser blob URLs (GitHub and GitLab) for `.md` files to their raw Markdown URLs.
fn rewrite_browser_md_url(link: &str) -> String {
    if let Some(rest) = link.strip_prefix("https://github.com/") {
        let mut parts = rest.splitn(4, '/');
        if let (Some(owner), Some(repo), Some("blob"), Some(tail)) = (parts.next(), parts.next(), parts.next(), parts.next())
            && !owner.is_empty()
            && !repo.is_empty()
            && !tail.is_empty()
        {
            return format!("https://raw.githubusercontent.com/{owner}/{repo}/{tail}");
        }
    }
    if link.starts_with("https://") && link.contains("/-/blob/") {
        return link.replacen("/-/blob/", "/-/raw/", 1);
    }
    link.to_string()
}

/// The file a link names: a deep link (https://harness-multitool.dev/protocols/<name>) is its folder,
/// whose file is `<link>/PROTOCOL.md`; a link to a .md file is itself (with GitHub/GitLab browser
/// `blob` URLs rewritten to raw Markdown). https only, but for this machine (http://127.0.0.1,
/// http://localhost), which tests serve.
pub fn file_url(link: &str) -> Result<String, String> {
    let link = link.trim();
    let local = link.starts_with("http://127.0.0.1") || link.starts_with("http://localhost");
    if !link.starts_with("https://") && !local {
        return Err(format!("a protocol's link is https: {link:?}"));
    }
    let link = link.split(['?', '#']).next().unwrap_or(link).trim_end_matches('/');
    Ok(if link.to_ascii_lowercase().ends_with(".md") { rewrite_browser_md_url(link) } else { format!("{link}/{FILE}") })
}

/// Fetch the live public protocol catalogue from `url` (default `SITE_CATALOGUE_URL`, 5s timeout,
/// bounded size). Accepts either `{"protocols": [...]}` or a top-level JSON array `[...]`.
pub fn fetch_remote_catalogue(url: &str) -> Result<Vec<RemoteEntry>, String> {
    use std::io::Read;
    let url = url.trim();
    let local = url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost");
    if !url.starts_with("https://") && !local {
        return Err(format!("a protocol catalogue url is https: {url:?}"));
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(5))).http_status_as_error(false).build().into();
    let mut response = agent.get(url).call().map_err(|e| format!("fetching {url}: {e}"))?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(format!("{url} answered {status}"));
    }
    let mut bytes = Vec::new();
    response.body_mut().as_reader().take(MAX_CATALOGUE_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|e| format!("reading {url}: {e}"))?;
    if bytes.len() > MAX_CATALOGUE_BYTES {
        return Err(format!("{url} is over {} KB", MAX_CATALOGUE_BYTES / 1024));
    }
    let parsed: Value = serde_json::from_slice(&bytes).map_err(|e| format!("parsing {url}: {e}"))?;
    let raw_items = if let Some(arr) = parsed.as_array() {
        arr.clone()
    } else if let Some(arr) = parsed.get("protocols").and_then(Value::as_array) {
        arr.clone()
    } else {
        return Err(format!("{url}: expected JSON array or {{\"protocols\": [...]}}"));
    };
    let mut out = Vec::new();
    for item in raw_items {
        if let Ok(entry) = serde_json::from_value::<RemoteEntry>(item)
            && valid_name(&entry.name).is_ok()
        {
            out.push(entry);
        }
    }
    Ok(out)
}

/// Build the merged protocol list for `protocol_list` with precedence:
/// `project > user > site > multitool` (offline fallback).
pub fn list_with_remote(root: &str, users: Option<&Path>, catalogue_url: Option<&str>) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    for found in read_dir(&project_dir(root), "project").into_iter().chain(users.map(|u| read_dir(u, "user")).unwrap_or_default()) {
        if seen.insert(found.protocol.name.clone()) {
            out.push(json!({
                "name": found.protocol.name,
                "title": found.protocol.title,
                "description": found.protocol.description,
                "from": found.from,
            }));
        }
    }

    if let Some(url) = catalogue_url
        && let Ok(remote) = fetch_remote_catalogue(url)
    {
        for entry in remote {
            if seen.insert(entry.name.clone()) {
                let mut obj = json!({
                    "name": entry.name,
                    "title": if entry.title.is_empty() { entry.name.clone() } else { entry.title },
                    "description": entry.description,
                    "from": "site",
                });
                if !entry.url.is_empty() {
                    obj["url"] = Value::String(entry.url);
                }
                if !entry.file_url.is_empty() {
                    obj["file_url"] = Value::String(entry.file_url);
                }
                out.push(obj);
            }
        }
    }

    for found in built_in() {
        if seen.insert(found.protocol.name.clone()) {
            out.push(json!({
                "name": found.protocol.name,
                "title": found.protocol.title,
                "description": found.protocol.description,
                "from": found.from,
            }));
        }
    }

    out
}

/// A protocol fetched by its link: at most 64 KB, and a protocol by the parser, or refused.
pub fn fetch(link: &str) -> Result<(Protocol, String), String> {
    use std::io::Read;
    let url = file_url(link)?;
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(30))).http_status_as_error(false).build().into();
    let mut response = agent.get(&url).call().map_err(|e| format!("fetching {url}: {e}"))?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(format!("{url} answered {status}: no protocol there"));
    }
    let mut bytes = Vec::new();
    response.body_mut().as_reader().take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|e| format!("reading {url}: {e}"))?;
    if bytes.len() > MAX_BYTES {
        return Err(format!("{url} is over {} KB: not a protocol this harness reads", MAX_BYTES / 1024));
    }
    let text = String::from_utf8(bytes).map_err(|_| format!("{url} is not text"))?;
    let protocol = parse(&text).map_err(|e| format!("{url}: {e}"))?;
    Ok((protocol, url))
}

/// A protocol put into the project's library (journal#2097, journal#2101): `.harness/protocols/<name>/PROTOCOL.md`.
/// The same file there already is fine; a different one of that name is kept, and this refused.
pub fn install(root: &str, protocol: &Protocol) -> Result<(PathBuf, bool), String> {
    let path = project_dir(root).join(&protocol.name).join(FILE);
    match std::fs::read_to_string(&path) {
        Ok(there) if there == protocol.text => Ok((path, false)),
        Ok(_) => Err(format!("a different protocol named {} is already at {}: it is kept; remove it or rename one first", protocol.name, path.display())),
        Err(_) => {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            std::fs::write(&path, &protocol.text).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok((path, true))
        }
    }
}

// --- Tools ------------------------------------------------------------------------------------

/// Where protocols are written: the project's folder and the user's.
#[derive(Debug, Clone, Default)]
pub struct Places {
    pub root: PathBuf,
    pub users: Option<PathBuf>,
}

impl Places {
    /// From a session's environment; a harness of its own (`sandboxed`) keeps the user's inside it.
    pub fn from_env(read: &dyn Fn(&str) -> Option<String>, root: &str, sandboxed: Option<&Path>) -> Places {
        let users = match sandboxed {
            Some(home) => Some(home.join("protocols")),
            None => users_dir(read),
        };
        Places { root: root.into(), users }
    }

    fn file(&self, scope: &str, name: &str) -> Result<PathBuf, String> {
        valid_name(name)?;
        let dir = match scope {
            "project" => project_dir(&self.root.to_string_lossy()),
            "user" => self.users.clone().ok_or("no home folder for the user's protocols")?,
            other => return Err(format!("scope is project or user, not {other:?}")),
        };
        Ok(dir.join(name).join(FILE))
    }
}

/// `protocol_list`.
pub struct ProtocolList {
    pub places: std::sync::Arc<Places>,
}

/// `protocol_show`.
pub struct ProtocolShow {
    pub places: std::sync::Arc<Places>,
}

/// `protocol_create`, `protocol_edit`, `protocol_delete`.
pub struct ProtocolWrite {
    pub name: &'static str,
    pub places: std::sync::Arc<Places>,
}

pub const READ_TOOLS: [&str; 2] = ["protocol_list", "protocol_show"];
pub const WRITE_TOOLS: [&str; 4] = ["protocol_create", "protocol_edit", "protocol_delete", "protocol_get"];

impl Tool for ProtocolList {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "protocol_list".into(),
            description: "The protocols available (CON-223), each by name, title, description and source: the project's (.harness/protocols), the user's (~/.harness/protocols), the live public catalogue from harness-multitool.dev, and built-in fallbacks. A protocol is a file of rules and a result a person hands you for one action; it runs only when the person asks for it and approves it (mode__protocol).".into(),
            schema: json!({"type": "object", "properties": {}}),
        }
    }

    fn capabilities(&self, _input: &Value) -> Result<Vec<Capability>, String> {
        Ok(vec![])
    }

    fn execute<'a>(&'a self, _input: &'a Value, cx: &'a ToolContext) -> BoxFuture<'a, ToolOutput> {
        let list = list_with_remote(&cx.root, self.places.users.as_deref(), catalogue_url_from_env().as_deref());
        let text = if list.is_empty() {
            "No protocols here: none in .harness/protocols of the project or of the user.".to_string()
        } else {
            json!({"protocols": list}).to_string()
        };
        Box::pin(std::future::ready(ToolOutput::ok(text)))
    }
}

impl Tool for ProtocolShow {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "protocol_show".into(),
            description: "Read one protocol whole, by its name in the library or by the path of a protocol's PROTOCOL.md or its folder, or of a .md file the person sent: its text, and whether it is a valid protocol and why not. Reading it binds nothing.".into(),
            schema: json!({"type": "object", "properties": {"name": {"type": "string", "description": "A name from protocol_list, or a file's path."}}, "required": ["name"]}),
        }
    }

    fn capabilities(&self, _input: &Value) -> Result<Vec<Capability>, String> {
        Ok(vec![])
    }

    fn execute<'a>(&'a self, input: &'a Value, cx: &'a ToolContext) -> BoxFuture<'a, ToolOutput> {
        let wanted = input["name"].as_str().unwrap_or_default();
        let answer = match find(&cx.root, self.places.users.as_deref(), wanted) {
            Ok(f) => ToolOutput::ok(format!("Protocol {} ({}), from {}, {}:\n\n{}", f.protocol.name, f.protocol.title, f.from, f.path.display(), f.protocol.text.trim())),
            Err(e) => ToolOutput::error(e),
        };
        Box::pin(std::future::ready(answer))
    }
}

impl ProtocolWrite {
    fn target(&self, input: &Value) -> Result<(String, String, PathBuf), String> {
        let name = input["name"].as_str().map(str::trim).unwrap_or_default().to_string();
        let scope = input["scope"].as_str().unwrap_or("project").to_string();
        let file = self.places.file(&scope, &name)?;
        Ok((name, scope, file))
    }

    fn run(&self, input: &Value) -> Result<String, String> {
        if self.name == "protocol_get" {
            let link = input["link"].as_str().unwrap_or_default();
            let (protocol, url) = fetch(link)?;
            let (path, written) = install(&self.places.root.to_string_lossy(), &protocol)?;
            return Ok(format!(
                "{} the protocol {} ({}) from {url} at {}. It binds nothing yet: to run it, the person approves it (mode__protocol {{\"name\": \"{}\"}}).\n\n{}",
                if written { "Saved" } else { "Already had" },
                protocol.name,
                protocol.title,
                path.display(),
                protocol.name,
                protocol.text.trim()
            ));
        }
        let (name, scope, file) = self.target(input)?;
        let write = |text: &str| -> Result<(), String> {
            let checked = parse(text)?;
            if checked.name != name {
                return Err(format!("the file's name is {:?}, not {name:?}", checked.name));
            }
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))
        };
        match self.name {
            "protocol_create" => {
                if file.exists() {
                    return Err(format!("the {scope} protocol {name} exists already: change it with protocol_edit"));
                }
                let s = |k: &str| input[k].as_str().unwrap_or_default();
                write(&compose(&name, s("title"), s("description"), s("body")))?;
                Ok(format!("Created the {scope} protocol {name} at {}.", file.display()))
            }
            "protocol_edit" => {
                let old = std::fs::read_to_string(&file).map_err(|_| format!("there is no {scope} protocol {name} at {}", file.display()))?;
                let old = parse(&old).map_err(|e| format!("{}: {e}", file.display()))?;
                let body_of = |text: &str| frontmatter(text).map_or(String::new(), |(_, b)| b.trim().to_string());
                let pick = |k: &str, was: &str| input[k].as_str().map_or_else(|| was.to_string(), str::to_string);
                let text = compose(&name, &pick("title", &old.title), &pick("description", &old.description), &pick("body", &body_of(&old.text)));
                write(&text)?;
                Ok(format!("Changed the {scope} protocol {name} at {}.", file.display()))
            }
            _ => {
                if !file.exists() {
                    return Err(format!("there is no {scope} protocol {name} at {}", file.display()));
                }
                let folder = file.parent().expect("a protocol's file is in its folder");
                std::fs::remove_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
                Ok(format!("Removed the {scope} protocol {name} from {}.", file.display()))
            }
        }
    }
}

impl Tool for ProtocolWrite {
    fn spec(&self) -> ToolSpec {
        let scope = json!({"type": "string", "enum": ["project", "user"], "description": "project: this project's .harness/protocols; user: your ~/.harness/protocols, for every project."});
        let (description, schema) = match self.name {
            "protocol_create" => (
                "Write a protocol (CON-223): one file a person hands an agent to get one concrete result done right, reusable by others with the same case. Write it for someone who is not an engineer. body is Markdown with `## ` sections: Goal (required), Ask first, Rules, Steps, Alternatives (what to offer when the person does not like something), Result (required, a checklist of what the agent shows at the end). Never put a secret in it. name: lowercase letters, digits and hyphens. Asks the user.",
                json!({"type": "object", "properties": {"name": {"type": "string"}, "title": {"type": "string"}, "description": {"type": "string", "description": "One line: what you get."}, "body": {"type": "string"}, "scope": scope}, "required": ["name", "title", "description", "body", "scope"]}),
            ),
            "protocol_edit" => (
                "Change a protocol of the library: its title, description or body (what is not given stays). The result must still be a valid protocol. Asks the user.",
                json!({"type": "object", "properties": {"name": {"type": "string"}, "scope": scope, "title": {"type": "string"}, "description": {"type": "string"}, "body": {"type": "string"}}, "required": ["name", "scope"]}),
            ),
            "protocol_get" => (
                "Download a protocol a person gave you by its link (https://harness-multitool.dev/protocols/<name>, a raw .md URL, or a GitHub/GitLab browser blob .md URL) into this project's .harness/protocols/<name>/PROTOCOL.md, and read it. At most 64 KB, and only a valid protocol; a different one of that name already there is kept. It binds nothing: the person approves it first. Asks the user.",
                json!({"type": "object", "properties": {"link": {"type": "string"}}, "required": ["link"]}),
            ),
            _ => ("Remove a protocol from the library, the project's or the user's by scope: its file goes. A session it binds now keeps its text until it ends. Asks the user.", json!({"type": "object", "properties": {"name": {"type": "string"}, "scope": scope}, "required": ["name", "scope"]})),
        };
        ToolSpec { name: self.name.into(), description: description.into(), schema }
    }

    fn capabilities(&self, input: &Value) -> Result<Vec<Capability>, String> {
        if self.name == "protocol_get" {
            let url = file_url(input["link"].as_str().unwrap_or_default())?;
            let host = url.split("://").nth(1).unwrap_or(&url).split('/').next().unwrap_or_default().to_string();
            return Ok(vec![Capability::Host(host), Capability::WritePath(project_dir(&self.places.root.to_string_lossy()).to_string_lossy().into_owned())]);
        }
        let (_, _, file) = self.target(input)?;
        Ok(vec![Capability::WritePath(file.to_string_lossy().into_owned())])
    }

    fn execute<'a>(&'a self, input: &'a Value, _cx: &'a ToolContext) -> BoxFuture<'a, ToolOutput> {
        let answer = match self.run(input) {
            Ok(text) => ToolOutput::ok(text),
            Err(e) => ToolOutput::error(e),
        };
        Box::pin(std::future::ready(answer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const GOOD: &str = "---\nprotocol: 1\nname: one-page\ntitle: A page\ndescription: Your own page.\nauthor: someone\n---\n\n## Goal\nOne page.\n\n## Ask first\n- What it is for.\n\n## Rules\n- Plain HTML.\n\n## Alternatives\n- If not X, Y.\n\n## Result\n- [ ] A phone screenshot.\n- [ ] The files in a folder.\n3. How to publish it.\n";

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mt-protocols-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_projects_protocol_wins_and_a_file_is_found_by_its_path() {
        let root = temp("lib");
        let users = root.join("home-protocols");
        let put = |dir: &Path, name: &str, text: &str| {
            std::fs::create_dir_all(dir.join(name)).unwrap();
            std::fs::write(dir.join(name).join(FILE), text).unwrap();
        };
        put(&project_dir(&root.to_string_lossy()), "one-page", GOOD);
        put(&users, "one-page", &GOOD.replace("title: A page", "title: The user's"));
        put(&users, "other", &GOOD.replace("name: one-page", "name: other"));
        put(&users, "broken", "not one");
        std::fs::write(users.join("stray.md"), GOOD).unwrap();
        let root_s = root.to_string_lossy().into_owned();
        let all = library(&root_s, Some(&users));
        assert_eq!(all.iter().filter(|f| f.from != "multitool").map(|f| (f.protocol.name.as_str(), f.from.as_str())).collect::<Vec<_>>(), vec![("one-page", "project"), ("other", "user")]);
        assert_eq!(find(&root_s, Some(&users), "one-page").unwrap().protocol.title, "A page");
        std::fs::write(root.join("sent.md"), GOOD.replace("name: one-page", "name: sent")).unwrap();
        let sent = find(&root_s, Some(&users), "sent.md").unwrap();
        assert_eq!((sent.protocol.name.as_str(), sent.from.as_str()), ("sent", "file"));
        let folder = find(&root_s, Some(&users), ".harness/protocols/one-page").unwrap();
        assert!(folder.path.ends_with("one-page/PROTOCOL.md"), "a folder names its PROTOCOL.md: {}", folder.path.display());
        assert!(find(&root_s, Some(&users), "nope").unwrap_err().contains("one-page, other, creator-one-page-site"), "multitool's own last");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn create_edit_delete_write_and_remove_the_file() {
        let root = temp("write");
        let places = std::sync::Arc::new(Places { root: root.clone(), users: Some(root.join("home")) });
        let tool = |name| ProtocolWrite { name, places: places.clone() };
        let body = "## Goal\nOne page.\n\n## Result\n- A screenshot.";
        let made = tool("protocol_create").run(&json!({"name": "page", "title": "A page", "description": "Yours.", "body": body, "scope": "project"})).unwrap();
        let file = project_dir(&root.to_string_lossy()).join("page").join(FILE);
        assert!(made.contains("Created") && file.is_file());
        assert!(tool("protocol_create").run(&json!({"name": "page", "title": "t", "description": "d", "body": body, "scope": "project"})).unwrap_err().contains("exists already"));
        assert!(tool("protocol_create").run(&json!({"name": "bad", "title": "t", "description": "d", "body": "## Goal\nx", "scope": "project"})).unwrap_err().contains("Result"), "an invalid one is refused");
        assert!(!project_dir(&root.to_string_lossy()).join("bad").exists(), "and nothing is written");
        tool("protocol_edit").run(&json!({"name": "page", "scope": "project", "title": "A better page"})).unwrap();
        let p = parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!((p.title.as_str(), p.description.as_str(), p.result.len()), ("A better page", "Yours.", 1), "what is not given stays");
        tool("protocol_create").run(&json!({"name": "page", "title": "t", "description": "d", "body": body, "scope": "user"})).unwrap();
        assert!(root.join("home/page/PROTOCOL.md").is_file());
        tool("protocol_delete").run(&json!({"name": "page", "scope": "project"})).unwrap();
        assert!(!file.exists() && !file.parent().unwrap().exists(), "its folder goes");
        assert!(tool("protocol_delete").run(&json!({"name": "page", "scope": "project"})).unwrap_err().contains("no project protocol"));
        assert!(tool("protocol_create").capabilities(&json!({"name": "../x", "scope": "project"})).is_err(), "a name cannot leave the folder");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A link's file: a deep link's is its PROTOCOL.md; GitHub/GitLab browser blob .md URLs rewrite to raw; http only for this machine.
    #[test]
    fn a_link_names_its_file() {
        assert_eq!(file_url("https://harness-multitool.dev/protocols/one-page").unwrap(), "https://harness-multitool.dev/protocols/one-page/PROTOCOL.md");
        assert_eq!(file_url("https://harness-multitool.dev/protocols/one-page/?from=ig#x").unwrap(), "https://harness-multitool.dev/protocols/one-page/PROTOCOL.md");
        assert_eq!(file_url("https://x.dev/p/one/PROTOCOL.md").unwrap(), "https://x.dev/p/one/PROTOCOL.md");
        assert_eq!(
            file_url("https://github.com/codefather-labs/harness-multitool/blob/main/protocols/reverse-engineering/PROTOCOL.md").unwrap(),
            "https://raw.githubusercontent.com/codefather-labs/harness-multitool/main/protocols/reverse-engineering/PROTOCOL.md"
        );
        assert_eq!(
            file_url("https://github.com/org/repo/blob/v1.0/custom.md?plain=1#L1").unwrap(),
            "https://raw.githubusercontent.com/org/repo/v1.0/custom.md"
        );
        assert_eq!(
            file_url("https://gitlab.com/group/sub/project/-/blob/main/protocols/demo/PROTOCOL.md").unwrap(),
            "https://gitlab.com/group/sub/project/-/raw/main/protocols/demo/PROTOCOL.md"
        );
        assert!(file_url("http://example.com/p").is_err() && file_url("ftp://x/p").is_err() && file_url("/etc/passwd").is_err());
        assert!(file_url("http://127.0.0.1:9/p").is_ok());
    }

    /// CON-223 amended (journal#2659): live site catalogue merges with local and built-in protocols
    /// with precedence project > user > site > multitool, and falls back to built-in when offline.
    #[test]
    fn remote_catalogue_fetches_merges_and_falls_back_offline() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let payload = json!({
            "protocols": [
                {
                    "name": "one-page",
                    "title": "Remote One Page",
                    "description": "Shadowed by project.",
                    "url": "https://harness-multitool.dev/protocols/one-page",
                    "file_url": "https://harness-multitool.dev/protocols/one-page/PROTOCOL.md"
                },
                {
                    "name": "reverse-engineering",
                    "title": "Live Reverse Engineering",
                    "description": "From live site.",
                    "url": "https://harness-multitool.dev/protocols/reverse-engineering",
                    "file_url": "https://harness-multitool.dev/protocols/reverse-engineering/PROTOCOL.md"
                },
                {
                    "name": "fresh-community-proto",
                    "title": "Fresh Community Protocol",
                    "description": "Only on the live site.",
                    "url": "https://harness-multitool.dev/protocols/fresh-community-proto",
                    "raw_url": "https://harness-multitool.dev/protocols/fresh-community-proto/PROTOCOL.md"
                }
            ]
        })
        .to_string();
        let served = std::thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap();
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                let (status, body) = match path.as_str() {
                    "/protocols/index.json" => ("200 OK", payload.clone()),
                    _ => ("500 Internal Server Error", String::new()),
                };
                let _ = write!(stream, "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            }
        });

        let root = temp("remote-list");
        let root_s = root.to_string_lossy().into_owned();
        let proj = project_dir(&root_s).join("one-page");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::write(proj.join(FILE), GOOD).unwrap();

        let live_url = format!("http://127.0.0.1:{port}/protocols/index.json");
        let merged = list_with_remote(&root_s, None, Some(&live_url));
        let find_entry = |n: &str| merged.iter().find(|v| v["name"] == n).cloned().expect(n);

        // Precedence: project wins over site
        assert_eq!(find_entry("one-page")["from"], "project");
        assert_eq!(find_entry("one-page")["title"], "A page");
        // Site wins over multitool built-in and carries url/file_url
        assert_eq!(find_entry("reverse-engineering")["from"], "site");
        assert_eq!(find_entry("reverse-engineering")["title"], "Live Reverse Engineering");
        assert_eq!(find_entry("reverse-engineering")["url"], "https://harness-multitool.dev/protocols/reverse-engineering");
        // Site-only protocol appears with raw_url aliased into file_url
        assert_eq!(find_entry("fresh-community-proto")["from"], "site");
        assert_eq!(find_entry("fresh-community-proto")["file_url"], "https://harness-multitool.dev/protocols/fresh-community-proto/PROTOCOL.md");
        // Built-in protocols not on the mock site still appear as multitool fallback
        assert_eq!(find_entry("creator-one-page-site")["from"], "multitool");

        // Offline / 500 fallback: still returns local + built-in cleanly without failing
        let broken_url = format!("http://127.0.0.1:{port}/broken");
        let fallback = list_with_remote(&root_s, None, Some(&broken_url));
        assert!(fallback.iter().any(|v| v["name"] == "one-page" && v["from"] == "project"));
        assert!(fallback.iter().any(|v| v["name"] == "reverse-engineering" && v["from"] == "multitool"));
        assert!(!fallback.iter().any(|v| v["name"] == "fresh-community-proto"));

        served.join().unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// journal#2096, journal#2097: a deep link from a server is fetched, checked and put into the
    /// project; a different one of the name is kept; an over-long or invalid one is refused.
    #[test]
    fn a_protocol_comes_by_its_link_into_the_project() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = std::thread::spawn(move || {
            for stream in listener.incoming().take(4) {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap();
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                let (status, body) = match path.as_str() {
                    "/protocols/one-page/PROTOCOL.md" => ("200 OK", GOOD.to_string()),
                    "/protocols/big/PROTOCOL.md" => ("200 OK", "x".repeat(MAX_BYTES + 10)),
                    "/protocols/junk/PROTOCOL.md" => ("200 OK", "not a protocol".to_string()),
                    _ => ("404 Not Found", String::new()),
                };
                let _ = write!(stream, "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            }
        });
        let base = format!("http://127.0.0.1:{port}/protocols");
        let (p, url) = fetch(&format!("{base}/one-page")).unwrap();
        assert_eq!((p.name.as_str(), url), ("one-page", format!("{base}/one-page/PROTOCOL.md")));
        assert!(fetch(&format!("{base}/big")).unwrap_err().contains("over 64 KB"));
        assert!(fetch(&format!("{base}/junk")).unwrap_err().contains("frontmatter"));
        assert!(fetch(&format!("{base}/none")).unwrap_err().contains("404"));
        served.join().unwrap();
        let root = temp("install");
        let root_s = root.to_string_lossy().into_owned();
        let (path, written) = install(&root_s, &p).unwrap();
        assert!(written && path == project_dir(&root_s).join("one-page").join(FILE) && std::fs::read_to_string(&path).unwrap() == GOOD);
        assert!(!install(&root_s, &p).unwrap().1, "the same file again is fine, not written twice");
        std::fs::write(&path, GOOD.replace("A page", "Theirs")).unwrap();
        assert!(install(&root_s, &p).unwrap_err().contains("is kept"));
        assert!(std::fs::read_to_string(&path).unwrap().contains("Theirs"), "never written over");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// journal#2102: every public protocol of the repository is in the binary, and nothing else.
    #[test]
    fn the_built_in_protocols_are_the_repositorys() {
        let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../protocols"));
        let mut folders: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        folders.sort();
        let mut names: Vec<String> = BUILT_IN.iter().map(|(n, _)| n.to_string()).collect();
        names.sort();
        assert_eq!(names, folders, "add the new folder to BUILT_IN");
        assert_eq!(built_in().len(), BUILT_IN.len(), "each one reads");
        let index_text = std::fs::read_to_string(dir.join("index.json")).expect("protocols/index.json exists");
        let index_val: Value = serde_json::from_str(&index_text).expect("protocols/index.json is valid JSON");
        let mut index_names: Vec<String> = index_val["protocols"]
            .as_array()
            .expect("protocols array")
            .iter()
            .filter_map(|v| v["name"].as_str().map(str::to_string))
            .collect();
        index_names.sort();
        assert_eq!(index_names, folders, "keep protocols/index.json in sync with protocols/");
        let root = temp("built-in");
        let all = library(&root.to_string_lossy(), None);
        assert!(all.iter().any(|f| f.protocol.name == "creator-one-page-site" && f.from == "multitool"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
