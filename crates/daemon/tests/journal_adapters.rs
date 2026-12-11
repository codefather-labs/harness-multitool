//! Integration, conformance, lossless migration, and `/register` override tests for CON-231 / IF-28.

use std::path::{Path, PathBuf};

use harness_daemon::Daemon;
use harness_daemon::client::Client;
use harness_daemon::journal_adapters::{self, adapters_dir};
use serde_json::{Value, json};

fn build_template_adapter(data_dir: &Path, name: &str, cargo_toml: &str, main_rs: &str, config_toml: &str) -> PathBuf {
    let sdk_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../journal-sdk").canonicalize().unwrap();
    let sdk_escaped = sdk_dir.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    let fill = |s: &str| s.replace("{{name}}", name).replace("{{sdk}}", &sdk_escaped);

    let dir = adapters_dir(data_dir).join(name);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("Cargo.toml"), fill(cargo_toml)).unwrap();
    std::fs::write(dir.join("src/main.rs"), fill(main_rs)).unwrap();
    std::fs::write(dir.join("config.toml"), fill(config_toml)).unwrap();

    // Share target cache across tests under target/test-journal-adapters so dependency builds stay fast.
    let target_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-journal-adapters")
        .join(name);
    let status = std::process::Command::new("cargo")
        .args(["build", "--release"])
        .env("CARGO_TARGET_DIR", &target_dir)
        .current_dir(&dir)
        .status()
        .expect("cargo build adapter");
    assert!(status.success(), "building adapter {name} failed");

    let built = if cfg!(windows) {
        target_dir.join("release").join(format!("{name}.exe"))
    } else {
        target_dir.join("release").join(name)
    };
    let dest_dir = dir.join("target").join("release");
    std::fs::create_dir_all(&dest_dir).unwrap();
    let dest = if cfg!(windows) {
        dest_dir.join(format!("{name}.exe"))
    } else {
        dest_dir.join(name)
    };
    std::fs::copy(&built, &dest).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    dest
}

fn mem_call(client: &Client, root: &str, call: Value) -> Result<Value, String> {
    let req = json!({
        "root": root,
        "owner": "test",
        "call": call,
    });
    let (status, reply) = client.request("POST", "/memory", "", &req.to_string())?;
    if status == 200 {
        Ok(reply["result"].clone())
    } else {
        Err(reply["error"].as_str().unwrap_or("memory error").to_string())
    }
}

