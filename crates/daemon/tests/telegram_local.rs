//! CON-207 (journal#1742): the Telegram channel through a local Bot API server. The server here
//! is a fake, a Python script standing for Telegram's telegram-bot-api in its local mode: it
//! records how it was started, answers getMe and getUpdates, gives files as local paths, and
//! takes uploads as file:// paths. The cloud server is a fake on real HTTP.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use harness_api::Secret;
use harness_daemon::bot_server::LocalServer;
use harness_daemon::client::Client;
use harness_daemon::telegram::Config;
use harness_daemon::*;
use serde_json::{Value, json};

const TOKEN: &str = "123456:SECRETTOKEN";
const HASH: &str = "0123456789abcdef0123456789abcdef";
const BIG: u64 = 300 * 1024 * 1024;

/// The fake local server. Its folder holds: started.json (argv, and which credentials came by the
/// environment), updates.json (what getUpdates answers), calls.jsonl (every call), and the files
/// it 'got', in work/.
const FAKE_SERVER: &str = r#"#!/usr/bin/env python3
import json, os, sys, http.server
args = sys.argv[1:]
opt = lambda name: next((a.split("=", 1)[1] for a in args if a.startswith(name + "=")), None)
port, work = int(opt("--http-port")), opt("--dir")
home = os.path.dirname(work)
json.dump({"argv": args, "env_id": os.environ.get("TELEGRAM_API_ID"), "env_hash_set": bool(os.environ.get("TELEGRAM_API_HASH"))}, open(os.path.join(home, "started.json"), "w"))
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self): self.do_POST()
    def do_POST(self):
        n = int(self.headers.get("content-length") or 0)
        body = json.loads(self.rfile.read(n) or b"{}") if n else {}
        method = self.path.rsplit("/", 1)[-1]
        open(os.path.join(home, "calls.jsonl"), "a").write(json.dumps({"method": method, "body": body}) + "\n")
        result = True
        if method == "getMe": result = {"id": 123456, "is_bot": True, "username": "fake_bot"}
        elif method == "getUpdates":
            try: updates = json.load(open(os.path.join(home, "updates.json")))
            except Exception: updates = []
            result = [u for u in updates if u["update_id"] >= body.get("offset", 0)]
        elif method == "getFile":
            path = os.path.join(work, "documents", "file_0.bin")
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "wb") as f: f.truncate(%BIG%)
            result = {"file_id": body.get("file_id"), "file_path": path}
        elif method in ("sendMessage", "sendDocument", "sendPhoto"): result = {"message_id": 1}
        out = json.dumps({"ok": True, "result": result}).encode()
        self.send_response(200); self.send_header("content-type", "application/json"); self.send_header("content-length", str(len(out))); self.end_headers(); self.wfile.write(out)
http.server.ThreadingHTTPServer(("127.0.0.1", port), H).serve_forever()
"#;

#[derive(Default)]
struct Cloud {
    calls: Vec<String>,
    /// Given once to the next getUpdates.
    updates: Vec<Value>,
}

/// The cloud server: it records each method called.
fn fake_cloud() -> (String, Arc<Mutex<Cloud>>) {
    let server = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
    let url = format!("http://127.0.0.1:{}", server.server_addr().to_ip().unwrap().port());
    let cloud = Arc::new(Mutex::new(Cloud::default()));
    let state = cloud.clone();
    std::thread::spawn(move || {
        while let Ok(mut request) = server.recv() {
            let path = request.url().to_string();
            let mut raw = Vec::new();
            let _ = std::io::Read::read_to_end(request.as_reader(), &mut raw);
            let method = path.rsplit('/').next().unwrap().to_string();
            state.lock().unwrap().calls.push(method.clone());
            let reply = match method.as_str() {
                "getUpdates" => json!({"ok": true, "result": std::mem::take(&mut state.lock().unwrap().updates)}),
                "getFile" => json!({"ok": true, "result": {"file_path": "documents/x.bin"}}),
                _ => json!({"ok": true, "result": true}),
            };
            let _ = request.respond(tiny_http::Response::from_string(reply.to_string()));
        }
    });
    (url, cloud)
}

