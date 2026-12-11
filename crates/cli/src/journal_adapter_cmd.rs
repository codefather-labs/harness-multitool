//! `multitool journal adapter` and `multitool journal migrate` (CON-231, IF-28).
//!
//! A journal storage adapter is a compiled Rust binary in `~/.harness/journal-adapters/<name>/`
//! (`$MULTITOOL_HOME/journal-adapters/<name>/`) built against `<data_dir>/sdk/harness-journal`.
//! `new` scaffolds a `custom`, `postgres`, or `neo4j` project; `build` compiles it with
//! `cargo build --release`; `list` prints installed adapters and their SHA-256 trust standing;
//! `migrate` transfers the active project's full journal, mind maps, flowcharts and cross-map
//! links onto the target backend and updates `.harness/journal.toml`.

use anyhow::{Context, Result, anyhow, bail};
use std::path::{Path, PathBuf};

use harness_daemon::journal_adapters::{
    self, AdapterTrust, PASSWORD_ENV, ProjectJournalConfig, adapters_dir, found_adapters,
};
use harness_daemon::project_callbacks::Standing;

const SDK_LIB: &str = include_str!("../../journal-sdk/src/lib.rs");

const CUSTOM_CARGO: &str = include_str!("../../journal-sdk/template/Cargo.toml");
const CUSTOM_MAIN: &str = include_str!("../../journal-sdk/template/main.rs");
const CUSTOM_CONFIG: &str = include_str!("../../journal-sdk/template/config.toml");

const POSTGRES_CARGO: &str = include_str!("../../journal-sdk/template/postgres_Cargo.toml");
const POSTGRES_MAIN: &str = include_str!("../../journal-sdk/template/postgres_main.rs");
const POSTGRES_CONFIG: &str = include_str!("../../journal-sdk/template/postgres_config.toml");

const NEO4J_CARGO: &str = include_str!("../../journal-sdk/template/neo4j_Cargo.toml");
const NEO4J_MAIN: &str = include_str!("../../journal-sdk/template/neo4j_main.rs");
const NEO4J_CONFIG: &str = include_str!("../../journal-sdk/template/neo4j_config.toml");

fn sdk_manifest() -> String {
    format!(
        "[package]\nname = \"harness-journal\"\nversion = \"{}\"\nedition = \"2024\"\ndescription = \"The contract and domain engine of a multitool journal storage adapter (CON-231, IF-28).\"\n\n[dependencies]\nserde = {{ version = \"1\", features = [\"derive\"] }}\nserde_json = \"1\"\nsha2 = \"0.10\"\n\n[workspace]\n",
        env!("CARGO_PKG_VERSION")
    )
}

/// Materializes `<data_dir>/sdk/harness-journal` when missing or from another build.
pub fn ensure_sdk(data: &Path) -> Result<PathBuf> {
    let dir = data.join("sdk").join("harness-journal");
    std::fs::create_dir_all(dir.join("src")).with_context(|| format!("making {}", dir.display()))?;
    for (path, text) in [
        (dir.join("Cargo.toml"), sdk_manifest()),
        (dir.join("src/lib.rs"), SDK_LIB.to_string()),
    ] {
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
        }
    }
    Ok(dir)
}

fn check_name(name: &str) -> Result<()> {
    if name == "sqlite" {
        bail!("`sqlite` is the built-in default storage adapter and needs no project folder");
    }
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && name.starts_with(|c: char| c.is_ascii_lowercase());
    if !ok {
        bail!(
            "a journal adapter's name is lowercase letters, digits, - and _, starting with a letter: {name:?}"
        );
    }
    Ok(())
}

