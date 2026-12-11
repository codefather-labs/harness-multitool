fn main() -> std::process::ExitCode {
    harness_journal::run_backend(harness_journal::JsonFileBackend::new("store.json"))
}
