//! `multitool graph export` (CON-217, journal#1957): the project's public graph in its repository.

use std::path::Path;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap().status.success();
    assert!(ok, "git {args:?}");
}

// The CLI is pointed at this test's data dir through XDG_DATA_HOME (Linux) or HOME (macOS). Windows'
// data dir is the Roaming AppData known folder, which no environment variable moves (journal#2316).
#[cfg(unix)]
#[test]
fn the_graph_is_exported_only_when_on_one_item_a_line_and_with_nothing_private() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("alice");
    let projects = home.join("projects");
    let project = projects.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(projects.join("secretapp")).unwrap();
    git(&project, &["init", "-q"]);
    git(&project, &["remote", "add", "origin", "git@github.com:owner/proj.git"]);
    // Where the CLI's dirs::data_dir() is: XDG_DATA_HOME on Linux, HOME's Application Support on macOS.
    let data_home = if cfg!(target_os = "macos") { home.join("Library").join("Application Support") } else { tmp.path().join("data") };
    let data = data_home.join("harness-multitool");
    let root = project.to_string_lossy().into_owned();
    let place = harness_memory_journal::project::place(&data, &project, Some("git@github.com:owner/proj.git"));
    let mut conn = harness_memory_journal::journal::open_at(&place.file, &place.key, true).unwrap().unwrap();
    for (n, body) in ["Moved the parser from secretapp, run in /home/alice/projects/proj by alice.", "A second entry."].iter().enumerate() {
        let entry = harness_memory_journal::journal::NewEntry { body: (*body).into(), category: "update".into(), tags: vec!["t".into()], salience: "medium".into(), ..Default::default() };
        harness_memory_journal::journal::add(&mut conn, &entry, 1 + n as i64).unwrap();
    }
    drop(conn);
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_multitool"))
            .args(args)
            .current_dir(&project)
            .env("XDG_DATA_HOME", &data_home)
            .env("MULTITOOL_HOME", tmp.path().join("harness"))
            .env("HOME", &home)
            .env("USER", "alice")
            .env_remove("MULTITOOL_TELEGRAM_TOKEN")
            .output()
            .unwrap()
    };
    // Off: refused, nothing made.
    let off = run(&["graph", "export"]);
    assert!(!off.status.success() && String::from_utf8_lossy(&off.stderr).contains("--enable"), "{off:?}");
    assert!(!project.join(".harness/graph").exists());
    // On: written, valid JSON, one item a line, nothing private.
    let on = run(&["graph", "export", "--enable"]);
    assert!(on.status.success(), "{on:?} {}", String::from_utf8_lossy(&on.stderr));
    let file = project.join(".harness/graph/graph.json");
    let text = std::fs::read_to_string(&file).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    let items = json["items"].as_array().unwrap();
    assert_eq!(items.iter().filter(|i| i["t"] == "entry").count(), 2);
    assert_eq!(text.lines().count(), items.len() + 2, "a head line, an item a line, and the end");
    for private in ["secretapp", "/home/alice", "alice"] {
        assert!(!text.contains(private), "{private} left in: {text}");
    }
    assert!(text.contains("‹project›") && text.contains("~/projects/proj"), "{text}");
    assert!(project.join(".harness/graph/README.md").exists());
    // Again with no change: the file is left as it is.
    let before = std::fs::metadata(&file).unwrap().modified().unwrap();
    let again = run(&["graph", "export"]);
    assert!(again.status.success() && String::from_utf8_lossy(&again.stdout).contains("up to date"), "{again:?}");
    assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), before);
    let _ = root;
}
