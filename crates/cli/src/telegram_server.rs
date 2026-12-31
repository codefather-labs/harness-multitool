//! `multitool telegram server build | setup | status` (CON-207, journal#1742, journal#1743):
//! Telegram's own Bot API server, built from its official source on this machine, so the daemon
//! can run it in local mode and a bot gets files past the cloud server's 20 MB.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Result, anyhow, bail};
use harness_daemon::bot_server;

use crate::config;

/// What the build needs, each with how a person finds it missing.
struct Need {
    what: &'static str,
    found: bool,
    /// The package that brings it, per package manager: apt, dnf, brew.
    packages: [&'static str; 3],
}

fn on_path(program: &str) -> bool {
    Command::new(program).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok()
}

fn header(paths: &[&str]) -> bool {
    paths.iter().any(|p| Path::new(p).exists())
}

/// Every build dependency of tdlib/telegram-bot-api's README: CMake, a C++17 compiler, gperf,
/// OpenSSL and zlib, as found on this machine.
fn needs(found: &dyn Fn(&str) -> bool, has_header: &dyn Fn(&[&str]) -> bool) -> Vec<Need> {
    vec![
        Need { what: "git", found: found("git"), packages: ["git", "git", "git"] },
        Need { what: "cmake", found: found("cmake"), packages: ["cmake", "cmake", "cmake"] },
        Need { what: "a C++17 compiler", found: found("c++") || found("g++") || found("clang++"), packages: ["g++", "gcc-c++", ""] },
        Need { what: "gperf", found: found("gperf"), packages: ["gperf", "gperf", "gperf"] },
        Need {
            what: "the OpenSSL headers",
            found: has_header(&["/usr/include/openssl/ssl.h", "/usr/local/include/openssl/ssl.h", "/opt/homebrew/include/openssl/ssl.h", "/opt/homebrew/opt/openssl/include/openssl/ssl.h"]),
            packages: ["libssl-dev", "openssl-devel", "openssl"],
        },
        Need { what: "the zlib headers", found: has_header(&["/usr/include/zlib.h", "/usr/local/include/zlib.h", "/opt/homebrew/include/zlib.h"]) || cfg!(target_os = "macos"), packages: ["zlib1g-dev", "zlib-devel", ""] },
    ]
}

/// The command that installs what is missing, for this system's package manager.
fn install_command(missing: &[&Need], found: &dyn Fn(&str) -> bool, macos: bool) -> String {
    let (index, prefix) = if macos {
        (2, "brew install")
    } else if found("apt-get") {
        (0, "sudo apt install")
    } else if found("dnf") {
        (1, "sudo dnf install")
    } else {
        (0, "install")
    };
    let packages: Vec<&str> = missing.iter().map(|n| n.packages[index]).filter(|p| !p.is_empty()).collect();
    format!("{prefix} {}", packages.join(" "))
}

/// Parallel jobs: one per CPU, but no more than memory holds at about 3 GB a job.
fn jobs() -> usize {
    let cpus = std::thread::available_parallelism().map_or(2, |n| n.get());
    let memory_gb = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|t| t.lines().find(|l| l.starts_with("MemAvailable:")).and_then(|l| l.split_whitespace().nth(1)).and_then(|kb| kb.parse::<u64>().ok()))
        .map_or(8, |kb| kb / (1024 * 1024));
    cpus.min((memory_gb / 3).max(1) as usize)
}