fn toml_text(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

fn fill(template: &str, name: &str, sdk: &Path) -> String {
    template
        .replace("{{name}}", name)
        .replace("{{sdk}}", &toml_text(&sdk.to_string_lossy()))
}

fn select_templates<'a>(name: &str, template: Option<&str>) -> Result<(&'a str, &'a str, &'a str, &'static str)> {
    let chosen = match template.map(str::trim).filter(|s| !s.is_empty()) {
        Some(t) => t,
        None if name == "postgres" => "postgres",
        None if name == "neo4j" => "neo4j",
        None => "custom",
    };
    match chosen {
        "custom" => Ok((CUSTOM_CARGO, CUSTOM_MAIN, CUSTOM_CONFIG, "custom")),
        "postgres" => Ok((POSTGRES_CARGO, POSTGRES_MAIN, POSTGRES_CONFIG, "postgres")),
        "neo4j" => Ok((NEO4J_CARGO, NEO4J_MAIN, NEO4J_CONFIG, "neo4j")),
        other => bail!("unknown adapter template {other:?}: choose `custom`, `postgres`, or `neo4j`"),
    }
}

/// Scaffolds `<home>/journal-adapters/<name>/` from the chosen template (`custom`, `postgres`, `neo4j`).
pub fn new(data: &Path, name: &str, template: Option<&str>) -> Result<PathBuf> {
    check_name(name)?;
    let (cargo_t, main_t, config_t, _) = select_templates(name, template)?;
    let dir = adapters_dir(data).join(name);
    if dir.exists() {
        bail!("{} exists already", dir.display());
    }
    let sdk = ensure_sdk(data)?;
    std::fs::create_dir_all(dir.join("src")).with_context(|| format!("making {}", dir.display()))?;
    std::fs::write(dir.join("Cargo.toml"), fill(cargo_t, name, &sdk))?;
    std::fs::write(dir.join("src/main.rs"), fill(main_t, name, &sdk))?;
    std::fs::write(dir.join("config.toml"), fill(config_t, name, &sdk))?;
    std::fs::write(dir.join(".gitignore"), "/target\n")?;
    Ok(dir)
}

/// Runs `cargo build --release` in `<home>/journal-adapters/<name>/`.
pub fn build(data: &Path, name: &str) -> Result<PathBuf> {
    check_name(name)?;
    let dir = adapters_dir(data).join(name);
    if !dir.join("Cargo.toml").is_file() {
        bail!(
            "{} has no Cargo.toml: create it with `multitool journal adapter new {name}`",
            dir.display()
        );
    }
    ensure_sdk(data)?;
    let status = std::process::Command::new("cargo")
        .args(["build", "--release", "--target-dir", "target"])
        .current_dir(&dir)
        .status()
        .context("running cargo: is the Rust toolchain installed?")?;
    if !status.success() {
        bail!("cargo build failed in {}", dir.display());
    }
    let bin = if cfg!(windows) {
        dir.join("target").join("release").join(format!("{name}.exe"))
    } else {
        dir.join("target").join("release").join(name)
    };
    Ok(bin)
}

/// Prints the project's active adapter and every discovered adapter in `~/.harness/journal-adapters`.
pub fn list(data: &Path, root: &str) -> Result<()> {
    let view = if let Some(client) = harness_daemon::client::Client::find(data) {
        client
            .journal_adapters_view(root)
            .unwrap_or_else(|_| journal_adapters::view_for_project(data, root))
    } else {
        journal_adapters::view_for_project(data, root)
    };
    let active = view["active_adapter"].as_str().unwrap_or("sqlite");
    let configured = view["configured_adapter"].as_str().unwrap_or("sqlite");
    if let Some(ov) = view["env_override"].as_str() {
        println!("active      {active} (from MULTITOOL_JOURNAL_ADAPTER={ov}; .harness/journal.toml has {configured})");
    } else {
        println!("active      {active}");
    }
    if let Some(err) = view["config_error"].as_str() {
        println!("warning     {err}");
    }
    println!(
        "  {:<16} {:<10} {:<12} built-in zero-setup SQLite store",
        "sqlite",
        "built-in",
        if active == "sqlite" { "active" } else { "ready" }
    );
    let trust = AdapterTrust::load(&data.join("daemon"));
    let list = found_adapters(data);
    for f in &list {
        let standing = match (&f.problem, trust.standing(f)) {
            (Some(_), _) => "not-ready",
            (None, Standing::Approved) if active == f.name => "active",
            (None, Standing::Approved) => "approved",
            (None, Standing::Changed) => "changed",
            (None, Standing::Unapproved) => "unapproved",
        };
        let detail = f.problem.as_deref().unwrap_or(&f.description);
        println!("  {:<16} {:<10} {:<12} {}", f.name, f.template, standing, detail);
    }
    if list.is_empty() {
        println!(
            "  (no external adapters in {}; create one with `multitool journal adapter new postgres --template postgres` or `neo4j --template neo4j`)",
            adapters_dir(data).display()
        );
    }
    Ok(())
}