/// Runs the shared CON-231 / IF-28 conformance suite against whichever backend `root` is configured to use.
fn run_backend_conformance(client: &Client, data_dir: &Path, root: &str, other_root: &str, label: &str) {
    // 1. Add specification + todo + blocked todo, check blocking & release.
    let spec = mem_call(
        client,
        root,
        json!({
            "op": "journal_add",
            "entry": {
                "body": "CON-901: Pluggable graph storage contract with Cypher_BM25_Token_Alpha and русский поиск.",
                "category": "decision",
                "tags": ["storage", "con-231"],
                "flags": ["specification", "constraint"],
                "salience": "high",
                "feature": "CON-231",
                "blocked_by": null,
                "proofs": []
            }
        }),
    )
    .unwrap_or_else(|e| panic!("[{label}] add spec: {e}"));
    let spec_id = spec["id"].as_u64().unwrap();

    let blocker = mem_call(
        client,
        root,
        json!({
            "op": "journal_add",
            "entry": {
                "body": format!("Todo step 1 for journal#{spec_id} mentioning Cypher_BM25_Token_Alpha."),
                "category": "todo",
                "tags": ["storage"],
                "flags": ["todo"],
                "salience": null,
                "feature": "CON-231",
                "blocked_by": null,
                "proofs": []
            }
        }),
    )
    .unwrap();
    let blocker_id = blocker["id"].as_u64().unwrap();

    let waiting = mem_call(
        client,
        root,
        json!({
            "op": "journal_add",
            "entry": {
                "body": format!("Todo step 2 waiting on blocker, mentions Cypher_BM25_Token_Alpha."),
                "category": "todo",
                "tags": ["storage"],
                "flags": ["todo"],
                "salience": null,
                "feature": null,
                "blocked_by": blocker_id,
                "proofs": []
            }
        }),
    )
    .unwrap();
    let waiting_id = waiting["id"].as_u64().unwrap();
    assert_eq!(waiting["blocked_by"], json!([blocker_id]), "[{label}] blocked_by set");

    // 2. Closing a todo without verified evidence must be refused (W-42 / W-43).
    let close_err = mem_call(
        client,
        root,
        json!({
            "op": "journal_close",
            "id": blocker_id,
            "resolution": "tried closing without proof"
        }),
    )
    .unwrap_err();
    assert!(
        close_err.contains("verified") || close_err.contains("evidence") || close_err.contains("proof"),
        "[{label}] unproved close must be refused: {close_err}"
    );

    // 3. Record `Implements` + `Verifies` with proof, then close `blocker_id` and confirm `waiting_id` is released.
    let imp = mem_call(
        client,
        root,
        json!({
            "op": "journal_add",
            "entry": {
                "body": format!("Implements journal#{blocker_id}: built storage seam."),
                "category": "update",
                "tags": ["storage"],
                "flags": ["unverified"],
                "salience": null,
                "feature": null,
                "blocked_by": null,
                "proofs": []
            }
        }),
    )
    .unwrap();
    let imp_id = imp["id"].as_u64().unwrap();

    let ver = mem_call(
        client,
        root,
        json!({
            "op": "journal_add",
            "entry": {
                "body": format!("Verifies journal#{imp_id}: ran cargo test --workspace across all targets and verified 0 failures."),
                "category": "verification",
                "tags": ["storage"],
                "flags": ["verified"],
                "salience": null,
                "feature": null,
                "blocked_by": null,
                "proofs": ["cargo test --workspace (0 failed)"]
            }
        }),
    )
    .unwrap();
    let ver_id = ver["id"].as_u64().unwrap();

    mem_call(
        client,
        root,
        json!({
            "op": "journal_close",
            "id": blocker_id,
            "resolution": format!("Verified in journal#{ver_id}.")
        }),
    )
    .unwrap_or_else(|e| panic!("[{label}] close with evidence: {e}"));

    let waiting_after = mem_call(client, root, json!({"op": "journal_get", "id": waiting_id})).unwrap();
    assert!(waiting_after["blocked_by"].is_null(), "[{label}] waiting todo released once blocker closed");

    // 4. Branch traversal, binding entries, lexical + `also` RRF + Russian search, and `possibly_related` (<1% rare subject).
    let branch = mem_call(
        client,
        root,
        json!({"op": "more", "more": {"op": "journal_branch", "id": blocker_id}}),
    )
    .unwrap();
    assert!(branch["entries"].as_array().unwrap().len() >= 3, "[{label}] branch holds todo + implements + verifies");

    let binding = mem_call(client, root, json!({"op": "journal_binding", "limit": 10})).unwrap();
    assert!(
        binding.as_array().unwrap().iter().any(|e| e["id"].as_u64() == Some(spec_id)),
        "[{label}] binding includes specification"
    );

    let hits = mem_call(
        client,
        root,
        json!({
            "op": "journal_search",
            "query": "графовая база",
            "also": ["русский поиск", "pluggable graph storage"]
        }),
    )
    .unwrap();
    assert!(
        hits.as_array().unwrap().iter().any(|e| e["id"].as_u64() == Some(spec_id)),
        "[{label}] journal_search with Russian + English `also` RRF found spec: {hits}"
    );

    let related = mem_call(
        client,
        root,
        json!({
            "op": "journal_related",
            "text": "Checking Cypher_BM25_Token_Alpha integration",
            "exclude": []
        }),
    )
    .unwrap();
    assert!(
        related.as_array().unwrap().iter().any(|c| c["id"].as_u64() == Some(spec_id)),
        "[{label}] journal_related found rare shared subject: {related}"
    );

    // 5. Mind map, flowchart, node state, and cross-map link (CON-196).
    let mm = mem_call(
        client,
        root,
        json!({"op": "map_new", "kind": "mindmap", "title": "Storage Strategy", "direction": null}),
    )
    .unwrap();
    let mm_id = mm["id"].as_u64().unwrap();
    let mm_root = mm["root"].as_u64().unwrap();
    let mm = mem_call(
        client,
        root,
        json!({
            "op": "map_add",
            "map": mm_id,
            "node": {"text": "Adapter Engine", "kind": "decision", "parent": mm_root, "after": null, "label": "", "refs": [spec_id]}
        }),
    )
    .unwrap();
    let mm_node = mm["nodes"].as_array().unwrap().iter().find(|n| n["text"] == "Adapter Engine").unwrap()["id"]
        .as_u64()
        .unwrap();

    let fc = mem_call(
        client,
        root,
        json!({"op": "map_new", "kind": "flowchart", "title": "Adapter Dispatch", "direction": "down"}),
    )
    .unwrap();
    let fc_id = fc["id"].as_u64().unwrap();
    let fc = mem_call(
        client,
        root,
        json!({
            "op": "map_add",
            "map": fc_id,
            "node": {"text": "Start", "kind": "start", "parent": null, "after": null, "label": "", "refs": []}
        }),
    )
    .unwrap();
    let fc_start = fc["nodes"].as_array().unwrap().iter().find(|n| n["text"] == "Start").unwrap()["id"]
        .as_u64()
        .unwrap();
    let fc = mem_call(
        client,
        root,
        json!({
            "op": "map_add",
            "map": fc_id,
            "node": {"text": "Done", "kind": "end", "parent": null, "after": fc_start, "label": "ok", "refs": [ver_id]}
        }),
    )
    .unwrap();
    let fc_end = fc["nodes"].as_array().unwrap().iter().find(|n| n["text"] == "Done").unwrap()["id"]
        .as_u64()
        .unwrap();

    mem_call(
        client,
        root,
        json!({"op": "more", "more": {"op": "map_node_state", "map": mm_id, "node": mm_node, "state": "done"}}),
    )
    .unwrap();
    mem_call(
        client,
        root,
        json!({
            "op": "more",
            "more": {"op": "map_link", "map": mm_id, "from": mm_node, "to": fc_start, "to_map": fc_id, "label": "flow", "refs": []}
        }),
    )
    .unwrap();

    let mm_read = mem_call(client, root, json!({"op": "map_read", "map": mm_id})).unwrap();
    assert_eq!(mm_read["links"].as_array().unwrap().len(), 1, "[{label}] cross-map link stored");
    let _ = fc_end;

    // 6. Project dashboard snapshot & has_journal see entries, mind map, and flowchart SVG through ProjectStore.
    assert!(harness_daemon::project_dash::has_journal(data_dir, root), "[{label}] has_journal is true");
    let snap = harness_daemon::project_dash::snapshot(data_dir, root, None);
    let items = snap["items"].as_array().unwrap();
    assert!(items.iter().any(|i| i["t"] == "entry" && i["entry"]["id"].as_u64() == Some(spec_id)), "[{label}] snapshot has spec entry");
    assert!(items.iter().any(|i| i["t"] == "map" && i["map"]["id"].as_u64() == Some(mm_id)), "[{label}] snapshot has mindmap");
    assert!(
        items.iter().any(|i| i["t"] == "flowchart" && i["map"]["id"].as_u64() == Some(fc_id) && i["svg"].as_str().unwrap_or("").contains("<svg")),
        "[{label}] snapshot has rendered flowchart SVG"
    );

    // 7. Multi-project isolation: `other_root` sharing the same adapter sees none of `root`'s records.
    let other_list = mem_call(
        client,
        other_root,
        json!({"op": "journal_list", "filter": {"category": null, "flags": [], "open": null, "limit": 50}}),
    )
    .unwrap();
    assert!(other_list.as_array().unwrap().is_empty(), "[{label}] other project must be isolated: {other_list}");
}