fn run(command: &mut Command, what: &str) -> Result<()> {
    let status = command.status().map_err(|e| anyhow!("{what}: {e}"))?;
    if !status.success() {
        bail!("{what} failed ({status})");
    }
    Ok(())
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const DOCKER_IMAGE: &str = "aiogram/telegram-bot-api:latest";

#[cfg(target_os = "linux")]
fn docker_available() -> bool {
    Command::new("docker").arg("info").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn sh_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn docker_wrapper_script(home: &Path) -> String {
    let mount = sh_single_quote(&format!("{0}:{0}", home.display()));
    format!(
        "#!/bin/sh\nset -eu\nexec docker run --rm --init --network=host \\\n  -u \"$(id -u):$(id -g)\" \\\n  -v {mount} \\\n  -e TELEGRAM_API_ID \\\n  -e TELEGRAM_API_HASH \\\n  --entrypoint telegram-bot-api \\\n  {DOCKER_IMAGE} \"$@\"\n"
    )
}

#[cfg(target_os = "linux")]
fn build_via_docker(home: &Path, binary: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(binary.parent().unwrap_or(home))?;
    run(Command::new("docker").args(["pull", DOCKER_IMAGE]), "docker pull")?;
    std::fs::write(binary, docker_wrapper_script(home))?;
    std::fs::set_permissions(binary, std::fs::Permissions::from_mode(0o755))?;
    let out = Command::new(binary).arg("--help").output().map_err(|e| anyhow!("verifying {}: {e}", binary.display()))?;
    let help = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if !out.status.success() || !help.contains("--local") || !help.contains("--http-ip-address") {
        let _ = std::fs::remove_file(binary);
        bail!("Docker telegram-bot-api verification failed (--help did not list --local/--http-ip-address)");
    }
    Ok(())
}

pub fn build() -> Result<()> {
    let found = |p: &str| on_path(p);
    let all = needs(&found, &header);
    let missing: Vec<&Need> = all.iter().filter(|n| !n.found).collect();
    if !missing.is_empty() {
        let names: Vec<&str> = missing.iter().map(|n| n.what).collect();
        #[cfg(target_os = "linux")]
        if docker_available() {
            let data = config::data_dir()?;
            let home = bot_server::home(&data);
            let binary = bot_server::binary(&data);
            println!("Native build deps missing ({}); installing Docker-backed server ({DOCKER_IMAGE}) …", names.join(", "));
            build_via_docker(&home, &binary)?;
            println!("Built (Docker): {}", binary.display());
            println!("Next: `multitool telegram server setup` with your api_id and api_hash from https://my.telegram.org.");
            return Ok(());
        }
        bail!("the build needs {}. Install {} with:\n  {}\nthen run `multitool telegram server build` again.", names.join(", "), if names.len() == 1 { "it" } else { "them" }, install_command(&missing, &found, cfg!(target_os = "macos")));
    }
    let data = config::data_dir()?;
    let home = bot_server::home(&data);
    let src = home.join("src");
    std::fs::create_dir_all(&home)?;
    if !src.join(".git").is_dir() {
        println!("Fetching {} …", bot_server::REPOSITORY);
        run(Command::new("git").args(["clone", "--recursive", bot_server::REPOSITORY]).arg(&src), "git clone")?;
    } else {
        run(Command::new("git").arg("-C").arg(&src).args(["fetch", "origin"]), "git fetch")?;
    }
    run(Command::new("git").arg("-C").arg(&src).args(["checkout", "--quiet", bot_server::PINNED_COMMIT]), "git checkout of the pinned commit")?;
    run(Command::new("git").arg("-C").arg(&src).args(["submodule", "update", "--init", "--recursive"]), "git submodule update")?;
    let build = src.join("build");
    std::fs::create_dir_all(&build)?;
    run(Command::new("cmake").arg("-S").arg(&src).arg("-B").arg(&build).arg("-DCMAKE_BUILD_TYPE=Release").arg(format!("-DCMAKE_INSTALL_PREFIX={}", home.display())), "cmake configure")?;
    let jobs = jobs();
    println!("Building with {jobs} jobs: this takes a while and a few GB of memory …");
    run(Command::new("cmake").arg("--build").arg(&build).args(["--target", "install", "--parallel", &jobs.to_string()]), "cmake build")?;
    let binary = bot_server::binary(&data);
    if !binary.is_file() {
        bail!("the build ended without {}", binary.display());
    }
    println!("Built: {}", binary.display());
    println!("Next: `multitool telegram server setup` with your api_id and api_hash from https://my.telegram.org.");
    Ok(())
}

/// An api_id is a number; an api_hash is 32 hex digits.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 12 && id.chars().all(|c| c.is_ascii_digit())
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 32 && hash.chars().all(|c| c.is_ascii_hexdigit())
}

fn ask(prompt: &str, hidden: bool) -> Result<String> {
    print!("{prompt}");
    std::io::stdout().flush()?;
    let echo_off = hidden && cfg!(unix) && Command::new("stty").arg("-echo").stdin(Stdio::inherit()).status().is_ok_and(|s| s.success());
    let mut line = String::new();
    let read = std::io::stdin().read_line(&mut line);
    if echo_off {
        let _ = Command::new("stty").arg("echo").stdin(Stdio::inherit()).status();
        println!();
    }
    read?;
    Ok(line.trim().to_string())
}

pub fn setup() -> Result<()> {
    println!("Your api_id and api_hash come from https://my.telegram.org, 'API development tools'.");
    println!("They stay in multitool's config file, readable only by you, and are given to the server in its environment.");
    let id = ask("api_id: ", false)?;
    if !valid_id(&id) {
        bail!("an api_id is a number");
    }
    let hash = ask("api_hash (not shown): ", true)?;
    if !valid_hash(&hash) {
        bail!("an api_hash is 32 hexadecimal digits");
    }
    let mut c = config::load()?;
    c.telegram.api_id = Some(id);
    c.telegram.api_hash = Some(hash);
    let path = config::save(&c)?;
    println!("Saved to the config ({}).", path.parent().map_or(String::new(), |p| p.display().to_string()));
    let data = config::data_dir()?;
    if bot_server::binary(&data).is_file() {
        println!("At the next daemon start (`multitool daemon restart`) the bot moves to the local server.");
        println!("It is logged out of Telegram's cloud server once; going back to the cloud is possible only 10 minutes after.");
    } else {
        println!("The server is not built yet: `multitool telegram server build`.");
    }
    Ok(())
}

pub fn status() -> Result<()> {
    let data = config::data_dir()?;
    let binary = bot_server::binary(&data);
    println!("server:      {}", if binary.is_file() { format!("built, {}", binary.display()) } else { "not built (`multitool telegram server build`)".to_string() });
    let file = config::load().map(|c| c.telegram).unwrap_or_default();
    let set = (file.api_id.is_some() || std::env::var("MULTITOOL_TELEGRAM_API_ID").is_ok()) && (file.api_hash.is_some() || std::env::var("MULTITOOL_TELEGRAM_API_HASH").is_ok());
    println!("credentials: {}", if set { "set" } else { "not set (`multitool telegram server setup`)" });
    let pid = std::fs::read_to_string(bot_server::home(&data).join("server.pid")).ok().map(|p| p.trim().to_string());
    let running = pid.as_deref().filter(|p| Path::new(&format!("/proc/{p}")).exists());
    println!("running:     {}", running.map_or("no".to_string(), |p| format!("yes, pid {p}")));
    let kept = std::fs::read_to_string(data.join("daemon").join("telegram.json")).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    let on = kept.as_ref().and_then(|k| k["server"].as_str()).unwrap_or("cloud");
    println!("bot on:      {} server", if on == "local" { "the local" } else { "Telegram's cloud" });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_dependency_is_named_with_its_command() {
        let found = |p: &str| p != "gperf";
        let has = |_: &[&str]| true;
        let all = needs(&found, &has);
        let missing: Vec<&Need> = all.iter().filter(|n| !n.found).collect();
        assert_eq!(missing.iter().map(|n| n.what).collect::<Vec<_>>(), ["gperf"]);
        // Each system's own command, on any system the test runs on (journal#1782).
        let apt = |p: &str| p == "apt-get";
        assert_eq!(install_command(&missing, &apt, false), "sudo apt install gperf");
        let dnf = |p: &str| p == "dnf";
        assert_eq!(install_command(&missing, &dnf, false), "sudo dnf install gperf");
        assert_eq!(install_command(&missing, &apt, true), "brew install gperf");
    }

    #[test]
    fn credentials_are_checked_before_they_are_kept() {
        assert!(valid_id("123456"));
        assert!(!valid_id("12a") && !valid_id(""));
        assert!(valid_hash("0123456789abcdef0123456789ABCDEF"));
        assert!(!valid_hash("0123") && !valid_hash("g123456789abcdef0123456789abcdef"));
    }

    #[test]
    fn docker_wrapper_preserves_env_only_credentials_and_host_paths() {
        let script = docker_wrapper_script(Path::new("/home/u/.local/share/harness-multitool/telegram-bot-api"));
        assert!(script.contains("--network=host"));
        assert!(script.contains("-e TELEGRAM_API_ID"));
        assert!(script.contains("-e TELEGRAM_API_HASH"));
        assert!(!script.contains("TELEGRAM_API_HASH="));
        assert!(script.contains("/home/u/.local/share/harness-multitool/telegram-bot-api:/home/u/.local/share/harness-multitool/telegram-bot-api"));
        assert!(script.contains("--entrypoint telegram-bot-api"));
    }
}
