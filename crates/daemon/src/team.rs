//! A shared daemon's projects and its members' worktrees (CON-225 T3, ADR 0032).
//!
//! A remote window names its project by its repository's remote, not by a path on its own machine.
//! `<data dir>/daemon/team.toml` maps each remote to the server's checkout of it:
//!
//! ```toml
//! [projects]
//! "github.com/acme/app" = "/srv/app"
//! ```
//!
//! Each member works in a git worktree of that checkout of their own, on a branch of their own
//! (`<checkout>/.harness/worktrees/<member>`, `team/<member>`), so their agents' edits never collide;
//! the journal is keyed by the remote (CON-197), so it is one for all of them.

use std::path::{Path, PathBuf};

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("daemon").join("team.toml")
}

/// A remote as one key, whatever form it is written in: `git@host:org/repo.git`,
/// `https://host/org/repo`, `ssh://git@host/org/repo.git` all become `host/org/repo`.
pub fn normalize_remote(url: &str) -> String {
    let mut s = url.trim().trim_end_matches('/').to_string();
    if let Some((_, rest)) = s.split_once("://") {
        s = rest.to_string();
        if let Some((_, after)) = s.split_once('@') {
            s = after.to_string();
        }
    } else if let Some((user_host, rest)) = s.split_once(':')
        && !rest.starts_with("//")
    {
        let host = user_host.rsplit_once('@').map_or(user_host, |(_, h)| h);
        s = format!("{host}/{rest}");
    }
    let s = s.trim_end_matches(".git");
    let (host, rest) = s.split_once('/').unwrap_or((s, ""));
    // A port of an ssh form is no part of which repository it is.
    let host = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
    if rest.is_empty() { host } else { format!("{host}/{rest}") }
}

/// The projects this daemon serves to its members: remote → the server's checkout.
pub fn projects(data_dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(text) = std::fs::read_to_string(path(data_dir)) else { return Vec::new() };
    let Ok(table) = text.parse::<toml::Table>() else { return Vec::new() };
    let Some(projects) = table.get("projects").and_then(|p| p.as_table()) else { return Vec::new() };
    projects.iter().filter_map(|(remote, checkout)| Some((normalize_remote(remote), PathBuf::from(checkout.as_str()?)))).collect()
}

/// Maps a remote to a checkout, keeping the rest of the file.
pub fn add_project(data_dir: &Path, remote: &str, checkout: &Path) -> Result<(), String> {
    let file = path(data_dir);
    let mut table: toml::Table = std::fs::read_to_string(&file).ok().and_then(|t| t.parse().ok()).unwrap_or_default();
    let projects = table.entry("projects").or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let Some(projects) = projects.as_table_mut() else { return Err(format!("{}: [projects] is not a table", file.display())) };
    projects.insert(normalize_remote(remote), toml::Value::String(checkout.to_string_lossy().into_owned()));
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&file, toml::to_string(&table).map_err(|e| e.to_string())?).map_err(|e| format!("writing {}: {e}", file.display()))
}

/// Where a served project's context lives on the shared daemon (CON-225 as amended,
/// journal#2254): a git folder of its own whose origin is the remote, so its journal, maps and
/// dashboard are the remote's, with no checkout of the code. Made once.
pub fn context_dir(data_dir: &Path, remote: &str) -> Result<PathBuf, String> {
    let key = normalize_remote(remote);
    let safe: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '.' { c } else { '_' }).collect();
    let dir = data_dir.join("team").join(safe);
    if !dir.join(".git").exists() {
        std::fs::create_dir_all(&dir).map_err(|e| format!("making {}: {e}", dir.display()))?;
        git(&dir, &["init", "-q"])?;
        git(&dir, &["remote", "add", "origin", remote])?;
    }
    Ok(dir)
}

pub fn checkout_for(data_dir: &Path, remote: &str) -> Option<PathBuf> {
    let key = normalize_remote(remote);
    projects(data_dir).into_iter().find(|(r, _)| *r == key).map(|(_, c)| c)
}

/// The team feed's kinds (CON-225 T4): what a member's session does that every colleague's agent
/// should know.
pub const FEED_KINDS: [&str; 3] = ["plan_approved", "spec", "done"];

/// How a kind of the team feed reaches the other agents: `wake` (an inbound at their turn's end,
/// which starts a turn), `wait` (told with their next message), or `off`. From `[feed]` in
/// team.toml; by default a plan approved and a specification wake, a todo closed waits.
pub fn feed_policy(data_dir: &Path, kind: &str) -> &'static str {
    let set = std::fs::read_to_string(path(data_dir)).ok().and_then(|t| t.parse::<toml::Table>().ok()).and_then(|t| t.get("feed")?.get(kind)?.as_str().map(str::to_string));
    match set.as_deref() {
        Some("wake") => "wake",
        Some("wait") => "wait",
        Some("off") => "off",
        _ if kind == "done" => "wait",
        _ => "wake",
    }
}