fn fake_binary(dir: &Path, script: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join("telegram-bot-api");
    std::fs::write(&path, script.replace("%BIG%", &BIG.to_string())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

fn config(cloud: &str, server: Option<LocalServer>) -> Config {
    Config { base_url: cloud.into(), token: Secret::new(TOKEN), allowed_users: vec![42], chat: None, poll_timeout_s: 0, transcriber: None, terminal: None, local_server: server, shared: None }
}

fn until(what: &str, secs: u64, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(secs), "waiting for: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn notifications(events: &[Numbered]) -> Vec<String> {
    events.iter().filter_map(|e| if let WindowEvent::Notification { text, .. } = &e.event { Some(text.clone()) } else { None }).collect()
}

fn document(id: i64, name: &str, size: u64) -> Value {
    json!({"update_id": id, "message": {"message_id": id, "from": {"id": 42}, "chat": {"id": -100}, "document": {"file_id": "big", "file_name": name, "file_size": size}}})
}

fn calls(home: &Path) -> Vec<Value> {
    std::fs::read_to_string(home.join("calls.jsonl")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

fn alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists() && !std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default().contains(") Z ")
}

#[test]
#[cfg(target_os = "linux")]
fn a_local_server_moves_the_bot_and_takes_files_of_any_size() {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let home = data.path().join("telegram-bot-api");
    let binary = fake_binary(&home.join("bin"), FAKE_SERVER);
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("updates.json"), json!([document(1, "film.mkv", BIG)]).to_string()).unwrap();
    let (cloud_url, cloud) = fake_cloud();
    let server = LocalServer { binary, api_id: "1234".into(), api_hash: Secret::new(HASH), dir: home.clone() };

    let daemon = Daemon::start(data.path(), 0).unwrap();
    let client = Client::find(data.path()).unwrap();
    let window = client.register(&root.path().to_string_lossy()).unwrap().window;
    daemon.start_telegram(config(&cloud_url, Some(server.clone())));

    // Started on 127.0.0.1 in local mode, the credentials only in its environment.
    // Whole: the fake server's json.dump opens the file before it writes (journal#2104).
    until("the server started", 20, || std::fs::read_to_string(home.join("started.json")).is_ok_and(|t| serde_json::from_str::<Value>(&t).is_ok()));
    let started: Value = serde_json::from_str(&std::fs::read_to_string(home.join("started.json")).unwrap()).unwrap();
    let argv: Vec<&str> = started["argv"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(argv.contains(&"--local") && argv.contains(&"--http-ip-address=127.0.0.1"), "{argv:?}");
    assert_eq!(started["env_id"], "1234");
    assert_eq!(started["env_hash_set"], true);
    until("its pid file", 20, || std::fs::read_to_string(home.join("server.pid")).is_ok_and(|p| p.trim().parse::<u32>().is_ok()));
    let pid: u32 = std::fs::read_to_string(home.join("server.pid")).unwrap().trim().parse().unwrap();
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap();
    assert!(!String::from_utf8_lossy(&cmdline).contains(HASH), "no api_hash on the command line");

    // A 300 MB file, over the cloud's 20 MB: moved in, not refused.
    let mut got = Vec::new();
    until("the file reaches the window", 30, || {
        got.extend(notifications(&client.poll(&window, 0).unwrap()));
        !got.is_empty()
    });
    let text = &got[0];
    assert!(text.starts_with("attached: ") && text.contains("300.0 MB"), "{text}");
    let path = text.trim_start_matches("attached: ").split(" (").next().unwrap();
    assert_eq!(std::fs::metadata(path).unwrap().len(), BIG, "the whole file");
    assert!(path.starts_with(&data.path().join("telegram").join("files").to_string_lossy().to_string()));
    assert!(!home.join("work").join("documents").join("file_0.bin").exists(), "the server's copy is gone");

    // Logged out of the cloud once; polled locally, never on the cloud.
    let logged_out = || cloud.lock().unwrap().calls.iter().filter(|c| *c == "logOut").count();
    assert_eq!(logged_out(), 1);
    assert!(!cloud.lock().unwrap().calls.iter().any(|c| c == "getUpdates"), "the cloud is not polled");
    assert!(calls(&home).iter().any(|c| c["method"] == "getUpdates"));

    // A file of 120 MB goes by its path, over the cloud's 50 MB.
    let out = tempfile::tempdir().unwrap();
    let report = out.path().join("report.bin");
    std::fs::File::create(&report).unwrap().set_len(120 * 1024 * 1024).unwrap();
    client.telegram_send("here", std::slice::from_ref(&report), None).unwrap();
    let sent = calls(&home).into_iter().find(|c| c["method"] == "sendDocument").expect("sendDocument");
    assert_eq!(sent["body"]["document"], format!("file://{}", std::fs::canonicalize(&report).unwrap().display()));
    assert_eq!(sent["body"]["caption"], "here");

    // The channel is replaced (settings saved): the old server goes with it.
    daemon.stop_channels();
    until("the server stopped", 10, || !alive(pid));
    drop(client);

    // The channel again, as after a daemon restart: the bot is local already, so no second
    // log-out. (telegram.json carries that across daemons.)
    std::fs::write(home.join("updates.json"), "[]").unwrap();
    daemon.start_telegram(config(&cloud_url, Some(server)));
    until("the server started again", 20, || std::fs::read_to_string(home.join("server.pid")).is_ok_and(|p| p.trim().parse::<u32>().is_ok_and(|p| p != pid)));
    until("polled again", 20, || calls(&home).iter().filter(|c| c["method"] == "getMe").count() >= 2);
    assert_eq!(logged_out(), 1, "logged out once only");
    daemon.stop_channels();
}

#[test]
fn on_the_cloud_the_limits_are_said_as_telegrams() {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let (cloud_url, cloud) = fake_cloud();
    let daemon = Daemon::start(data.path(), 0).unwrap();
    let client = Client::find(data.path()).unwrap();
    let window = client.register(&root.path().to_string_lossy()).unwrap().window;
    // A server set up but missing: the cloud is used, and the reason is told.
    let missing = LocalServer { binary: data.path().join("nothing"), api_id: "1".into(), api_hash: Secret::new(HASH), dir: data.path().join("srv") };
    daemon.start_telegram(Config { chat: Some(-100), ..config(&cloud_url, Some(missing)) });
    until("the reason is in the status", 10, || client.stats().unwrap()["telegram"]["last_error"].as_str().is_some_and(|e| e.contains("not built")));
    assert_eq!(client.stats().unwrap()["telegram"]["server"], "cloud");
    assert!(!cloud.lock().unwrap().calls.iter().any(|c| c == "logOut"), "no log-out without a local server");
    let out = tempfile::tempdir().unwrap();
    let big = out.path().join("big.bin");
    std::fs::File::create(&big).unwrap().set_len(60 * 1024 * 1024).unwrap();
    let refused = client.telegram_send("x", &[big], None).unwrap_err();
    assert!(refused.contains("cloud Bot API takes at most 50 MB") && refused.contains("multitool telegram server setup"), "{refused}");
    // A 25 MB document on the cloud: not fetched, and the user is told why and what lifts it.
    cloud.lock().unwrap().updates = vec![document(1, "film.mkv", 25 * 1024 * 1024)];
    let mut got = Vec::new();
    until("the refusal reaches the window", 10, || {
        got.extend(notifications(&client.poll(&window, 0).unwrap()));
        !got.is_empty()
    });
    assert!(got[0].contains("over Telegram's cloud limit of 20 MB"), "{got:?}");
    assert!(!cloud.lock().unwrap().calls.iter().any(|c| c == "getFile"), "never fetched");
    let _ = std::io::stdout().flush();
}

/// CON-207 + CON-239 amended (journal#3274, todo journal#3276): Master Hub running a local Bot API
/// server exposes authenticated `/bot-api/<method>` and `/bot-api/file?path=...` streaming proxy
/// on `:40726`, blocks unauthorized (401) and path-traversal (403) requests, and advertises
/// `bot_api_proxy: true` so a Slave Peer can fetch >20 MB videos and call Bot API RPCs via Master.
#[test]
fn master_hub_proxies_local_bot_api_and_big_files_to_slave() {
    let dir = tempfile::tempdir().unwrap();
    let work_dir = dir.path().join("work");
    let videos_dir = work_dir.join("videos");
    std::fs::create_dir_all(&videos_dir).unwrap();
    // Create a 22 MB sparse/patterned file (>20 MB cloud limit) inside work_dir.
    let big_file = videos_dir.join("clip_22mb.mp4");
    {
        let mut f = std::fs::File::create(&big_file).unwrap();
        let chunk = vec![0xABu8; 1024 * 1024];
        for _ in 0..22 {
            f.write_all(&chunk).unwrap();
        }
    }
    let secret_outside = dir.path().join("secret.txt");
    std::fs::write(&secret_outside, b"top-secret").unwrap();

    // Fake local Bot API server answering getFile and sendMessage.
    let upstream_server = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
    let upstream_url = format!("http://127.0.0.1:{}", upstream_server.server_addr().to_ip().unwrap().port());
    let big_file_str = big_file.to_string_lossy().into_owned();
    let seen_methods = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_clone = seen_methods.clone();
    std::thread::spawn(move || {
        while let Ok(mut req) = upstream_server.recv() {
            let url = req.url().to_string();
            let method = url.rsplit('/').next().unwrap_or_default().to_string();
            let mut raw = Vec::new();
            let _ = std::io::Read::read_to_end(req.as_reader(), &mut raw);
            seen_clone.lock().unwrap().push(method.clone());
            let reply = match method.as_str() {
                "getFile" => json!({"ok": true, "result": {"file_id": "vid22", "file_path": big_file_str}}),
                "sendMessage" => json!({"ok": true, "result": {"message_id": 77}}),
                _ => json!({"ok": true, "result": true}),
            };
            let _ = req.respond(tiny_http::Response::from_string(reply.to_string()));
        }
    });

    let token = Secret::new(TOKEN);
    let bearer = harness_daemon::telegram_hub::hub_auth_token(TOKEN);
    let hub = harness_daemon::telegram_hub::HubServer::start(
        "127.0.0.1:0",
        &token,
        "linux".into(),
        Arc::new(Vec::new),
        Arc::new(|_, _, _| Err("unused".into())),
    )
    .unwrap();
    hub.set_bot_api_upstream(Some(harness_daemon::telegram_hub::BotApiUpstream {
        base_url: upstream_url,
        work_dir: work_dir.clone(),
        bot_token: token.clone(),
    }));
    let proxy_base = format!("http://127.0.0.1:{}/bot-api", hub.port());
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();

    // 1. Missing/bad bearer -> 401 Unauthorized.
    let unauth = agent.post(&format!("{proxy_base}/sendMessage")).send("{}").unwrap();
    assert_eq!(unauth.status().as_u16(), 401);

    // 2. Path traversal outside work_dir -> 403 Forbidden.
    let outside_encoded = secret_outside.to_string_lossy().replace('/', "%2F");
    let traversal = agent
        .get(&format!("{proxy_base}/file?path={outside_encoded}"))
        .header("authorization", &format!("Bearer {bearer}"))
        .call()
        .unwrap();
    assert_eq!(traversal.status().as_u16(), 403);

    // 3. Authenticated RPC proxy (`sendMessage` & `getFile`) -> 200 OK.
    let mut send_resp = agent
        .post(&format!("{proxy_base}/sendMessage"))
        .header("authorization", &format!("Bearer {bearer}"))
        .header("content-type", "application/json")
        .send(json!({"chat_id": -100, "text": "hello from slave"}).to_string())
        .unwrap();
    assert_eq!(send_resp.status().as_u16(), 200);
    let send_json: Value = send_resp.body_mut().read_json().unwrap();
    assert_eq!(send_json["result"]["message_id"], 77);

    // 4. Authenticated streaming file download (>20 MB!) -> 200 OK, exact 22 MB bytes.
    let mut file_url_enc = String::new();
    for b in big_file.to_string_lossy().bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => file_url_enc.push(b as char),
            _ => file_url_enc.push_str(&format!("%{b:02X}")),
        }
    }
    let mut dl = agent
        .get(&format!("{proxy_base}/file?path={file_url_enc}"))
        .header("authorization", &format!("Bearer {bearer}"))
        .call()
        .unwrap();
    assert_eq!(dl.status().as_u16(), 200);
    let mut sink = std::io::sink();
    let copied = std::io::copy(&mut dl.body_mut().with_config().limit(64 * 1024 * 1024).reader(), &mut sink).unwrap();
    assert_eq!(copied, 22 * 1024 * 1024);

    // 5. Slave PeerMesh connected to Master Hub automatically learns `bot_api_proxy_url`.
    let mesh = Arc::new(harness_daemon::telegram_hub::PeerMesh::new("windows".into()));
    let connected = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ws_url = format!("ws://127.0.0.1:{}/telegram/hub", hub.port());
    let mesh_c = mesh.clone();
    let conn_c = connected.clone();
    let stop_c = stop.clone();
    let tok_c = token.clone();
    let handle = std::thread::spawn(move || {
        let failover = harness_daemon::telegram_hub::FailoverConfig::production("ws://127.0.0.1:0/telegram/hub".into(), 1, None);
        harness_daemon::telegram_hub::run_peer_loop_with_failover(
            &ws_url,
            &tok_c,
            &conn_c,
            &mesh_c,
            &failover,
            Arc::new(Vec::new),
            Arc::new(Vec::new),
            Arc::new(|_, _, _| Err("unused".into())),
            || !stop_c.load(std::sync::atomic::Ordering::Relaxed),
            || {},
            |_| {},
            |_| {},
        );
    });
    until("slave learns Master bot_api_proxy_url", 5, || mesh.bot_api_proxy_url().as_deref() == Some(proxy_base.as_str()));
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    hub.stop();
    let _ = handle.join();
    assert!(seen_methods.lock().unwrap().iter().any(|m| m == "sendMessage"));
}
