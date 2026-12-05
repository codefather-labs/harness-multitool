//! CON-225 as amended (journal#2254 p.2-3, todo journal#2256): each developer's own local daemon
//! binds the project to the shared daemon, and the project's journal and maps live there: what
//! alice's local daemon writes, bob's reads, signed alice; nothing is written to either local
//! journal; an unbound project keeps its own; a refused token is told as such; with the shared daemon away a write fails, saying so,
//! and nothing is written locally.

use std::time::{Duration, Instant};

use harness_daemon::client::Client;
use harness_daemon::members::Members;
use harness_daemon::Daemon;
use serde_json::{Value, json};

const REMOTE: &str = "git@example.com:team/app.git";

fn clone_of(dir: &std::path::Path, remote: Option<&str>) -> String {
    let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(dir).args(args).status().unwrap().success(), "{args:?}");
    std::fs::create_dir_all(dir).unwrap();
    git(&["init", "-q", "-b", "main"]);
    if let Some(r) = remote {
        git(&["remote", "add", "origin", r]);
    }
    dir.to_string_lossy().into_owned()
}

fn local(data: &std::path::Path) -> (std::sync::Arc<Daemon>, Client) {
    let daemon = Daemon::start(data, 0).unwrap();
    let client = Client::find(data).expect("the local daemon");
    let end = Instant::now() + Duration::from_secs(5);
    while !client.current() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    (daemon, client)
}

fn memory(client: &Client, root: &str, call: Value) -> (u16, Value) {
    client.request("POST", "/memory", "", &json!({"root": root, "owner": "t", "call": call}).to_string()).unwrap()
}

fn entry(body: &str) -> Value {
    json!({"op": "journal_add", "entry": {"body": body, "category": "finding", "tags": ["t"], "flags": [], "salience": null, "feature": null}})
}

fn journal_files(data: &std::path::Path) -> usize {
    std::fs::read_dir(data.join("journals")).map(|d| d.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "db")).count()).unwrap_or(0)
}

