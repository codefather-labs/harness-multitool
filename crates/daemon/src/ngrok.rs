//! Built-in `ngrok` v3 installer & managed public HTTPS tunnel for `multitool-daemon` (CON-254).
//!
//! Lets Desktop Ultimatool and Multitool TUI install `ngrok` into `<data_dir>/bin` (zero sudo)
//! and expose `127.0.0.1:<daemon_port>` on a public `https://<domain>.ngrok-free.app` URL so
//! Android Ultimatool can pair via QR code and connect from anywhere in the world.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

#[derive(Default)]
struct NgrokState {
    child: Option<Child>,
    public_url: Option<String>,
    last_error: Option<String>,
}

#[derive(Default)]
pub struct NgrokManager {
    state: Mutex<NgrokState>,
}

impl NgrokManager {
    pub fn binary_path(data_dir: &Path) -> Option<PathBuf> {
        let local = local_bin_path(data_dir);
        if local.is_file() {
            return Some(local);
        }
        find_on_path(if cfg!(windows) { "ngrok.exe" } else { "ngrok" })
    }

    pub fn public_url(&self) -> Option<String> {
        let mut st = self.state.lock().expect("ngrok");
        refresh_child_alive(&mut st);
        st.public_url.clone()
    }

    pub fn status(&self, data_dir: &Path) -> Value {
        let mut st = self.state.lock().expect("ngrok");
        refresh_child_alive(&mut st);
        if st.child.is_some()
            && st.public_url.is_none()
            && let Some(url) = query_ngrok_api_url()
        {
            st.public_url = Some(url);
        }
        let bin = Self::binary_path(data_dir);
        json!({
            "installed": bin.is_some(),
            "binary": bin.map(|p| p.display().to_string()),
            "running": st.child.is_some(),
            "public_url": st.public_url,
            "last_error": st.last_error,
        })
    }

