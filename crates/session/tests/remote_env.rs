//! A window on a shared daemon sends it no environment (CON-225, journal#2180): a developer's keys
//! and paths never leave their machine.

#[test]
fn a_window_on_a_shared_daemon_sends_no_environment() {
    // SAFETY: set before anything of this test binary reads them; it has this one test.
    unsafe {
        std::env::set_var("MULTITOOL_DAEMON_URL", "http://127.0.0.1:9");
        std::env::set_var("MULTITOOL_DAEMON_TOKEN", "mt_test");
    }
    let mut env = std::collections::BTreeMap::new();
    env.insert("ANTHROPIC_API_KEY".to_string(), "sk-ant-secret".to_string());
    env.insert("HOME".to_string(), "/home/someone".to_string());
    let sent = harness_session::remote::window_environment(env);
    assert!(sent.is_null(), "nothing of the window's environment goes to a shared daemon: {sent}");
}
