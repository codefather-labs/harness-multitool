//! Native Chrome extension host, installer, and status CLI (CON-233, IF-29).
//!
//! Chrome Native Messaging launches a single executable with no extra arguments, communicating
//! over stdin/stdout with 4-byte little-endian length-prefixed JSON messages. `multitool chrome
//! install` writes a thin wrapper script (`native-host.sh` / `native-host.bat`) invoking
//! `multitool chrome native-host`, unpacks the MV3 extension into `<data_dir>/chrome-extension/`,
//! and registers the Native Messaging Host manifest for Chrome, Chromium, and Brave.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use harness_daemon::client::Client;
use serde_json::{Value, json};

pub const HOST_NAME: &str = "dev.harness_multitool.chrome";
pub const DEFAULT_EXTENSION_ID: &str = "pabakhomgkfabbgchmpkgjcheeaenjak";

const EXT_MANIFEST: &str = include_str!("../../../assets/chrome-extension/manifest.json");
const EXT_BACKGROUND: &str = include_str!("../../../assets/chrome-extension/background.js");
const EXT_POPUP_HTML: &str = include_str!("../../../assets/chrome-extension/popup.html");
const EXT_POPUP_JS: &str = include_str!("../../../assets/chrome-extension/popup.js");

/// Maximum single Native Messaging frame we accept (16 MB).
const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// Reads one 4-byte little-endian length-prefixed JSON message from `r`.
/// Returns `Ok(None)` on clean EOF.
pub fn read_native_message<R: Read>(r: &mut R) -> io::Result<Option<Value>> {
    let mut len_buf = [0u8; 4];
    match r.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("invalid native message length: {len}")));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    let val: Value = serde_json::from_slice(&buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(Some(val))
}

/// Writes one 4-byte little-endian length-prefixed JSON message to `w`.
pub fn write_native_message<W: Write>(w: &mut W, msg: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(msg).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let len = u32::try_from(bytes.len()).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "message too large"))?;
    w.write_all(&len.to_le_bytes())?;
    w.write_all(&bytes)?;
    w.flush()
}

/// Reassembles chunked replies sent by `background.js` when a payload (e.g. screenshot) exceeds
/// Chrome Native Messaging's 1 MB per-message limit.
#[derive(Default)]
struct ChunkAssembler {
    parts: HashMap<String, (usize, Vec<Option<String>>)>,
}

impl ChunkAssembler {
    fn push(&mut self, msg: &Value) -> Option<Value> {
        let id = msg["id"].as_str()?.to_string();
        let index = msg["index"].as_u64()? as usize;
        let total = msg["total"].as_u64()? as usize;
        let data = msg["data"].as_str()?.to_string();
        if total == 0 || index >= total {
            return None;
        }
        let entry = self.parts.entry(id.clone()).or_insert_with(|| (0, vec![None; total]));
        if entry.1.len() != total {
            return None;
        }
        if entry.1[index].is_none() {
            entry.1[index] = Some(data);
            entry.0 += 1;
        }
        if entry.0 == total {
            let (_, chunks) = self.parts.remove(&id)?;
            let joined: String = chunks.into_iter().flatten().collect();
            serde_json::from_str::<Value>(&joined).ok()
        } else {
            None
        }
    }
}