#[test]
fn a_bound_projects_context_is_the_shared_daemons() {
    let place = tempfile::tempdir().unwrap();
    // The shared daemon: two members, the project served by its remote.
    let shared = place.path().join("shared");
    let mut members = Members::load(&shared);
    let alice = members.add("alice", false, 1).unwrap();
    let bob = members.add("bob", false, 2).unwrap();
    members.save(&shared).unwrap();
    harness_daemon::team::add_project(&shared, REMOTE).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    // SAFETY: before any daemon starts; this test binary has this one test.
    unsafe { std::env::set_var("MULTITOOL_REMOTE_PORT", port.to_string()) };
    let start_shared = || {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            match Daemon::start(&shared, 0) {
                Ok(d) => return d,
                Err(_) if Instant::now() < end => std::thread::sleep(Duration::from_millis(200)),
                Err(e) => panic!("{e}"),
            }
        }
    };
    let server = start_shared();
    let url = format!("http://127.0.0.1:{port}");

    // alice's and bob's machines: each its own daemon and its own clone, at its own path.
    let (a_data, b_data) = (place.path().join("alice-data"), place.path().join("bob-data"));
    let (_a, a) = local(&a_data);
    let (_b, b) = local(&b_data);
    let a_root = clone_of(&place.path().join("alice/app"), Some(REMOTE));
    let b_root = clone_of(&place.path().join("bob/code/app"), Some("https://example.com/team/app"));
    for (client, root, token) in [(&a, &a_root, &alice), (&b, &b_root, &bob)] {
        let (status, reg) = client.request("POST", "/register", "", &json!({"root": root, "shared": {"url": url, "token": token}}).to_string()).unwrap();
        assert_eq!(status, 200, "{reg}");
        assert_eq!(reg["shared"]["remote"], "example.com/team/app", "bound: {reg}");
    }

    // alice writes on her machine; it is the shared journal's, and bob reads it there, signed alice.
    let (status, added) = memory(&a, &a_root, entry("a finding of alice's"));
    assert_eq!(status, 200, "{added}");
    let id = added["result"]["id"].as_u64().unwrap();
    let (status, got) = memory(&b, &b_root, json!({"op": "journal_get", "id": id}));
    assert_eq!(status, 200, "{got}");
    assert!(got.to_string().contains("a finding of alice's") && got.to_string().contains("\"member\":\"alice\""), "{got}");
    // A map node too.
    let (_, map) = memory(&a, &a_root, json!({"op": "map_new", "kind": "mindmap", "title": "alice's map", "direction": null}));
    let map_id = map["result"]["id"].as_u64().unwrap();
    let (status, read) = memory(&b, &b_root, json!({"op": "map_read", "map": map_id}));
    assert_eq!((status, read["result"]["title"].as_str()), (200, Some("alice's map")), "{read}");
    // Nothing of it in either machine's own journals.
    assert_eq!((journal_files(&a_data), journal_files(&b_data)), (0, 0), "no local journal of the bound project");

    // A project not bound keeps its own journal on this machine, as ever.
    let solo = clone_of(&place.path().join("alice/solo"), Some("git@example.com:alice/solo.git"));
    assert_eq!(a.request("POST", "/register", "", &json!({"root": solo}).to_string()).unwrap().0, 200);
    assert_eq!(memory(&a, &solo, entry("alice alone")).0, 200);
    assert_eq!(journal_files(&a_data), 1, "the unbound project's journal is local");

    // A token the shared daemon does not know: bound all the same (nothing is written here), and
    // its refusal is told, at the binding and at a write.
    let m_data = place.path().join("mallory-data");
    let (m_daemon, m) = local(&m_data);
    let m_root = clone_of(&place.path().join("mallory/app"), Some(REMOTE));
    let wrong = format!("mt_{}", "0".repeat(64));
    let (status, reg) = m.request("POST", "/register", "", &json!({"root": m_root, "shared": {"url": url, "token": wrong}}).to_string()).unwrap();
    assert_eq!(status, 200, "{reg}");
    assert!(reg["shared"]["error"].as_str().is_some_and(|e| e.contains("401")), "the refusal at the binding: {reg}");
    let (status, why) = memory(&m, &m_root, entry("mallory's"));
    assert!(status != 200 && why.to_string().contains("401"), "{status} {why}");
    assert_eq!(journal_files(&m_data), 0, "a refused member writes nothing here");

    // A local daemon that bound a project removes its relay folder when it stops (journal#2279).
    let mine = || std::fs::read_dir(std::env::temp_dir()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&format!("multitool-remote-{}-", std::process::id()))).count();
    let before = mine();
    m_daemon.shut_down();
    assert_eq!(mine(), before - 1, "mallory's daemon's relay folder is gone");

    // The shared daemon away: a write fails, saying so, and nothing is written here.
    server.shut_down();
    let end = Instant::now() + Duration::from_secs(10);
    let failed = loop {
        let (status, why) = memory(&a, &a_root, entry("while it is away"));
        if status != 200 || Instant::now() > end {
            break (status, why);
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    assert_ne!(failed.0, 200, "{}", failed.1);
    assert!(failed.1.to_string().contains("not reachable") || failed.1.to_string().contains("nothing was written"), "{}", failed.1);
    assert_eq!(journal_files(&a_data), 1, "no local fork");
    // Back: it works again, and the shared journal has what was written before.
    let _server = start_shared();
    let end = Instant::now() + Duration::from_secs(20);
    let back = loop {
        let (status, got) = memory(&a, &a_root, json!({"op": "journal_get", "id": id}));
        if status == 200 || Instant::now() > end {
            break (status, got);
        }
        std::thread::sleep(Duration::from_millis(300));
    };
    assert_eq!(back.0, 200, "{}", back.1);
    assert!(!back.1.to_string().contains("while it is away"));
}
