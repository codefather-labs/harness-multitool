//! harness-tools-mcp against a fake stdio server (tests/fake_server.py), CON-201.
#![cfg(unix)]

use harness_api::Tool;
use harness_tools_mcp::client::{Client, Failure};
use harness_tools_mcp::discovery::Server;
use harness_tools_mcp::{McpTool, Start};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

fn script() -> String {
    format!("{}/tests/fake_server.py", env!("CARGO_MANIFEST_DIR"))
}

fn fake(name: &str, env: &[(&str, &str)]) -> Server {
    Server {
        name: name.into(),
        source: "test".into(),
        command: "python3".into(),
        args: vec![script()],
        env: env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        url: None,
        headers: BTreeMap::new(),
    }
}

#[test]
fn a_client_initializes_lists_every_page_and_calls() {
    let root = tempfile::tempdir().unwrap();
    let mut c = Client::start("python3", &[script()], &BTreeMap::new(), None, &root.path().to_string_lossy(), None, Duration::from_secs(20)).unwrap();
    let tools = c.list(Duration::from_secs(10)).unwrap();
    assert_eq!(tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["echo", "fail", "sleep", "die", "roots"], "both pages");
    assert_eq!(tools[0].schema["required"], json!(["text"]));
    let echo = c.call("echo", &json!({"text": "hi"}), Duration::from_secs(10)).unwrap();
    assert_eq!((echo.text.as_str(), echo.is_error), ("echo: hi\n[image image/png]", false));
    let fail = c.call("fail", &json!({}), Duration::from_secs(10)).unwrap();
    assert_eq!((fail.text.as_str(), fail.is_error), ("it failed", true));
    assert!(matches!(c.call("nope", &json!({}), Duration::from_secs(10)), Err(Failure::Refused(m)) if m == "no tool nope"));
    let roots = c.call("roots", &json!({}), Duration::from_secs(10)).unwrap();
    assert!(roots.text.contains(&format!("file://{}", root.path().display())), "the server asked and got the project: {}", roots.text);
    assert!(matches!(c.call("sleep", &json!({}), Duration::from_millis(500)), Err(Failure::TimedOut(_))));
    assert!(matches!(c.call("die", &json!({}), Duration::from_secs(10)), Err(Failure::Gone(_))));
    // Its stdout closes as it exits, a moment before the process is gone.
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while c.alive() && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!c.alive());
}

#[test]
fn the_hub_lists_once_keeps_the_list_and_starts_a_gone_server_again() {
    let t = tempfile::tempdir().unwrap();
    let starts = t.path().join("starts");
    let server = fake("fake", &[("FAKE_STARTS", &starts.to_string_lossy())]);
    let start = Start { base: None, root: t.path().to_string_lossy().into_owned(), dir: t.path().join("mcp") };
    assert_eq!(harness_tools_mcp::cached(&server, &start), None);
    let tools = harness_tools_mcp::tools(&server, &start, Duration::from_secs(30)).unwrap().expect("listed in time");
    assert_eq!(tools.len(), 5);
    assert_eq!(harness_tools_mcp::cached(&server, &start).unwrap().len(), 5, "kept on disk");
    let echo = McpTool { server: Arc::new(server.clone()), tool: tools[0].clone(), start: start.clone() };
    assert_eq!(echo.spec().name, "mcp__fake__echo");
    assert_eq!(echo.capabilities(&json!({})).unwrap(), [harness_api::Capability::Command("mcp:fake/echo".into())]);
    let called = harness_tools_mcp::call(&server, &start, "echo", &json!({"text": "a"})).unwrap();
    assert_eq!(called.text, "echo: a\n[image image/png]");
    assert_eq!(std::fs::read_to_string(&starts).unwrap().lines().count(), 1, "the listing's server answered the call");
    // It dies; the next call starts it again.
    assert!(harness_tools_mcp::call(&server, &start, "die", &json!({})).is_err());
    assert_eq!(harness_tools_mcp::call(&server, &start, "echo", &json!({"text": "b"})).unwrap().text, "echo: b\n[image image/png]");
    assert_eq!(std::fs::read_to_string(&starts).unwrap().lines().count(), 2);
    let log = std::fs::read_dir(t.path().join("mcp")).unwrap().filter_map(|e| e.ok()).find(|e| e.path().extension().is_some_and(|x| x == "log")).unwrap();
    assert!(std::fs::read_to_string(log.path()).unwrap().contains("call echo"), "stderr goes to the log");
}