/// Runs the Chrome Native Messaging stdio host bridging Chrome ↔ `multitool-daemon`.
pub fn run_native_host(data_dir: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let client = Client::find_or_start(data_dir, &exe)?;
    let host_id = format!("nh-{}", std::process::id());
    let stop = Arc::new(AtomicBool::new(false));
    let stdout = Arc::new(Mutex::new(io::stdout()));

    // Register immediately so `multitool chrome status` sees the host even before `hello`.
    let _ = client.chrome_hello(&host_id, None, None, None);

    // Poller thread: drains commands queued in the daemon and writes them to Chrome stdout.
    let poll_client = client.clone();
    let poll_host = host_id.clone();
    let poll_stop = stop.clone();
    let poll_out = stdout.clone();
    let poller = std::thread::spawn(move || {
        while !poll_stop.load(Ordering::SeqCst) {
            match poll_client.chrome_next(&poll_host, 20_000, None) {
                Ok(reply) => {
                    if reply["replaced"] == true {
                        // A newer Chrome native-host took over; keep alive only if Chrome stays open.
                        std::thread::sleep(Duration::from_secs(2));
                        continue;
                    }
                    if let Some(cmds) = reply["commands"].as_array() {
                        for cmd in cmds {
                            let wire = json!({
                                "type": "cmd",
                                "id": cmd["id"],
                                "op": cmd["op"],
                                "params": cmd["params"],
                            });
                            let mut out = poll_out.lock().expect("stdout");
                            if write_native_message(&mut *out, &wire).is_err() {
                                poll_stop.store(true, Ordering::SeqCst);
                                return;
                            }
                        }
                    }
                }
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        }
    });

    // Reader loop: reads Native Messaging frames from Chrome stdin and forwards to daemon.
    let mut stdin = io::stdin();
    let mut chunks = ChunkAssembler::default();
    while !stop.load(Ordering::SeqCst) {
        match read_native_message(&mut stdin) {
            Ok(Some(msg)) => {
                let kind = msg["type"].as_str().unwrap_or_default();
                if kind == "hello" {
                    let _ = client.chrome_hello(
                        &host_id,
                        msg["extension_version"].as_str(),
                        msg["browser"].as_str(),
                        msg["tabs_count"].as_u64(),
                    );
                } else if kind == "reply" {
                    forward_reply(&client, &msg);
                } else if kind == "chunk"
                    && let Some(full) = chunks.push(&msg)
                {
                    forward_reply(&client, &full);
                }
            }
            Ok(None) | Err(_) => break,
        }
    }

    stop.store(true, Ordering::SeqCst);
    let _ = client.chrome_bye(&host_id);
    let _ = poller.join();
    Ok(())
}

fn forward_reply(client: &Client, msg: &Value) {
    let id = msg["id"].as_str().unwrap_or_default();
    let ok = msg["ok"].as_bool().unwrap_or(false);
    let result = msg["result"].clone();
    let error = msg["error"].as_str();
    let tabs_count = msg["tabs_count"].as_u64();
    let _ = client.chrome_reply(id, ok, &result, error, tabs_count);
}

/// Native Messaging host directories for Chromium-based browsers on this OS.
pub fn native_messaging_dirs(home: &Path) -> Vec<(&'static str, PathBuf)> {
    #[cfg(target_os = "macos")]
    {
        let base = home.join("Library/Application Support");
        vec![
            ("Google Chrome", base.join("Google/Chrome/NativeMessagingHosts")),
            ("Chromium", base.join("Chromium/NativeMessagingHosts")),
            ("Brave", base.join("BraveSoftware/Brave-Browser/NativeMessagingHosts")),
        ]
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let cfg = home.join(".config");
        vec![
            ("Google Chrome", cfg.join("google-chrome/NativeMessagingHosts")),
            ("Chromium", cfg.join("chromium/NativeMessagingHosts")),
            ("Brave", cfg.join("BraveSoftware/Brave-Browser/NativeMessagingHosts")),
        ]
    }
    #[cfg(windows)]
    {
        let _ = home;
        Vec::new()
    }
}

/// Unpacks the MV3 extension into `<data_dir>/chrome-extension/` and registers the Native
/// Messaging Host manifest for Chrome, Chromium, and Brave.
pub fn run_install(data_dir: &Path, extra_extension_ids: &[String]) -> Result<(), String> {
    let home = dirs::home_dir().ok_or("cannot locate home directory")?;
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let report = install_into(data_dir, &home, &exe, extra_extension_ids)?;
    println!("Multitool Chrome extension unpacked to:\n  {}", report.ext_dir.display());
    println!("Native Messaging Host wrapper:\n  {}\n", report.wrapper.display());
    println!("Native Messaging Host ({HOST_NAME}) registered:");
    for path in &report.manifests {
        println!("  {}", path.display());
    }
    println!(
        "\nNext step in Chrome / Chromium / Brave:\n  \
         1. Open chrome://extensions\n  \
         2. Enable Developer mode (top-right)\n  \
         3. Click 'Load unpacked' and select:\n     {}\n  \
         4. Verify connection with: multitool chrome status",
        report.ext_dir.display()
    );
    Ok(())
}

pub struct InstallReport {
    pub ext_dir: PathBuf,
    pub wrapper: PathBuf,
    pub manifests: Vec<PathBuf>,
}

pub fn install_into(data_dir: &Path, home: &Path, exe: &Path, extra_extension_ids: &[String]) -> Result<InstallReport, String> {
    let ext_dir = data_dir.join("chrome-extension");
    std::fs::create_dir_all(&ext_dir).map_err(|e| format!("create {}: {e}", ext_dir.display()))?;
    std::fs::write(ext_dir.join("manifest.json"), EXT_MANIFEST).map_err(|e| format!("write manifest.json: {e}"))?;
    std::fs::write(ext_dir.join("background.js"), EXT_BACKGROUND).map_err(|e| format!("write background.js: {e}"))?;
    std::fs::write(ext_dir.join("popup.html"), EXT_POPUP_HTML).map_err(|e| format!("write popup.html: {e}"))?;
    std::fs::write(ext_dir.join("popup.js"), EXT_POPUP_JS).map_err(|e| format!("write popup.js: {e}"))?;

    #[cfg(unix)]
    let wrapper = {
        use std::os::unix::fs::PermissionsExt;
        let p = ext_dir.join("native-host.sh");
        let escaped = exe.to_string_lossy().replace('\'', "'\\''");
        let script = format!("#!/bin/sh\nexec '{escaped}' chrome native-host \"$@\"\n");
        std::fs::write(&p, script).map_err(|e| format!("write {}: {e}", p.display()))?;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).map_err(|e| format!("chmod {}: {e}", p.display()))?;
        p
    };
    #[cfg(windows)]
    let wrapper = {
        let p = ext_dir.join("native-host.bat");
        let script = format!("@echo off\r\n\"{}\" chrome native-host %*\r\n", exe.display());
        std::fs::write(&p, script).map_err(|e| format!("write {}: {e}", p.display()))?;
        p
    };

    let mut origins = vec![format!("chrome-extension://{DEFAULT_EXTENSION_ID}/")];
    for id in extra_extension_ids {
        let trimmed = id.trim();
        if !trimmed.is_empty() {
            let origin = format!("chrome-extension://{trimmed}/");
            if !origins.contains(&origin) {
                origins.push(origin);
            }
        }
    }
    let manifest_json = serde_json::to_string_pretty(&json!({
        "name": HOST_NAME,
        "description": "Multitool Harness native Chrome bridge",
        "path": wrapper.to_string_lossy(),
        "type": "stdio",
        "allowed_origins": origins,
    }))
    .map_err(|e| format!("serialize manifest: {e}"))?;

    let mut manifests = Vec::new();
    for (_browser, dir) in native_messaging_dirs(home) {
        if std::fs::create_dir_all(&dir).is_ok() {
            let target = dir.join(format!("{HOST_NAME}.json"));
            if std::fs::write(&target, format!("{manifest_json}\n")).is_ok() {
                manifests.push(target);
            }
        }
    }
    #[cfg(windows)]
    {
        let target = ext_dir.join(format!("{HOST_NAME}.json"));
        std::fs::write(&target, format!("{manifest_json}\n")).map_err(|e| format!("write {}: {e}", target.display()))?;
        manifests.push(target.clone());
        let reg_key = format!("HKCU\\Software\\Google\\Chrome\\NativeMessagingHosts\\{HOST_NAME}");
        let mut reg_cmd = std::process::Command::new("reg");
        harness_platform_native::no_window(&mut reg_cmd);
        let _ = reg_cmd.args(["add", &reg_key, "/ve", "/t", "REG_SZ", "/d", &target.to_string_lossy(), "/f"]).output();
    }

    Ok(InstallReport { ext_dir, wrapper, manifests })
}