pub fn set_feed_policy(data_dir: &Path, kind: &str, how: &str) -> Result<(), String> {
    if !FEED_KINDS.contains(&kind) {
        return Err(format!("{kind}: the team feed's kinds are {}", FEED_KINDS.join(", ")));
    }
    if !matches!(how, "wake" | "wait" | "off") {
        return Err(format!("{how}: wake, wait or off"));
    }
    let file = path(data_dir);
    let mut table: toml::Table = std::fs::read_to_string(&file).ok().and_then(|t| t.parse().ok()).unwrap_or_default();
    let feed = table.entry("feed").or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let Some(feed) = feed.as_table_mut() else { return Err(format!("{}: [feed] is not a table", file.display())) };
    feed.insert(kind.to_string(), toml::Value::String(how.to_string()));
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&file, toml::to_string(&table).map_err(|e| e.to_string())?).map_err(|e| format!("writing {}: {e}", file.display()))
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().map_err(|e| format!("git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// The member's worktree of `checkout`, made on first use on the branch `team/<member>`, which is
/// made from the checkout's HEAD when it does not exist yet. The worktrees' folder is kept out of the
/// checkout's own status (.git/info/exclude).
pub fn worktree(checkout: &Path, member: &str) -> Result<PathBuf, String> {
    if !crate::members::valid_name(member) {
        return Err(format!("{member} is not a member's name"));
    }
    let dir = checkout.join(".harness").join("worktrees").join(member);
    if dir.join(".git").exists() {
        return Ok(dir);
    }
    let git_dir = PathBuf::from(git(checkout, &["rev-parse", "--absolute-git-dir"])?);
    let exclude = git_dir.join("info").join("exclude");
    let kept = std::fs::read_to_string(&exclude).unwrap_or_default();
    if !kept.lines().any(|l| l.trim() == "/.harness/worktrees/") {
        let _ = std::fs::create_dir_all(git_dir.join("info"));
        let _ = std::fs::write(&exclude, format!("{kept}{}/.harness/worktrees/\n", if kept.is_empty() || kept.ends_with('\n') { "" } else { "\n" }));
    }
    let branch = format!("team/{member}");
    let path = dir.to_string_lossy().into_owned();
    if git(checkout, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_ok() {
        git(checkout, &["worktree", "add", &path, &branch])?;
    } else {
        git(checkout, &["worktree", "add", "-b", &branch, &path])?;
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_of_a_remote_is_one_key() {
        for url in ["git@github.com:Acme/app.git", "https://github.com/Acme/app", "https://github.com/Acme/app.git/", "ssh://git@github.com/Acme/app.git", "ssh://git@GitHub.com:22/Acme/app"] {
            assert_eq!(normalize_remote(url), "github.com/Acme/app", "{url}");
        }
        assert_ne!(normalize_remote("git@github.com:acme/other.git"), normalize_remote("git@github.com:acme/app.git"));
    }

    #[test]
    fn a_member_gets_a_worktree_of_their_own_on_their_own_branch() {
        let dir = tempfile::tempdir().unwrap();
        let checkout = dir.path().join("app");
        std::fs::create_dir_all(&checkout).unwrap();
        let run = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&checkout).args(args).status().unwrap().success(), "{args:?}");
        run(&["init", "-q", "-b", "main"]);
        run(&["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-q", "--allow-empty", "-m", "first"]);
        let alice = worktree(&checkout, "alice").unwrap();
        let bob = worktree(&checkout, "bob").unwrap();
        assert_ne!(alice, bob);
        assert_eq!(git(&alice, &["branch", "--show-current"]).unwrap(), "team/alice");
        assert_eq!(git(&bob, &["branch", "--show-current"]).unwrap(), "team/bob");
        std::fs::write(alice.join("a.txt"), "alice's").unwrap();
        assert!(!bob.join("a.txt").exists(), "a file of alice's worktree is not in bob's");
        assert_eq!(worktree(&checkout, "alice").unwrap(), alice, "made once");
        assert!(git(&checkout, &["status", "--porcelain"]).unwrap().is_empty(), "the worktrees stay out of the checkout's status");
        assert!(worktree(&checkout, "../evil").is_err());
        // The map of projects.
        let data = dir.path().join("data");
        add_project(&data, "git@github.com:acme/app.git", &checkout).unwrap();
        assert_eq!(checkout_for(&data, "https://github.com/acme/app"), Some(checkout.clone()));
        assert_eq!(checkout_for(&data, "https://github.com/acme/other"), None);
    }
}