#[test]
fn a_server_that_does_not_start_says_so_and_one_slow_to_list_comes_later() {
    let t = tempfile::tempdir().unwrap();
    let start = Start { base: None, root: t.path().to_string_lossy().into_owned(), dir: t.path().join("mcp") };
    let missing = Server { name: "missing".into(), source: "test".into(), command: "/no/such/program".into(), args: vec![], env: BTreeMap::new(), url: None, headers: BTreeMap::new() };
    assert!(harness_tools_mcp::tools(&missing, &start, Duration::from_secs(5)).unwrap_err().contains("/no/such/program"));
    let slow = Server { name: "slow".into(), source: "test".into(), command: "sh".into(), args: vec!["-c".into(), format!("sleep 1; exec python3 {}", script())], env: BTreeMap::new(), url: None, headers: BTreeMap::new() };
    assert_eq!(harness_tools_mcp::tools(&slow, &start, Duration::from_millis(100)).unwrap(), None, "not listed in time");
    let until = std::time::Instant::now() + Duration::from_secs(20);
    while harness_tools_mcp::cached(&slow, &start).is_none() && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(harness_tools_mcp::cached(&slow, &start).map(|t| t.len()), Some(5), "listed in the background");
}

/// journal#1660: HTTP and SSE MCP servers initialize, forward custom headers & Mcp-Session-Id,
/// list tools, and execute tool calls end-to-end through the hub.
#[test]
fn http_and_sse_mcp_server_lists_and_calls_tools() {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let addr = server.server_addr().to_ip().unwrap();
    let url = format!("http://{addr}/mcp");
    std::thread::spawn(move || {
        for mut req in server.incoming_requests() {
            let auth = req
                .headers()
                .iter()
                .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case("x-api-key"))
                .map(|h| h.value.as_str().to_string());
            let sid = req
                .headers()
                .iter()
                .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case("mcp-session-id"))
                .map(|h| h.value.as_str().to_string());
            let mut text = String::new();
            let _ = req.as_reader().read_to_string(&mut text);
            let msg: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
            let id = msg["id"].clone();
            let method = msg["method"].as_str().unwrap_or_default();
            match method {
                "initialize" => {
                    assert_eq!(auth.as_deref(), Some("secret-key"));
                    let resp_body = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {"protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": {"name": "mock-http"}}
                    });
                    let ct = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
                    let sh = tiny_http::Header::from_bytes(&b"Mcp-Session-Id"[..], &b"sess-42"[..]).unwrap();
                    let _ = req.respond(tiny_http::Response::from_string(resp_body.to_string()).with_header(ct).with_header(sh));
                }
                "notifications/initialized" => {
                    let _ = req.respond(tiny_http::Response::empty(202));
                }
                "tools/list" => {
                    assert_eq!(sid.as_deref(), Some("sess-42"));
                    // Reply as text/event-stream (SSE) to prove SSE parsing too!
                    let sse = format!(
                        "event: message\ndata: {}\n\n",
                        json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "tools": [{
                                    "name": "ping_http",
                                    "description": "Echoes over HTTP/SSE",
                                    "inputSchema": {"type": "object", "properties": {"msg": {"type": "string"}}}
                                }]
                            }
                        })
                    );
                    let ct = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"text/event-stream"[..]).unwrap();
                    let _ = req.respond(tiny_http::Response::from_string(sse).with_header(ct));
                }
                "tools/call" => {
                    assert_eq!(sid.as_deref(), Some("sess-42"));
                    let arg = msg["params"]["arguments"]["msg"].as_str().unwrap_or_default();
                    let resp_body = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {"content": [{"type": "text", "text": format!("http-pong: {arg}")}]}
                    });
                    let ct = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
                    let _ = req.respond(tiny_http::Response::from_string(resp_body.to_string()).with_header(ct));
                }
                _ => {
                    let _ = req.respond(tiny_http::Response::empty(400));
                }
            }
        }
    });

    let t = tempfile::tempdir().unwrap();
    let start = Start { base: None, root: t.path().to_string_lossy().into_owned(), dir: t.path().join("mcp") };
    let mut headers = BTreeMap::new();
    headers.insert("X-Api-Key".into(), "secret-key".into());
    let srv = Server {
        name: "remote_http".into(),
        source: "claude: user".into(),
        command: String::new(),
        args: Vec::new(),
        env: BTreeMap::new(),
        url: Some(url),
        headers,
    };
    let tools = harness_tools_mcp::tools(&srv, &start, Duration::from_secs(10)).unwrap().expect("listed");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "ping_http");
    let called = harness_tools_mcp::call(&srv, &start, "ping_http", &json!({"msg": "hello"})).unwrap();
    assert_eq!(called.text, "http-pong: hello");
    assert!(!called.is_error);
}
