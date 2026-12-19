use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

const REPO: &str = "codefather-labs/harness-multitool";
const CACHE_TTL: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DownloadAsset {
    pub name: String,
    pub url: String,
    pub size_mb: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LatestRelease {
    pub version: String,
    pub tag: String,
    pub release_url: String,
    pub macos_dmg: Option<DownloadAsset>,
    pub windows_msi: Option<DownloadAsset>,
    pub windows_exe: Option<DownloadAsset>,
    pub linux_appimage: Option<DownloadAsset>,
    pub linux_deb: Option<DownloadAsset>,
}

impl LatestRelease {
    /// Deterministic fallback pointing to the latest published desktop release so the site always
    /// renders valid download links even offline or under GitHub API rate limits.
    pub fn fallback() -> Self {
        let tag = "ultimatool-v0.1.2".to_string();
        let base = format!("https://github.com/{REPO}/releases/download/{tag}");
        Self {
            version: "0.1.2".into(),
            tag: tag.clone(),
            release_url: format!("https://github.com/{REPO}/releases/tag/{tag}"),
            macos_dmg: Some(DownloadAsset {
                name: "Harness.Ultimatool_0.1.2_aarch64.dmg".into(),
                url: format!("{base}/Harness.Ultimatool_0.1.2_aarch64.dmg"),
                size_mb: "Apple Silicon".into(),
                label: "macOS (Apple Silicon .dmg)".into(),
            }),
            windows_msi: Some(DownloadAsset {
                name: "Harness.Ultimatool_0.1.2_x64_en-US.msi".into(),
                url: format!("{base}/Harness.Ultimatool_0.1.2_x64_en-US.msi"),
                size_mb: "Windows x64".into(),
                label: "Windows Installer (.msi)".into(),
            }),
            windows_exe: Some(DownloadAsset {
                name: "Harness.Ultimatool_0.1.2_x64-setup.exe".into(),
                url: format!("{base}/Harness.Ultimatool_0.1.2_x64-setup.exe"),
                size_mb: "Windows x64".into(),
                label: "Windows Setup (.exe)".into(),
            }),
            linux_appimage: Some(DownloadAsset {
                name: "Harness.Ultimatool_0.1.2_amd64.AppImage".into(),
                url: format!("{base}/Harness.Ultimatool_0.1.2_amd64.AppImage"),
                size_mb: "Linux x86_64".into(),
                label: "Linux AppImage (.AppImage)".into(),
            }),
            linux_deb: Some(DownloadAsset {
                name: "Harness.Ultimatool_0.1.2_amd64.deb".into(),
                url: format!("{base}/Harness.Ultimatool_0.1.2_amd64.deb"),
                size_mb: "Debian / Ubuntu".into(),
                label: "Linux Debian Package (.deb)".into(),
            }),
        }
    }
}

/// Parses a GitHub Releases API array (`GET /repos/<owner>/<repo>/releases`) and selects the newest
/// release containing Harness Ultimatool desktop installers (unified `v*` tag preferred, or
/// `ultimatool-v*` fallback).
pub fn parse_latest_desktop_release(releases: &[Value]) -> Option<LatestRelease> {
    for rel in releases {
        if rel["draft"] == true {
            continue;
        }
        let assets = rel["assets"].as_array()?;
        let mut macos_dmg = None;
        let mut windows_msi = None;
        let mut windows_exe = None;
        let mut linux_appimage = None;
        let mut linux_deb = None;

        for a in assets {
            let Some(name) = a["name"].as_str() else { continue };
            let Some(url) = a["browser_download_url"].as_str() else { continue };
            if name.ends_with(".sha256") {
                continue;
            }
            let size_bytes = a["size"].as_u64().unwrap_or(0);
            let size_mb = if size_bytes > 0 {
                format!("{:.1} MB", (size_bytes as f64) / (1024.0 * 1024.0))
            } else {
                "Installer".to_string()
            };
            let make = |label: &str| DownloadAsset {
                name: name.to_string(),
                url: url.to_string(),
                size_mb: size_mb.clone(),
                label: label.to_string(),
            };
            if name.ends_with(".dmg") {
                macos_dmg = Some(make("macOS (Apple Silicon .dmg)"));
            } else if name.ends_with(".msi") {
                windows_msi = Some(make("Windows Installer (.msi)"));
            } else if name.ends_with("-setup.exe") || name.ends_with(".exe") {
                windows_exe = Some(make("Windows Setup (.exe)"));
            } else if name.ends_with(".AppImage") {
                linux_appimage = Some(make("Linux AppImage (.AppImage)"));
            } else if name.ends_with(".deb") {
                linux_deb = Some(make("Linux Debian Package (.deb)"));
            }
        }

        if macos_dmg.is_some() || windows_msi.is_some() || linux_appimage.is_some() || linux_deb.is_some() {
            let tag = rel["tag_name"].as_str().unwrap_or("v0.1.3").to_string();
            let version = tag
                .trim_start_matches("ultimatool-v")
                .trim_start_matches('v')
                .to_string();
            let release_url = rel["html_url"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| format!("https://github.com/{REPO}/releases/tag/{tag}"));
            return Some(LatestRelease {
                version,
                tag,
                release_url,
                macos_dmg,
                windows_msi,
                windows_exe,
                linux_appimage,
                linux_deb,
            });
        }
    }
    None
}

#[derive(Clone)]
pub struct ReleaseCache {
    inner: Arc<Mutex<(Instant, LatestRelease)>>,
    offline_only: bool,
}

impl ReleaseCache {
    pub fn new(offline_only: bool) -> Self {
        let stale = Instant::now().checked_sub(CACHE_TTL + Duration::from_secs(1)).unwrap_or_else(Instant::now);
        Self {
            inner: Arc::new(Mutex::new((stale, LatestRelease::fallback()))),
            offline_only,
        }
    }

    pub fn get(&self) -> LatestRelease {
        {
            let guard = self.inner.lock().expect("release cache");
            if self.offline_only || guard.0.elapsed() < CACHE_TTL {
                return guard.1.clone();
            }
        }
        let fetched = fetch_from_github().unwrap_or_else(LatestRelease::fallback);
        let mut guard = self.inner.lock().expect("release cache");
        *guard = (Instant::now(), fetched.clone());
        fetched
    }
}

fn fetch_from_github() -> Option<LatestRelease> {
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=10");
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(4)))
        .build();
    let agent: ureq::Agent = config.into();
    let mut resp = agent
        .get(&url)
        .header("User-Agent", "ultimatool-site/0.1")
        .header("Accept", "application/vnd.github+json")
        .call()
        .ok()?;
    let body = resp.body_mut().read_to_string().ok()?;
    let parsed: Vec<Value> = serde_json::from_str(&body).ok()?;
    parse_latest_desktop_release(&parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_unified_release_with_desktop_installers_and_skips_sha256() {
        let api = vec![
            json!({
                "tag_name": "v0.1.4",
                "html_url": "https://github.com/codefather-labs/harness-multitool/releases/tag/v0.1.4",
                "draft": false,
                "assets": [
                    {"name": "multitool-0.1.4-x86_64-unknown-linux-gnu.tar.gz", "browser_download_url": "https://example/cli.tar.gz", "size": 5242880},
                    {"name": "Harness.Ultimatool_0.1.4_aarch64.dmg", "browser_download_url": "https://example/u.dmg", "size": 10485760},
                    {"name": "Harness.Ultimatool_0.1.4_aarch64.dmg.sha256", "browser_download_url": "https://example/u.dmg.sha256", "size": 96},
                    {"name": "Harness.Ultimatool_0.1.4_x64_en-US.msi", "browser_download_url": "https://example/u.msi", "size": 8388608},
                    {"name": "Harness.Ultimatool_0.1.4_amd64.AppImage", "browser_download_url": "https://example/u.AppImage", "size": 12582912},
                    {"name": "Harness.Ultimatool_0.1.4_amd64.deb", "browser_download_url": "https://example/u.deb", "size": 7340032}
                ]
            }),
        ];
        let parsed = parse_latest_desktop_release(&api).expect("should parse unified release");
        assert_eq!(parsed.tag, "v0.1.4");
        assert_eq!(parsed.version, "0.1.4");
        assert_eq!(parsed.macos_dmg.unwrap().size_mb, "10.0 MB");
        assert_eq!(parsed.windows_msi.unwrap().name, "Harness.Ultimatool_0.1.4_x64_en-US.msi");
        assert_eq!(parsed.linux_appimage.unwrap().name, "Harness.Ultimatool_0.1.4_amd64.AppImage");
        assert_eq!(parsed.linux_deb.unwrap().name, "Harness.Ultimatool_0.1.4_amd64.deb");
    }
}