#[test]
fn custom_compiled_adapter_trust_conformance_migration_and_register_override() {
    let data = tempfile::tempdir().unwrap();
    let proj_a = tempfile::tempdir().unwrap();
    let proj_b = tempfile::tempdir().unwrap();
    let proj_env = tempfile::tempdir().unwrap();
    let root_a = proj_a.path().to_string_lossy().into_owned();
    let root_b = proj_b.path().to_string_lossy().into_owned();
    let root_env = proj_env.path().to_string_lossy().into_owned();

    build_template_adapter(
        data.path(),
        "jsonstore",
        include_str!("../../journal-sdk/template/Cargo.toml"),
        include_str!("../../journal-sdk/template/main.rs"),
        include_str!("../../journal-sdk/template/config.toml"),
    );

    let daemon = Daemon::start(data.path(), 0).unwrap();
    let client = Client::find(data.path()).unwrap();

    // Configure proj_a and proj_b to use `jsonstore` BEFORE approving SHA-256: calls must be refused.
    std::fs::create_dir_all(proj_a.path().join(".harness")).unwrap();
    std::fs::write(proj_a.path().join(".harness/journal.toml"), "adapter = \"jsonstore\"\n").unwrap();
    std::fs::create_dir_all(proj_b.path().join(".harness")).unwrap();
    std::fs::write(proj_b.path().join(".harness/journal.toml"), "adapter = \"jsonstore\"\n").unwrap();

    let unapproved = mem_call(&client, &root_a, json!({"op": "map_list"})).unwrap_err();
    assert!(unapproved.contains("not approved"), "unapproved binary must be refused: {unapproved}");

    // Approve SHA-256 via admin route (as Settings > Journal `a` key does).
    client.journal_adapter_approve("jsonstore").unwrap();

    // Run the full conformance suite on the compiled external adapter!
    run_backend_conformance(&client, data.path(), &root_a, &root_b, "custom-jsonstore");

    // Migrate proj_a from `jsonstore` -> `sqlite` via daemon `POST /journal/migrate`, then verify exact state.
    let rep = client.journal_migrate(&root_a, "sqlite", "", "", "", "", false).unwrap();
    assert_eq!((rep.from_adapter.as_str(), rep.to_adapter.as_str()), ("jsonstore", "sqlite"));
    assert!(rep.new_entries >= 4 && rep.maps == 2, "migration report: {rep:?}");
    let after_toml = std::fs::read_to_string(proj_a.path().join(".harness/journal.toml")).unwrap();
    assert!(after_toml.contains("adapter = \"sqlite\""), "{after_toml}");

    // Test startup env var override forwarded on `/register` to an ALREADY-RUNNING daemon (without touching journal.toml).
    let (status, _) = client
        .request(
            "POST",
            "/register",
            "",
            &json!({
                "root": root_env,
                "journal": {
                    "adapter": "jsonstore"
                }
            })
            .to_string(),
        )
        .unwrap();
    assert_eq!(status, 200);
    assert!(!proj_env.path().join(".harness/journal.toml").exists(), "/register override must not write journal.toml");
    let view = client.journal_adapters_view(&root_env).unwrap();
    assert_eq!(view["active_adapter"], "jsonstore");
    assert_eq!(view["env_override"], "jsonstore");
    let added = mem_call(
        &client,
        &root_env,
        json!({
            "op": "journal_add",
            "entry": {
                "body": "Written via /register MULTITOOL_JOURNAL_ADAPTER override.",
                "category": "finding",
                "tags": ["env"],
                "flags": [],
                "salience": null,
                "feature": null,
                "blocked_by": null,
                "proofs": []
            }
        }),
    )
    .unwrap();
    assert_eq!(added["id"].as_u64(), Some(1));
    let (_, sq_env_place) = journal_adapters::project_place(data.path(), &root_env);
    assert!(
        !sq_env_place.file.exists(),
        "SQLite file must NOT be created when MULTITOOL_JOURNAL_ADAPTER override routes to jsonstore"
    );
    let store_text = std::fs::read_to_string(adapters_dir(data.path()).join("jsonstore/store.json")).unwrap();
    assert!(
        store_text.contains("Written via /register MULTITOOL_JOURNAL_ADAPTER override."),
        "external jsonstore adapter persisted the write for root_env"
    );

    daemon.shut_down();
}

