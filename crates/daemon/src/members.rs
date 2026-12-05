//! The members of a shared daemon (CON-225, ADR 0032): who may connect a window to it from another
//! machine. Kept in `<data dir>/daemon/members.json`, readable only by the user, with each token's
//! SHA-256 only: a token is shown once, when it is made, and never kept.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub name: String,
    /// An admin restarts the daemon and changes its global settings (CON-225 p.3).
    #[serde(default)]
    pub admin: bool,
    /// Hex SHA-256 of the token.
    pub token_sha256: String,
    pub added_ms: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Members {
    #[serde(default)]
    pub members: Vec<Member>,
}

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("daemon").join("members.json")
}

fn hash(token: &str) -> String {
    Sha256::digest(token.trim().as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// A name a member may have: a profile's (CON-225 as amended, journal#2216 p.1), since each member
/// has a server profile of that name: 1-32 of a-z, 0-9 and '-', and never `default`.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 32 && name != "default" && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl Members {
    pub fn load(data_dir: &Path) -> Members {
        std::fs::read_to_string(path(data_dir)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        let file = path(data_dir);
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
        }
        let text = serde_json::to_string_pretty(self).expect("members serialise");
        crate::write_private(&file, &text).map_err(|e| format!("writing {}: {e}", file.display()))
    }

    /// Adds a member and answers their token, which is not kept: shown once, then only its hash.
    pub fn add(&mut self, name: &str, admin: bool, now_ms: u64) -> Result<String, String> {
        if !valid_name(name) {
            return Err(format!("'{name}' is not a member's name: 1-32 of a-z, 0-9 and -, and not default (it is also their server profile's name)"));
        }
        if self.members.iter().any(|m| m.name == name) {
            return Err(format!("{name} is a member already: remove them first to give a new token"));
        }
        let token = format!("mt_{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        self.members.push(Member { name: name.to_string(), admin, token_sha256: hash(&token), added_ms: now_ms });
        Ok(token)
    }

    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.members.len();
        self.members.retain(|m| m.name != name);
        before != self.members.len()
    }

    /// The member whose token this is, compared by hash.
    pub fn check(&self, token: &str) -> Option<&Member> {
        if token.trim().is_empty() {
            return None;
        }
        let h = hash(token);
        self.members.iter().find(|m| m.token_sha256 == h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_shown_once_and_kept_only_as_its_hash() {
        let dir = tempfile::tempdir().unwrap();
        let mut m = Members::load(dir.path());
        let token = m.add("alice", true, 1).unwrap();
        let bob = m.add("bob", false, 2).unwrap();
        assert!(m.add("alice", false, 3).is_err(), "a name once");
        assert!(m.add("Bad Name", false, 3).is_err());
        for bad in ["Alice", "a_b", "a.b", "default", &"a".repeat(33)] {
            assert!(m.add(bad, false, 3).is_err(), "{bad} is no profile's name");
        }
        assert!(m.add("alice-2", false, 3).is_ok());
        m.save(dir.path()).unwrap();
        let text = std::fs::read_to_string(path(dir.path())).unwrap();
        assert!(!text.contains(&token) && !text.contains(&bob), "no token on disk");
        let again = Members::load(dir.path());
        assert_eq!(again.check(&token).map(|m| (m.name.as_str(), m.admin)), Some(("alice", true)));
        assert_eq!(again.check(&bob).map(|m| m.name.as_str()), Some("bob"));
        assert!(again.check("mt_wrong").is_none() && again.check("").is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(path(dir.path())).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let mut again = again;
        assert!(again.remove("bob") && !again.remove("bob"));
        assert!(again.check(&bob).is_none());
    }
}