/// Snapshot of Chrome extension installation and live daemon bridge status for `Settings > Tools` (journal#2657).
#[derive(Debug, Clone, Default)]
pub struct ChromeBridgeStatus {
    pub installed: bool,
    pub connected: bool,
    pub extension_version: String,
    pub tabs_count: Option<u64>,
    pub ext_dir: String,
}

/// Reads local Chrome extension installation state and queries the local daemon for live bridge connectivity.
pub fn status_snapshot(data_dir: &Path) -> ChromeBridgeStatus {
    let ext_dir = data_dir.join("chrome-extension");
    let installed = ext_dir.join("manifest.json").is_file();
    let mut connected = false;
    let mut extension_version = String::new();
    let mut tabs_count = None;
    if let Some(client) = Client::find(data_dir)
        && let Ok(st) = client.chrome_status()
    {
        connected = st["connected"] == true;
        if let Some(v) = st["extension_version"].as_str() {
            extension_version = v.to_string();
        }
        tabs_count = st["tabs_count"].as_u64();
    }
    ChromeBridgeStatus {
        installed,
        connected,
        extension_version,
        tabs_count,
        ext_dir: ext_dir.to_string_lossy().into_owned(),
    }
}

/// Installs/reinstalls the unpacked Chrome extension and Native Messaging Host manifests (same as `multitool chrome install`).
pub fn install_default(data_dir: &Path) -> Result<InstallReport, String> {
    let home = dirs::home_dir().ok_or("cannot locate home directory")?;
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    install_into(data_dir, &home, &exe, &[])
}

