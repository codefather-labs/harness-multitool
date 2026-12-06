//! journal#2279 p.2, decision journal#2290: in a project bound to a shared daemon (CON-225 as
//! amended, journal#2254), whose journal is not on this machine, `multitool graph export` and
//! `multitool dashboard snapshot` refuse, naming the shared daemon, and make nothing.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::json;

const REMOTE: &str = "git@example.com:team/app.git";

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap().status.success();
    assert!(ok, "git {args:?}");
}

// The CLI is pointed at this test's data dir through XDG_DATA_HOME (Linux) or HOME (macOS). Windows'
// data dir is the Roaming AppData known folder, which no environment variable moves (journal#2316).
#[cfg(unix)]
#[test]
fn a_bound_projects_export_names_the_shared_daemon() {
    // In /tmp: under macOS's long TMPDIR the daemon's socket path in Application Support passes
    // sun_path's 104 bytes.
    let tmp = tempfile::tempdir_in("/tmp").unwrap();
    // The shared daemon: a member, the project served by its remote.
    let shared = tmp.path().join("shared");
    let mut members = harness_daemon::members::Members::load(&shared);
    let token = members.add("alice", false, 1).unwrap();
    members.save(&shared).unwrap();
    harness_daemon::team::add_project(&shared, REMOTE).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    // SAFETY: before any daemon starts; this test binary has this one test.
    unsafe { std::env::set_var("MULTITOOL_REMOTE_PORT", port.to_string()) };
    let _server = harness_daemon::Daemon::start(&shared, 0).unwrap();
    let url = format!("http://127.0.0.1:{port}");

    // alice's machine: her own local daemon in the data dir the CLI will use, her clone bound.
    // Where the CLI's dirs::data_dir() is: XDG_DATA_HOME on Linux, HOME's Application Support on macOS.
    let data_home = if cfg!(target_os = "macos") { tmp.path().join("alice").join("Library").join("Application Support") } else { tmp.path().join("data") };
    let data = data_home.join("harness-multitool");
    let _local = harness_daemon::Daemon::start(&data, 0).unwrap();
    let client = harness_daemon::client::Client::find(&data).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while !client.current() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    let project = tmp.path().join("alice").join("app");
    std::fs::create_dir_all(&project).unwrap();
    git(&project, &["init", "-q"]);
    git(&project, &["remote", "add", "origin", REMOTE]);
    let (status, reg) = client.request("POST", "/register", "", &json!({"root": project.to_string_lossy(), "shared": {"url": url, "token": token}}).to_string()).unwrap();
    assert_eq!((status, reg["shared"]["remote"].as_str()), (200, Some("example.com/team/app")), "{reg}");

    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_multitool"))
            .args(args)
            .current_dir(&project)
            .env("XDG_DATA_HOME", &data_home)
            .env("MULTITOOL_HOME", tmp.path().join("harness"))
            .env("HOME", tmp.path().join("alice"))
            .env_remove("MULTITOOL_DAEMON_URL")
            .env_remove("MULTITOOL_TELEGRAM_TOKEN")
            .output()
            .unwrap()
    };
    for args in [&["graph", "export", "--enable"][..], &["dashboard", "snapshot"][..]] {
        let out = run(args);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{args:?} refused: {out:?}");
        assert!(said.contains(&format!("the shared daemon at {url}")) && !said.contains("no journal yet"), "{args:?}: {said}");
    }
    assert!(!project.join(".harness/graph").exists(), "nothing made");
}
