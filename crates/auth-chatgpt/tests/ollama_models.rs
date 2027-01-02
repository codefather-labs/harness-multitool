//! CON-190 point 12 (journal#2325, todo journal#2327): the Ollama model list from a server that
//! wants a key, as Ollama Cloud or a proxy does: refused without it, said so; listed with it.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

/// A server that answers /api/tags and /api/show only with `Authorization: Bearer secret`.
fn server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut first, mut authorized, mut length) = (String::new(), false, 0usize);
            reader.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                authorized |= lower.trim_end() == "authorization: bearer secret";
                if let Some(n) = lower.strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0u8; length];
            std::io::Read::read_exact(&mut reader, &mut body).unwrap();
            let (status, answer) = match (authorized, first.contains("/api/tags")) {
                (false, _) => ("401 Unauthorized", r#"{"error":"unauthorized"}"#.to_string()),
                (true, true) => ("200 OK", r#"{"models":[{"name":"gemma4:31b","details":{"parameter_size":"31B"}}]}"#.to_string()),
                (true, false) => ("200 OK", r#"{"capabilities":["completion","tools"],"model_info":{"gemma4.context_length":131072}}"#.to_string()),
            };
            let mut out = stream;
            let _ = write!(out, "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
        }
    });
    url
}

#[test]
fn a_server_that_wants_a_key_lists_its_models_only_with_it() {
    let url = server();
    let refused = harness_auth_chatgpt::list_ollama_models(&url, 65_536, "").unwrap_err();
    assert!(refused.contains("wants a key, or this one is wrong (401") && refused.contains("OLLAMA_API_KEY"), "{refused}");
    let wrong = harness_auth_chatgpt::list_ollama_models(&url, 65_536, "nope").unwrap_err();
    assert!(wrong.contains("401"), "{wrong}");
    let listed = harness_auth_chatgpt::list_ollama_models(&format!("{url}/api"), 65_536, "secret").unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].id.as_str(), listed[0].context), ("gemma4:31b", Some(131_072)), "{listed:?}");
    assert!(listed[0].capabilities.iter().any(|c| c == "tools"), "/api/show was asked with the key: {listed:?}");
}

#[test]
fn a_remote_server_that_does_not_answer_is_not_told_to_run_ollama_serve() {
    // A port nothing listens on, on an address that is not this machine's loopback name: 192.0.2.1
    // is TEST-NET-1 (RFC 5737), never routed.
    let e = harness_auth_chatgpt::list_ollama_models("http://192.0.2.1:11434", 65_536, "").unwrap_err();
    assert!(e.starts_with("Ollama at http://192.0.2.1:11434 is not reachable") && !e.contains("not running"), "{e}");
}
