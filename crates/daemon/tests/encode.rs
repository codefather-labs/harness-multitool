//! CON-210: the dashboard's recordings are encoded by the daemon's ffmpeg into a GIF or an MP4;
//! without ffmpeg the daemon says so, and without the token nothing is done. Skipped when this
//! machine has no ffmpeg to make the test's recording with.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::Duration;

use harness_daemon::*;
use serde_json::json;

fn post(port: u16, path: &str, body: &[u8]) -> (String, Vec<u8>) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    write!(s, "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: video/webm\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
    s.write_all(body).unwrap();
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    (String::from_utf8_lossy(&raw[..split]).into_owned(), raw[split + 4..].to_vec())
}

fn ffmpeg_here() -> bool {
    std::process::Command::new("ffmpeg").arg("-version").output().is_ok_and(|o| o.status.success())
}

#[test]
fn a_recording_is_encoded_into_a_gif_or_an_mp4() {
    if !ffmpeg_here() {
        eprintln!("skipped: no ffmpeg here");
        return;
    }
    let work = tempfile::tempdir().unwrap();
    let webm = work.path().join("rec.webm");
    let made = std::process::Command::new("ffmpeg")
        .args(["-loglevel", "error", "-f", "lavfi", "-i", "testsrc=duration=1:size=160x90:rate=15", "-c:v", "libvpx"])
        .arg(&webm)
        .status()
        .unwrap();
    assert!(made.success());
    let recording = std::fs::read(&webm).unwrap();

    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().to_string_lossy().into_owned();
    let daemon = Daemon::start(data.path(), 0).unwrap();
    // A journal call makes the project known to the daemon.
    let client = client::Client::find(data.path()).unwrap();
    client.request("POST", "/memory", "", &json!({"root": root, "owner": "t", "call": {"op": "journal_add", "entry": {"body": "x", "category": "finding", "tags": ["t"], "flags": [], "salience": null, "feature": null}}}).to_string()).unwrap();
    let place = harness_memory_journal::project::place(data.path(), Path::new(&root), None);
    let base = format!("/dashboard/project/{}/encode", project_dash::project_id(&place.key));
    let token = daemon.admin_token();

    let (head, gif) = post(daemon.port(), &format!("{base}?to=gif&token={token}"), &recording);
    assert!(head.starts_with("HTTP/1.1 200") && head.to_lowercase().contains("image/gif"), "{head}");
    assert!(gif.starts_with(b"GIF89a"), "a GIF");
    assert!(gif.windows(11).any(|w| w == b"NETSCAPE2.0"), "it loops");

    let (head, mp4) = post(daemon.port(), &format!("{base}?to=mp4&token={token}"), &recording);
    assert!(head.starts_with("HTTP/1.1 200") && head.to_lowercase().contains("video/mp4"), "{head}");
    assert_eq!(&mp4[4..8], b"ftyp", "an MP4");

    let (head, _) = post(daemon.port(), &format!("{base}?to=gif&token=wrong"), &recording);
    assert!(head.starts_with("HTTP/1.1 401"), "{head}");

    // No ffmpeg: said, not failed silently. (This test's own process: no other test reads it.)
    unsafe { std::env::set_var("MULTITOOL_FFMPEG", work.path().join("no-such-ffmpeg")) };
    let (head, body) = post(daemon.port(), &format!("{base}?to=gif&token={token}"), &recording);
    unsafe { std::env::remove_var("MULTITOOL_FFMPEG") };
    assert!(head.starts_with("HTTP/1.1 501"), "{head}");
    assert!(String::from_utf8_lossy(&body).contains("ffmpeg is not installed"));
}