    /// Downloads official `ngrok` v3 into `<data_dir>/bin/ngrok(.exe)` with zero sudo required.
    pub fn install(&self, data_dir: &Path) -> Result<PathBuf, String> {
        let target = local_bin_path(data_dir);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("creating bin dir: {e}"))?;
        }
        let url = download_url_for_host()?;
        let bin_dir = target.parent().ok_or("missing bin dir")?;

        #[cfg(windows)]
        {
            let zip_path = bin_dir.join("ngrok.zip");
            let mut dl = Command::new("curl.exe");
            harness_platform_native::no_window(&mut dl);
            let status = dl
                .args(["-fsSL", url, "-o", &zip_path.to_string_lossy()])
                .status()
                .map_err(|e| format!("running curl.exe: {e}"))?;
            if !status.success() {
                return Err(format!("downloading ngrok failed (exit {status})"));
            }
            let mut unzip = Command::new("powershell");
            harness_platform_native::no_window(&mut unzip);
            let u = unzip
                .args([
                    "-NoProfile",
                    "-Command",
                    &format!(
                        "Expand-Archive -Force -Path '{}' -DestinationPath '{}'",
                        zip_path.display(),
                        bin_dir.display()
                    ),
                ])
                .status()
                .map_err(|e| format!("extracting ngrok.zip: {e}"))?;
            let _ = std::fs::remove_file(&zip_path);
            if !u.success() || !target.is_file() {
                return Err("extracting ngrok.exe failed".to_string());
            }
        }

        #[cfg(not(windows))]
        {
            let tgz = bin_dir.join("ngrok.tgz");
            let mut dl = Command::new("curl");
            harness_platform_native::no_window(&mut dl);
            let status = dl
                .args(["-fsSL", url, "-o", &tgz.to_string_lossy()])
                .status()
                .map_err(|e| format!("running curl: {e}"))?;
            if !status.success() {
                return Err(format!("downloading ngrok failed (exit {status})"));
            }
            let mut untar = Command::new("tar");
            harness_platform_native::no_window(&mut untar);
            let u = untar
                .args(["-xzf", &tgz.to_string_lossy(), "-C", &bin_dir.to_string_lossy()])
                .status()
                .map_err(|e| format!("extracting ngrok.tgz: {e}"))?;
            let _ = std::fs::remove_file(&tgz);
            if !u.success() || !target.is_file() {
                return Err("extracting ngrok binary failed".to_string());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755));
            }
        }

        Ok(target)
    }

    pub fn start(&self, data_dir: &Path, port: u16, authtoken: Option<&str>) -> Result<Value, String> {
        let bin = Self::binary_path(data_dir)
            .ok_or_else(|| "ngrok is not installed yet — click Install ngrok first".to_string())?;

        if let Some(tok) = authtoken.map(str::trim).filter(|s| !s.is_empty()) {
            let mut cfg = Command::new(&bin);
            harness_platform_native::no_window(&mut cfg);
            let out = cfg
                .args(["config", "add-authtoken", tok])
                .output()
                .map_err(|e| format!("configuring ngrok authtoken: {e}"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(format!("ngrok authtoken failed: {err}"));
            }
        }

        self.stop();

        let mut cmd = Command::new(&bin);
        harness_platform_native::no_window(&mut cmd);
        let child = cmd
            .args(["http", &format!("127.0.0.1:{port}"), "--log=stdout"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("spawning ngrok: {e}"))?;

        {
            let mut st = self.state.lock().expect("ngrok");
            st.child = Some(child);
            st.public_url = None;
            st.last_error = None;
        }

        // Wait up to 8s for ngrok's local inspect API (127.0.0.1:4040/api/tunnels) to report the HTTPS URL.
        let deadline = Instant::now() + Duration::from_secs(8);
        let mut found_url = None;
        while Instant::now() < deadline {
            if let Some(url) = query_ngrok_api_url() {
                found_url = Some(url);
                break;
            }
            {
                let mut st = self.state.lock().expect("ngrok");
                refresh_child_alive(&mut st);
                if st.child.is_none() {
                    let msg = "ngrok exited early (check your authtoken at dashboard.ngrok.com)".to_string();
                    st.last_error = Some(msg.clone());
                    return Err(msg);
                }
            }
            std::thread::sleep(Duration::from_millis(250));
        }

        let mut st = self.state.lock().expect("ngrok");
        st.public_url = found_url.clone();
        if found_url.is_none() {
            st.last_error = Some("ngrok started, waiting for public URL on 127.0.0.1:4040".to_string());
        }
        Ok(json!({
            "ok": true,
            "running": st.child.is_some(),
            "public_url": st.public_url,
            "last_error": st.last_error,
        }))
    }

    pub fn stop(&self) {
        let mut st = self.state.lock().expect("ngrok");
        if let Some(mut c) = st.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        st.public_url = None;
    }
}

impl Drop for NgrokManager {
    fn drop(&mut self) {
        self.stop();
    }
}

fn refresh_child_alive(st: &mut NgrokState) {
    if let Some(child) = st.child.as_mut()
        && let Ok(Some(_)) = child.try_wait()
    {
        st.child = None;
        st.public_url = None;
    }
}

fn local_bin_path(data_dir: &Path) -> PathBuf {
    data_dir
        .join("bin")
        .join(if cfg!(windows) { "ngrok.exe" } else { "ngrok" })
}

fn find_on_path(bin: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(bin);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn download_url_for_host() -> Result<&'static str, String> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Ok("https://bin.equinox.io/c/bNyj1mQVY4c/ngrok-v3-stable-linux-amd64.tgz"),
        ("linux", "aarch64") => Ok("https://bin.equinox.io/c/bNyj1mQVY4c/ngrok-v3-stable-linux-arm64.tgz"),
        ("macos", "aarch64") => Ok("https://bin.equinox.io/c/bNyj1mQVY4c/ngrok-v3-stable-darwin-arm64.tgz"),
        ("macos", "x86_64") => Ok("https://bin.equinox.io/c/bNyj1mQVY4c/ngrok-v3-stable-darwin-amd64.tgz"),
        ("windows", "x86_64") => Ok("https://bin.equinox.io/c/bNyj1mQVY4c/ngrok-v3-stable-windows-amd64.zip"),
        ("windows", "aarch64") => Ok("https://bin.equinox.io/c/bNyj1mQVY4c/ngrok-v3-stable-windows-arm64.zip"),
        (os, arch) => Err(format!("unsupported platform for ngrok auto-install: {os}/{arch}")),
    }
}

fn query_ngrok_api_url() -> Option<String> {
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_millis(800)))
            .build(),
    );
    let mut resp = agent.get("http://127.0.0.1:4040/api/tunnels").call().ok()?;
    let body: Value = resp.body_mut().read_json().ok()?;
    parse_ngrok_tunnels_url(&body)
}

pub fn parse_ngrok_tunnels_url(body: &Value) -> Option<String> {
    let tunnels = body.get("tunnels")?.as_array()?;
    tunnels
        .iter()
        .filter_map(|t| t.get("public_url")?.as_str())
        .find(|u| u.starts_with("https://"))
        .or_else(|| tunnels.iter().filter_map(|t| t.get("public_url")?.as_str()).next())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_https_tunnel_from_ngrok_api_json() {
        let body = json!({
            "tunnels": [
                {"public_url": "http://abc.ngrok-free.app"},
                {"public_url": "https://abc.ngrok-free.app"}
            ]
        });
        assert_eq!(parse_ngrok_tunnels_url(&body).as_deref(), Some("https://abc.ngrok-free.app"));
    }

    #[test]
    fn download_url_resolves_for_current_host() {
        let url = download_url_for_host().unwrap();
        assert!(url.starts_with("https://bin.equinox.io/"));
    }
}