#[test]
fn postgres_and_neo4j_conformance_four_hop_lossless_migration_and_env_override() {
    let (Ok(pg_url), Ok(neo_url)) = (std::env::var("TEST_POSTGRES_URL"), std::env::var("TEST_NEO4J_URL")) else {
        eprintln!("skipping live Docker test: set TEST_POSTGRES_URL and TEST_NEO4J_URL to run");
        return;
    };
    let pg_user = std::env::var("TEST_POSTGRES_USER").unwrap_or_else(|_| "postgres".into());
    let pg_pw = std::env::var("TEST_POSTGRES_PASSWORD").unwrap_or_default();
    let pg_db = std::env::var("TEST_POSTGRES_DB").unwrap_or_else(|_| "postgres".into());
    let neo_user = std::env::var("TEST_NEO4J_USER").unwrap_or_else(|_| "neo4j".into());
    let neo_pw = std::env::var("TEST_NEO4J_PASSWORD").expect("TEST_NEO4J_PASSWORD required");
    let neo_db = std::env::var("TEST_NEO4J_DB").unwrap_or_else(|_| "neo4j".into());

    let data = tempfile::tempdir().unwrap();
    build_template_adapter(
        data.path(),
        "postgres",
        include_str!("../../journal-sdk/template/postgres_Cargo.toml"),
        include_str!("../../journal-sdk/template/postgres_main.rs"),
        include_str!("../../journal-sdk/template/postgres_config.toml"),
    );
    build_template_adapter(
        data.path(),
        "neo4j",
        include_str!("../../journal-sdk/template/neo4j_Cargo.toml"),
        include_str!("../../journal-sdk/template/neo4j_main.rs"),
        include_str!("../../journal-sdk/template/neo4j_config.toml"),
    );

    let daemon = Daemon::start(data.path(), 0).unwrap();
    let client = Client::find(data.path()).unwrap();
    client.journal_adapter_approve("postgres").unwrap();
    client.journal_adapter_approve("neo4j").unwrap();

    // 1. Conformance on built-in SQLite.
    let sq_a = tempfile::tempdir().unwrap();
    let sq_b = tempfile::tempdir().unwrap();
    run_backend_conformance(
        &client,
        data.path(),
        &sq_a.path().to_string_lossy(),
        &sq_b.path().to_string_lossy(),
        "sqlite",
    );

    // 2. Conformance on PostgreSQL 17.
    let pg_a = tempfile::tempdir().unwrap();
    let pg_b = tempfile::tempdir().unwrap();
    client
        .journal_adapter_save(&pg_a.path().to_string_lossy(), "postgres", &pg_url, &pg_db, &pg_user, &pg_pw)
        .unwrap();
    client
        .journal_adapter_save(&pg_b.path().to_string_lossy(), "postgres", &pg_url, &pg_db, &pg_user, &pg_pw)
        .unwrap();
    run_backend_conformance(
        &client,
        data.path(),
        &pg_a.path().to_string_lossy(),
        &pg_b.path().to_string_lossy(),
        "postgres",
    );

    // 3. Conformance on Neo4j 5 (property graph + Lucene BM25).
    let neo_a = tempfile::tempdir().unwrap();
    let neo_b = tempfile::tempdir().unwrap();
    client
        .journal_adapter_save(&neo_a.path().to_string_lossy(), "neo4j", &neo_url, &neo_db, &neo_user, &neo_pw)
        .unwrap();
    client
        .journal_adapter_save(&neo_b.path().to_string_lossy(), "neo4j", &neo_url, &neo_db, &neo_user, &neo_pw)
        .unwrap();
    run_backend_conformance(
        &client,
        data.path(),
        &neo_a.path().to_string_lossy(),
        &neo_b.path().to_string_lossy(),
        "neo4j",
    );

    // 4. Four-hop lossless migration on `sq_a`: SQLite -> PostgreSQL -> Neo4j 5 -> SQLite!
    let hop_root = sq_a.path().to_string_lossy().into_owned();
    let (_, sq_place) = journal_adapters::project_place(data.path(), &hop_root);
    let baseline_entries = mem_call(
        &client,
        &hop_root,
        json!({"op": "journal_list", "filter": {"category": null, "flags": [], "open": null, "limit": 100}}),
    )
    .unwrap();
    let baseline_maps = mem_call(&client, &hop_root, json!({"op": "map_list"})).unwrap();
    assert_eq!(baseline_entries.as_array().unwrap().len(), 5);
    assert_eq!(baseline_maps.as_array().unwrap().len(), 2);

    // Hop 1: SQLite -> PostgreSQL
    let r1 = client
        .journal_migrate(&hop_root, "postgres", &pg_url, &pg_db, &pg_user, &pg_pw, false)
        .unwrap();
    assert_eq!((r1.from_adapter.as_str(), r1.to_adapter.as_str(), r1.new_entries, r1.maps), ("sqlite", "postgres", 5, 2));
    assert!(sq_place.file.exists(), "original SQLite file must stay intact after migrating away");

    // Verify `.harness/journal.toml` has ZERO secrets and `journal_secrets.json` is 0600.
    let toml_pg = std::fs::read_to_string(sq_a.path().join(".harness/journal.toml")).unwrap();
    if !pg_pw.is_empty() {
        assert!(!toml_pg.contains(&pg_pw), "journal.toml must never hold password");
    }

    // Hop 2: PostgreSQL -> Neo4j 5
    let r2 = client
        .journal_migrate(&hop_root, "neo4j", &neo_url, &neo_db, &neo_user, &neo_pw, false)
        .unwrap();
    assert_eq!((r2.from_adapter.as_str(), r2.to_adapter.as_str(), r2.new_entries, r2.maps), ("postgres", "neo4j", 5, 2));
    let toml_neo = std::fs::read_to_string(sq_a.path().join(".harness/journal.toml")).unwrap();
    assert!(!toml_neo.contains(&neo_pw), "journal.toml must never hold Neo4j password: {toml_neo}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(data.path().join("daemon/journal_secrets.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "journal_secrets.json must be 0600");
    }

    // Remove the old SQLite file so Hop 3 (`Neo4j 5 -> SQLite`) proves every single record comes back from Neo4j 5 alone!
    std::fs::remove_file(&sq_place.file).unwrap();

    // Hop 3: Neo4j 5 -> SQLite (4th state in SQLite -> Postgres -> Neo4j -> SQLite)
    let r3 = client
        .journal_migrate(&hop_root, "sqlite", "", "", "", "", false)
        .unwrap();
    assert_eq!((r3.from_adapter.as_str(), r3.to_adapter.as_str(), r3.new_entries, r3.maps), ("neo4j", "sqlite", 5, 2));

    let final_entries = mem_call(
        &client,
        &hop_root,
        json!({"op": "journal_list", "filter": {"category": null, "flags": [], "open": null, "limit": 100}}),
    )
    .unwrap();
    assert_eq!(final_entries, baseline_entries, "4-hop round-trip must preserve every entry, timestamp, flag, resolution and proof exactly");

    for pair in baseline_maps.as_array().unwrap() {
        let mid = pair[0].as_u64().unwrap();
        let m = mem_call(&client, &hop_root, json!({"op": "map_read", "map": mid})).unwrap();
        assert!(!m["nodes"].as_array().unwrap().is_empty(), "map {mid} nodes preserved");
    }
    let mm1 = mem_call(&client, &hop_root, json!({"op": "map_read", "map": 1})).unwrap();
    assert_eq!(mm1["links"].as_array().unwrap().len(), 1, "cross-map link preserved across 4-hop migration");

    // 5. Startup `MULTITOOL_JOURNAL_ADAPTER=neo4j` override via `/register` against the already-running daemon.
    let env_proj = tempfile::tempdir().unwrap();
    let env_root = env_proj.path().to_string_lossy().into_owned();
    let (status, _) = client
        .request(
            "POST",
            "/register",
            "",
            &json!({
                "root": env_root,
                "journal": {
                    "adapter": "neo4j",
                    "url": neo_url,
                    "database": neo_db,
                    "user": neo_user,
                    "password": neo_pw
                }
            })
            .to_string(),
        )
        .unwrap();
    assert_eq!(status, 200);
    assert!(!env_proj.path().join(".harness/journal.toml").exists());
    let neo_rec = mem_call(
        &client,
        &env_root,
        json!({
            "op": "journal_add",
            "entry": {
                "body": "Neo4j entry written through startup MULTITOOL_JOURNAL_ADAPTER /register override.",
                "category": "finding",
                "tags": ["neo4j", "env"],
                "flags": [],
                "salience": null,
                "feature": "CON-231",
                "blocked_by": null,
                "proofs": []
            }
        }),
    )
    .unwrap();
    assert_eq!(neo_rec["id"].as_u64(), Some(1));
    let neo_hits = mem_call(
        &client,
        &env_root,
        json!({"op": "journal_search", "query": "MULTITOOL_JOURNAL_ADAPTER", "also": []}),
    )
    .unwrap();
    assert_eq!(neo_hits.as_array().unwrap().len(), 1);

    daemon.shut_down();
}
