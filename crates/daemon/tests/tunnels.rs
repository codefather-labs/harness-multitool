//! CON-215 B (journal#1863, protocol journal#1872): a project's dashboard tunnel, opened by the
//! agent's tool: the user's own ngrok, run by the daemon at its public port; or the site's relay,
//! to which the daemon connects out, registers its page by hash, and relays each browser socket
//! to its own public listener, whose launch-data check decides.

use std::net::TcpListener;
use std::time::{Duration, Instant};

use harness_api::Secret;
use harness_daemon::telegram::Config;
use harness_daemon::*;
use serde_json::{Value, json};

const TOKEN: &str = "123456:test-token";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn launch(user: i64) -> String {
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() - 30;
    let user = format!(r#"{{"id":{user}}}"#);
    let mut fields = [("auth_date", at.to_string()), ("user", user)];
    fields.sort();
    let check = fields.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("\n");
    let hash = hex(&webapp::hmac_sha256(&webapp::hmac_sha256(b"WebAppData", TOKEN.as_bytes()), check.as_bytes()));
    let enc = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    let mut parts: Vec<String> = fields.iter().map(|(k, v)| format!("{k}={}", enc(v))).collect();
    parts.push(format!("hash={hash}"));
    format!("init={}", enc(&parts.join("&")))
}

fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !ok() {
        assert!(Instant::now() < until, "waited for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn read_json(ws: &mut tungstenite::WebSocket<std::net::TcpStream>) -> Value {
    loop {
        match ws.read().unwrap() {
            tungstenite::Message::Text(t) => return serde_json::from_str(t.as_str()).unwrap(),
            _ => continue,
        }
    }
}

/// Both kinds in one test: they set this process's environment (MULTITOOL_NGROK, MULTITOOL_RELAY_URL).
#[test]
fn a_tunnel_opens_by_the_agents_tool_and_relays_only_what_the_launch_data_opens() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().to_string_lossy().into_owned();
    let tools = tempfile::tempdir().unwrap();

    // A fake ngrok that says how it was started and stays up.
    let said = tools.path().join("ngrok-args");
    let ngrok = tools.path().join("ngrok");
    std::fs::write(&ngrok, format!("#!/bin/sh\necho \"$@\" > {}\nexec sleep 600\n", said.display())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&ngrok, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    // A fake relay: the site's side of journal#1872, plain ws on this machine.
    let relay = TcpListener::bind("127.0.0.1:0").unwrap();
    let relay_port = relay.local_addr().unwrap().port();
    unsafe {
        std::env::set_var("MULTITOOL_NGROK", &ngrok);
        std::env::set_var("MULTITOOL_RELAY_URL", format!("ws://127.0.0.1:{relay_port}/relay"));
    }

    let daemon = Daemon::start(data.path(), 0).unwrap();
    daemon.start_telegram(Config { base_url: "http://127.0.0.1:1".into(), token: Secret::new(TOKEN), allowed_users: vec![42], chat: None, poll_timeout_s: 0, transcriber: None, terminal: None, local_server: None, shared: None });
    let client = client::Client::find(data.path()).unwrap();
    client.request("POST", "/memory", "", &json!({"root": root, "owner": "t", "call": {"op": "journal_add", "entry": {"body": "x", "category": "finding", "tags": ["t"], "flags": [], "salience": null, "feature": null}}}).to_string()).unwrap();
    let project = project_dash::id_of_folder(data.path(), &root);

    // None yet: the two kinds offered.
    let (status, none) = daemon.tunnel_op("dashboard_tunnel_status", &root, &json!({}));
    assert_eq!(status, 200);
    assert!(none["tunnel"].is_null() && none["options"].as_str().unwrap().contains("ask_user"), "{none}");
    assert!(daemon.tunnel_op("dashboard_tunnel_open", &root, &json!({"kind": "ngrok", "url": "not a domain"})).0 == 400);

    // ngrok: run at the public port, its address kept. The fake ngrok is a shell script.
    #[cfg(unix)]
    {
        let (status, opened) = daemon.tunnel_op("dashboard_tunnel_open", &root, &json!({"kind": "ngrok", "url": "https://me.ngrok-free.dev"}));
        assert_eq!(status, 200, "{opened}");
        assert_eq!(opened["url"], format!("https://me.ngrok-free.dev/dashboard/project/{project}/"));
        wait_for("ngrok to start", || std::fs::read_to_string(&said).is_ok_and(|s| !s.is_empty()));
        let args = std::fs::read_to_string(&said).unwrap();
        assert!(args.contains("http") && args.contains("--url https://me.ngrok-free.dev") && args.contains(&daemon.public_port().to_string()), "{args}");
        assert_eq!(tunnels::load(data.path())[&project].kind, "ngrok");
    }

    // The site: the daemon connects out, registers its page by hash, and gets its address.
    let opener = std::thread::spawn({
        let root = root.clone();
        let daemon = daemon.clone();
        move || daemon.tunnel_op("dashboard_tunnel_open", &root, &json!({"kind": "site"}))
    });
    let (stream, _) = relay.accept().unwrap();
    let mut site = tungstenite::accept(stream).unwrap();
    let register = read_json(&mut site);
    assert_eq!(register["t"], "register");
    assert_eq!(register["page"], page_hash());
    let (tunnel, secret) = (register["tunnel"].as_str().unwrap().to_string(), register["secret"].as_str().unwrap().to_string());
    assert_eq!(secret.len(), 64);
    site.send(tungstenite::Message::text(json!({"t": "ok", "url": format!("https://site.test/d/{tunnel}/"), "lease_s": 900}).to_string())).unwrap();
    let (status, opened) = opener.join().unwrap();
    assert_eq!(status, 200, "{opened}");
    assert_eq!(opened["url"], format!("https://site.test/d/{tunnel}/"));
    assert_eq!(tunnels::load(data.path())[&project].kind, "site");

    // A browser socket with the owner's launch data: relayed from the daemon's own listener.
    site.send(tungstenite::Message::text(json!({"t": "open", "stream": 1, "tail": "games/ws", "query": launch(42)}).to_string())).unwrap();
    let first = read_json(&mut site);
    assert_eq!((first["t"].as_str(), first["stream"].as_u64()), (Some("data"), Some(1)), "{first}");
    let inner: Value = serde_json::from_str(first["text"].as_str().unwrap()).unwrap();
    assert_eq!(inner["type"], "hello", "{inner}");
    // Someone else's launch data: the listener refuses, and the stream is closed with its status.
    site.send(tungstenite::Message::text(json!({"t": "open", "stream": 2, "tail": "ws", "query": launch(7)}).to_string())).unwrap();
    let mut refused = None;
    let until = Instant::now() + Duration::from_secs(10);
    while refused.is_none() && Instant::now() < until {
        let m = read_json(&mut site);
        if m["stream"] == 2 {
            refused = Some(m);
        }
    }
    let refused = refused.expect("stream 2 answered");
    assert_eq!((refused["t"].as_str(), refused["status"].as_u64()), (Some("close"), Some(401)), "{refused}");

    // The relay drops: the daemon comes back with the same tunnel and secret.
    drop(site);
    let (stream, _) = relay.accept().unwrap();
    let mut again = tungstenite::accept(stream).unwrap();
    let register = read_json(&mut again);
    assert_eq!((register["tunnel"].as_str(), register["secret"].as_str()), (Some(tunnel.as_str()), Some(secret.as_str())));

    // Closed by the tool: gone from tunnels.json, the relay let go.
    let (status, closed) = daemon.tunnel_op("dashboard_tunnel_close", &root, &json!({}));
    assert_eq!((status, closed["closed"].as_bool()), (200, Some(true)));
    assert!(!tunnels::load(data.path()).contains_key(&project));
    wait_for("the relay to be let go", || matches!(again.read(), Err(_) | Ok(tungstenite::Message::Close(_))));
}

/// The site's relay for real (CON-215 D, journal#1865), against a site-server of
/// codefather-labs/harness-multitool.dev run on this machine:
/// `MT_SITE=127.0.0.1:<port> cargo test -p harness-daemon --test tunnels through_the_sites_relay`,
/// the site started with `SITE_URL=http://127.0.0.1:<port>` and its pages built from this checkout;
/// or the deployed site, `MT_SITE=https://harness-multitool.dev`, when this checkout's page is pushed.
/// The site serves the page this daemon would, with the same CSP, and relays the sockets that the
/// daemon's launch-data check opens. With MT_SITE_HOLD=<seconds> and MT_SITE_URL=<file>, the
/// tunnel stays up, its page address and launch data written there for a browser.
#[test]
fn through_the_sites_relay() {
    let Ok(site) = std::env::var("MT_SITE") else { return };
    let (http, ws_scheme, site) = match site.strip_prefix("https://") {
        Some(host) => ("https", "wss", host.trim_end_matches('/').to_string()),
        None => ("http", "ws", site),
    };
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().to_string_lossy().into_owned();
    unsafe { std::env::set_var("MULTITOOL_RELAY_URL", format!("{ws_scheme}://{site}/relay")) };
    let daemon = Daemon::start(data.path(), 0).unwrap();
    daemon.start_telegram(Config { base_url: "http://127.0.0.1:1".into(), token: Secret::new(TOKEN), allowed_users: vec![42], chat: None, poll_timeout_s: 0, transcriber: None, terminal: None, local_server: None, shared: None });
    let client = client::Client::find(data.path()).unwrap();
    client.request("POST", "/memory", "", &json!({"root": root, "owner": "t", "call": {"op": "journal_add", "entry": {"body": "through the relay", "category": "finding", "tags": ["t"], "flags": [], "salience": null, "feature": null}}}).to_string()).unwrap();
    let (status, opened) = daemon.tunnel_op("dashboard_tunnel_open", &root, &json!({"kind": "site"}));
    assert_eq!(status, 200, "{opened}");
    let url = opened["url"].as_str().unwrap().to_string();
    let path = url.split_once(&site).expect("the site's URL").1.to_string();
    assert!(path.starts_with("/d/") && path.ends_with('/'), "{url}");

    // The page: byte for byte the daemon's own public page, with the same CSP.
    let mut response = ureq::get(format!("{http}://{site}{path}")).call().unwrap();
    let csp_given = response.headers().get("content-security-policy").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    let body = response.body_mut().read_to_string().unwrap();
    let (page, csp) = public_page();
    assert!(body == page.as_str(), "the site's page is the daemon's");
    assert_eq!(&csp_given, csp);

    // A socket with the owner's launch data: the project's feed, through the site.
    let (mut ws, _) = tungstenite::connect(format!("{ws_scheme}://{site}{path}ws?{}", launch(42))).unwrap();
    let hello = read_json_any(&mut ws);
    assert_eq!(hello["t"], "hello", "{hello}");
    let state = read_json_any(&mut ws);
    assert!(state["t"] == "state" && state.to_string().contains("through the relay"), "{state}");
    let (mut games, _) = tungstenite::connect(format!("{ws_scheme}://{site}{path}games/ws?{}", launch(42))).unwrap();
    assert_eq!(read_json_any(&mut games)["type"], "hello");
    // Someone else's: closed with the daemon's 401.
    let (mut other, _) = tungstenite::connect(format!("{ws_scheme}://{site}{path}ws?{}", launch(7))).unwrap();
    let closed = loop {
        match other.read() {
            Ok(tungstenite::Message::Close(c)) => break c.map(|c| u16::from(c.code)),
            Ok(_) => continue,
            Err(e) => panic!("{e}"),
        }
    };
    assert_eq!(closed, Some(4401));

    // MT_SITE_QUIET=<seconds>: the feed stays open through that much silence (Cloudflare ends a
    // socket silent for 100 s; the relay pings it), then still carries a change.
    if let Ok(quiet) = std::env::var("MT_SITE_QUIET") {
        std::thread::sleep(Duration::from_secs(quiet.parse().unwrap()));
        client.request("POST", "/memory", "", &json!({"root": root, "owner": "t", "call": {"op": "journal_add", "entry": {"body": "after the silence", "category": "finding", "tags": ["t"], "flags": [], "salience": null, "feature": null}}}).to_string()).unwrap();
        let delta = loop {
            let m = read_json_any(&mut ws);
            if m["t"] == "delta" {
                break m;
            }
        };
        assert!(delta.to_string().contains("after the silence"), "{delta}");
    }
    if let (Ok(hold), Ok(out)) = (std::env::var("MT_SITE_HOLD"), std::env::var("MT_SITE_URL")) {
        let init = launch(42);
        let init = webapp::url_decode(init.trim_start_matches("init="));
        std::fs::write(&out, format!("{url}\n{init}\n")).unwrap();
        std::thread::sleep(Duration::from_secs(hold.parse().unwrap()));
    }
    daemon.tunnel_op("dashboard_tunnel_close", &root, &json!({}));
}

fn read_json_any(ws: &mut tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>) -> Value {
    loop {
        match ws.read().unwrap() {
            tungstenite::Message::Text(t) => return serde_json::from_str(t.as_str()).unwrap(),
            _ => continue,
        }
    }
}