/// Prints Chrome extension installation and live daemon bridge status.
pub fn run_status(data_dir: &Path) -> Result<(), String> {
    let ext_dir = data_dir.join("chrome-extension");
    let installed = ext_dir.join("manifest.json").is_file();
    println!("Extension folder: {} ({})", ext_dir.display(), if installed { "present" } else { "missing — run `multitool chrome install`" });
    println!("Extension ID:     {DEFAULT_EXTENSION_ID}");
    if let Some(home) = dirs::home_dir() {
        for (browser, dir) in native_messaging_dirs(&home) {
            let manifest = dir.join(format!("{HOST_NAME}.json"));
            println!("  {browser:14}: {}", if manifest.is_file() { "registered" } else { "not registered" });
        }
    }
    match Client::find(data_dir) {
        Some(client) => match client.chrome_status() {
            Ok(st) => {
                let connected = st["connected"] == true;
                println!("Daemon bridge:    {}", if connected { "connected" } else { "disconnected" });
                if connected {
                    if let Some(v) = st["extension_version"].as_str() {
                        println!("  version:        {v}");
                    }
                    if let Some(tabs) = st["tabs_count"].as_u64() {
                        println!("  open tabs:      {tabs}");
                    }
                }
            }
            Err(e) => println!("Daemon bridge:    error ({e})"),
        },
        None => println!("Daemon bridge:    multitool-daemon not running"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_message_framing_round_trip() {
        let mut buf = Vec::new();
        let msg = json!({"type": "cmd", "id": "ch-1", "op": "tabs", "params": {"action": "list"}});
        write_native_message(&mut buf, &msg).unwrap();
        let mut cursor = io::Cursor::new(buf);
        let decoded = read_native_message(&mut cursor).unwrap().unwrap();
        assert_eq!(decoded, msg);
        assert!(read_native_message(&mut cursor).unwrap().is_none(), "clean EOF");
    }

    #[test]
    fn chunk_assembler_reassembles_out_of_order_chunks() {
        let full = json!({"type": "reply", "id": "ch-9", "ok": true, "result": {"png_base64": "AAAA"}}).to_string();
        let mid = full.len() / 2;
        let mut asm = ChunkAssembler::default();
        assert!(asm.push(&json!({"type": "chunk", "id": "ch-9", "index": 1, "total": 2, "data": &full[mid..]})).is_none());
        let out = asm.push(&json!({"type": "chunk", "id": "ch-9", "index": 0, "total": 2, "data": &full[..mid]})).unwrap();
        assert_eq!(out["id"], "ch-9");
        assert_eq!(out["result"]["png_base64"], "AAAA");
    }

    #[test]
    fn install_writes_extension_wrapper_and_manifests() {
        let tmp = std::env::temp_dir().join(format!("mt-chrome-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let data = tmp.join("data");
        let home = tmp.join("home");
        let exe = PathBuf::from("/usr/local/bin/multitool");
        let rep = install_into(&data, &home, &exe, &["customid123".into()]).unwrap();
        assert!(rep.ext_dir.join("manifest.json").is_file());
        assert!(rep.ext_dir.join("background.js").is_file());
        assert!(rep.wrapper.is_file());
        assert!(!rep.manifests.is_empty());
        let m: Value = serde_json::from_str(&std::fs::read_to_string(&rep.manifests[0]).unwrap()).unwrap();
        assert_eq!(m["name"], HOST_NAME);
        assert_eq!(m["type"], "stdio");
        let origins = m["allowed_origins"].as_array().unwrap();
        assert!(origins.iter().any(|o| o.as_str() == Some("chrome-extension://pabakhomgkfabbgchmpkgjcheeaenjak/")));
        assert!(origins.iter().any(|o| o.as_str() == Some("chrome-extension://customid123/")));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn embedded_extension_declares_tab_groups_and_multitool_grouper() {
        let manifest: Value = serde_json::from_str(EXT_MANIFEST).expect("valid manifest.json");
        assert_eq!(manifest["version"].as_str(), Some("0.2.0"), "extension version must be 0.2.0");
        let perms = manifest["permissions"].as_array().expect("permissions array");
        assert!(perms.iter().any(|p| p.as_str() == Some("tabGroups")), "manifest must declare tabGroups permission");
        assert!(manifest["key"].as_str().is_some_and(|k| !k.is_empty()), "deterministic key must be preserved");
        assert!(EXT_BACKGROUND.contains("MULTITOOL_GROUP_TITLE = \"Multitool\""));
        assert!(EXT_BACKGROUND.contains("async function ensureMultitoolTabGroup("));
        assert!(EXT_BACKGROUND.contains("DOM.setFileInputFiles"));
        assert!(EXT_BACKGROUND.contains("Page.setInterceptFileChooserDialog"));
        assert!(EXT_BACKGROUND.contains("Page.fileChooserOpened"));
        assert!(EXT_BACKGROUND.contains("Input.insertText"));
        assert!(EXT_BACKGROUND.contains("Input.dispatchKeyEvent"));
        assert!(EXT_BACKGROUND.contains("Page.captureScreenshot"));
        assert!(EXT_BACKGROUND.contains("Runtime.evaluate"));
    }
}