/// Transfers all journal entries, flags, links, proofs, mind maps, flowcharts and cross-map links
/// from the currently active backend into `to`, then updates `.harness/journal.toml`.
pub fn migrate(
    data: &Path,
    root: &str,
    to: &str,
    url: Option<&str>,
    database: Option<&str>,
    user: Option<&str>,
    aside: bool,
) -> Result<()> {
    let to = to.trim();
    if to != "sqlite" {
        check_name(to)?;
    }
    let existing = journal_adapters::read_project_config(root).unwrap_or_default();
    let cfg = if to == "sqlite" {
        ProjectJournalConfig {
            adapter: "sqlite".into(),
            url: None,
            database: None,
            user: None,
            dsn_env: None,
            password_env: None,
            extra: Default::default(),
        }
    } else {
        ProjectJournalConfig {
            adapter: to.to_string(),
            url: url
                .map(str::to_string)
                .or_else(|| (existing.adapter == to).then(|| existing.url.clone()).flatten()),
            database: database
                .map(str::to_string)
                .or_else(|| (existing.adapter == to).then(|| existing.database.clone()).flatten()),
            user: user
                .map(str::to_string)
                .or_else(|| (existing.adapter == to).then(|| existing.user.clone()).flatten()),
            dsn_env: existing.dsn_env,
            password_env: existing.password_env,
            extra: existing.extra,
        }
    };
    let env_pw = std::env::var(PASSWORD_ENV).ok().filter(|s| !s.is_empty());

    let report = if let Some(client) = harness_daemon::client::Client::find(data) {
        client
            .journal_migrate(
                root,
                &cfg.adapter,
                cfg.url.as_deref().unwrap_or(""),
                cfg.database.as_deref().unwrap_or(""),
                cfg.user.as_deref().unwrap_or(""),
                env_pw.as_deref().unwrap_or(""),
                aside,
            )
            .map_err(|e| anyhow!(e))?
    } else {
        journal_adapters::migrate_project(
            data,
            root,
            journal_adapters::shared_pool(),
            None,
            &cfg,
            env_pw.as_deref(),
            aside,
        )
        .map_err(|e| anyhow!(e))?
    };

    println!(
        "migrated {} → {}: {} new entries, {} updated entries, {} maps (.harness/journal.toml updated; previous store kept intact)",
        report.from_adapter, report.to_adapter, report.new_entries, report.updated_entries, report.maps
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaffolds_custom_postgres_and_neo4j_templates_on_the_journal_sdk() {
        let data = tempfile::tempdir().unwrap();
        assert!(new(data.path(), "sqlite", None).is_err(), "sqlite is built-in");
        assert!(new(data.path(), "Bad Name", None).is_err());

        for (name, tpl, needle) in [
            ("my-store", Some("custom"), "harness_journal::run_backend"),
            ("postgres", Some("postgres"), "PostgresBackend"),
            ("neo4j", Some("neo4j"), "Neo4jBackend"),
        ] {
            let dir = new(data.path(), name, tpl).unwrap();
            let cargo = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
            assert!(cargo.parse::<toml::Table>().is_ok(), "{name} Cargo.toml must be valid TOML");
            let main_rs = std::fs::read_to_string(dir.join("src/main.rs")).unwrap();
            assert!(main_rs.contains(needle), "{name} main.rs should contain {needle}");
            let cfg = std::fs::read_to_string(dir.join("config.toml")).unwrap();
            assert!(cfg.parse::<toml::Table>().is_ok(), "{name} config.toml must be valid TOML");
        }

        let sdk = data.path().join("sdk").join("harness-journal");
        assert_eq!(std::fs::read_to_string(sdk.join("src/lib.rs")).unwrap(), SDK_LIB);
        assert!(new(data.path(), "postgres", Some("postgres")).is_err(), "never overwrite");
    }
}
