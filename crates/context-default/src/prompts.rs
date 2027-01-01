//! Externalized 3-tier harness prompt library (`assets/prompts/`, CON-234, journal#2558).
//!
//! All harness prompts live in portable repository files under `assets/prompts/{strong,medium,weak}/`
//! indexed by `assets/prompts/manifest.toml`. On startup `ensure_unpacked` populates
//! `<data_dir>/prompts/` (without clobbering user customizations), and `load` reads from disk at
//! runtime with a compile-time fallback to the bundled repository files.

use std::path::{Path, PathBuf};

use harness_api::PromptLoad;

pub const MANIFEST: &str = include_str!("../../../assets/prompts/manifest.toml");

pub const KEYS: [&str; 15] = [
    "base",
    "agent_rules",
    "research_rules",
    "plan_rules",
    "debug_rules",
    "master_rules",
    "slave_rules",
    "protocol_rules",
    "room_rules",
    "mcp_harness",
    "mcp_mode",
    "plan_pipeline_how",
    "pasm_how",
    "tunnel_how",
    "agent_workflow",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextLimits {
    pub binding_entries: usize,
    pub binding_chars: usize,
    pub open_entries: usize,
    pub open_chars: usize,
    /// Maximum number of maps listed in the system prompt; `None` means all maps.
    pub max_maps: Option<usize>,
}

/// Dynamic journal and map context budgets for each prompt load tier (CON-234).
pub const fn context_limits(tier: PromptLoad) -> ContextLimits {
    match tier {
        PromptLoad::Strong => ContextLimits {
            binding_entries: 12,
            binding_chars: 240,
            open_entries: 6,
            open_chars: 90,
            max_maps: Some(20),
        },
        PromptLoad::Medium => ContextLimits {
            binding_entries: 25,
            binding_chars: 320,
            open_entries: 10,
            open_chars: 100,
            max_maps: Some(60),
        },
        PromptLoad::Weak => ContextLimits {
            binding_entries: 40,
            binding_chars: 400,
            open_entries: 12,
            open_chars: 110,
            max_maps: None,
        },
    }
}

/// Compile-time bundled text for `(tier, key)` from `assets/prompts/<tier>/<key>.md`.
pub fn bundled(tier: PromptLoad, key: &str) -> &'static str {
    match (tier, key) {
        (PromptLoad::Strong, "base") => include_str!("../../../assets/prompts/strong/base.md"),
        (PromptLoad::Medium, "base") => include_str!("../../../assets/prompts/medium/base.md"),
        (PromptLoad::Weak, "base") => include_str!("../../../assets/prompts/weak/base.md"),

        (PromptLoad::Strong, "agent_rules") => include_str!("../../../assets/prompts/strong/agent_rules.md"),
        (PromptLoad::Medium, "agent_rules") => include_str!("../../../assets/prompts/medium/agent_rules.md"),
        (PromptLoad::Weak, "agent_rules") => include_str!("../../../assets/prompts/weak/agent_rules.md"),

        (PromptLoad::Strong, "research_rules") => include_str!("../../../assets/prompts/strong/research_rules.md"),
        (PromptLoad::Medium, "research_rules") => include_str!("../../../assets/prompts/medium/research_rules.md"),
        (PromptLoad::Weak, "research_rules") => include_str!("../../../assets/prompts/weak/research_rules.md"),

        (PromptLoad::Strong, "plan_rules") => include_str!("../../../assets/prompts/strong/plan_rules.md"),
        (PromptLoad::Medium, "plan_rules") => include_str!("../../../assets/prompts/medium/plan_rules.md"),
        (PromptLoad::Weak, "plan_rules") => include_str!("../../../assets/prompts/weak/plan_rules.md"),

        (PromptLoad::Strong, "debug_rules") => include_str!("../../../assets/prompts/strong/debug_rules.md"),
        (PromptLoad::Medium, "debug_rules") => include_str!("../../../assets/prompts/medium/debug_rules.md"),
        (PromptLoad::Weak, "debug_rules") => include_str!("../../../assets/prompts/weak/debug_rules.md"),

        (PromptLoad::Strong, "master_rules") => include_str!("../../../assets/prompts/strong/master_rules.md"),
        (PromptLoad::Medium, "master_rules") => include_str!("../../../assets/prompts/medium/master_rules.md"),
        (PromptLoad::Weak, "master_rules") => include_str!("../../../assets/prompts/weak/master_rules.md"),

        (PromptLoad::Strong, "slave_rules") => include_str!("../../../assets/prompts/strong/slave_rules.md"),
        (PromptLoad::Medium, "slave_rules") => include_str!("../../../assets/prompts/medium/slave_rules.md"),
        (PromptLoad::Weak, "slave_rules") => include_str!("../../../assets/prompts/weak/slave_rules.md"),

        (PromptLoad::Strong, "protocol_rules") => include_str!("../../../assets/prompts/strong/protocol_rules.md"),
        (PromptLoad::Medium, "protocol_rules") => include_str!("../../../assets/prompts/medium/protocol_rules.md"),
        (PromptLoad::Weak, "protocol_rules") => include_str!("../../../assets/prompts/weak/protocol_rules.md"),

        (PromptLoad::Strong, "room_rules") => include_str!("../../../assets/prompts/strong/room_rules.md"),
        (PromptLoad::Medium, "room_rules") => include_str!("../../../assets/prompts/medium/room_rules.md"),
        (PromptLoad::Weak, "room_rules") => include_str!("../../../assets/prompts/weak/room_rules.md"),

        (PromptLoad::Strong, "mcp_harness") => include_str!("../../../assets/prompts/strong/mcp_harness.md"),
        (PromptLoad::Medium, "mcp_harness") => include_str!("../../../assets/prompts/medium/mcp_harness.md"),
        (PromptLoad::Weak, "mcp_harness") => include_str!("../../../assets/prompts/weak/mcp_harness.md"),

        (PromptLoad::Strong, "mcp_mode") => include_str!("../../../assets/prompts/strong/mcp_mode.md"),
        (PromptLoad::Medium, "mcp_mode") => include_str!("../../../assets/prompts/medium/mcp_mode.md"),
        (PromptLoad::Weak, "mcp_mode") => include_str!("../../../assets/prompts/weak/mcp_mode.md"),

        (PromptLoad::Strong, "plan_pipeline_how") => include_str!("../../../assets/prompts/strong/plan_pipeline_how.md"),
        (PromptLoad::Medium, "plan_pipeline_how") => include_str!("../../../assets/prompts/medium/plan_pipeline_how.md"),
        (PromptLoad::Weak, "plan_pipeline_how") => include_str!("../../../assets/prompts/weak/plan_pipeline_how.md"),

        (PromptLoad::Strong, "pasm_how") => include_str!("../../../assets/prompts/strong/pasm_how.md"),
        (PromptLoad::Medium, "pasm_how") => include_str!("../../../assets/prompts/medium/pasm_how.md"),
        (PromptLoad::Weak, "pasm_how") => include_str!("../../../assets/prompts/weak/pasm_how.md"),

        (PromptLoad::Strong, "tunnel_how") => include_str!("../../../assets/prompts/strong/tunnel_how.md"),
        (PromptLoad::Medium, "tunnel_how") => include_str!("../../../assets/prompts/medium/tunnel_how.md"),
        (PromptLoad::Weak, "tunnel_how") => include_str!("../../../assets/prompts/weak/tunnel_how.md"),

        (PromptLoad::Strong, "agent_workflow") => include_str!("../../../assets/prompts/strong/agent_workflow.md"),
        (PromptLoad::Medium, "agent_workflow") => include_str!("../../../assets/prompts/medium/agent_workflow.md"),
        (PromptLoad::Weak, "agent_workflow") => include_str!("../../../docs/agent-workflow.md"),

        _ => "",
    }
}

/// Unpacks `assets/prompts/` into `<data_dir>/prompts/` if missing, leaving any existing
/// user-edited files intact.
pub fn ensure_unpacked(data_dir: &Path) -> PathBuf {
    let root = data_dir.join("prompts");
    let _ = std::fs::create_dir_all(&root);
    let manifest = root.join("manifest.toml");
    if !manifest.exists() {
        let _ = std::fs::write(&manifest, MANIFEST);
    }
    for tier in PromptLoad::ALL {
        let dir = root.join(tier.as_str());
        let _ = std::fs::create_dir_all(&dir);
        for key in KEYS {
            let path = dir.join(format!("{key}.md"));
            if !path.exists() {
                let _ = std::fs::write(&path, bundled(tier, key));
            }
        }
    }
    root
}

/// Loads one prompt module from `<data_dir>/prompts/<tier>/<key>.md` at runtime, falling back
/// to the bundled repository file when `data_dir` is `None` or the file is absent.
pub fn load(data_dir: Option<&Path>, tier: PromptLoad, key: &str) -> String {
    if let Some(dir) = data_dir {
        let path = dir.join("prompts").join(tier.as_str()).join(format!("{key}.md"));
        if let Ok(text) = std::fs::read_to_string(&path) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    bundled(tier, key).trim().to_string()
}

/// Ensures `<data_dir>/prompts/` is unpacked and returns `<data_dir>/prompts/<tier>/agent_workflow.md`.
pub fn workflow_spec_path(data_dir: &Path, tier: PromptLoad) -> PathBuf {
    let root = ensure_unpacked(data_dir);
    root.join(tier.as_str()).join("agent_workflow.md")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_and_all_three_tiers_are_complete_and_monotonic() {
        for key in KEYS {
            assert!(MANIFEST.contains(&format!("key = \"{key}\"")), "manifest.toml missing {key}");
            for tier in PromptLoad::ALL {
                let text = bundled(tier, key).trim();
                assert!(!text.is_empty(), "{}/{key}.md must not be empty", tier.as_str());
            }
        }
        let total = |tier: PromptLoad| -> usize { KEYS.iter().map(|k| bundled(tier, k).len()).sum() };
        let (s, m, w) = (total(PromptLoad::Strong), total(PromptLoad::Medium), total(PromptLoad::Weak));
        assert!(s < m && m < w, "expected strong ({s}) < medium ({m}) < weak ({w})");
        assert!(s * 100 <= w * 45, "strong ({s}) should be <= 45% of weak ({w})");
    }

    #[test]
    fn unpack_writes_files_and_runtime_disk_override_is_loaded() {
        let tmp = std::env::temp_dir().join(format!("mt-prompts-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = ensure_unpacked(&tmp);
        assert!(root.join("manifest.toml").is_file());
        for tier in PromptLoad::ALL {
            for key in KEYS {
                assert!(root.join(tier.as_str()).join(format!("{key}.md")).is_file());
            }
        }
        let custom = root.join("strong").join("plan_rules.md");
        std::fs::write(&custom, "CUSTOM PLAN RULE FROM DISK\n").unwrap();
        assert_eq!(load(Some(&tmp), PromptLoad::Strong, "plan_rules"), "CUSTOM PLAN RULE FROM DISK");
        // Re-running ensure_unpacked preserves the user's disk override.
        let _ = ensure_unpacked(&tmp);
        assert_eq!(load(Some(&tmp), PromptLoad::Strong, "plan_rules"), "CUSTOM PLAN RULE FROM DISK");
        let wf = workflow_spec_path(&tmp, PromptLoad::Strong);
        assert_eq!(wf, root.join("strong").join("agent_workflow.md"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn all_tiers_prefer_multitool_chrome_extension_over_playwright() {
        for tier in PromptLoad::ALL {
            for key in ["agent_workflow", "mcp_harness", "agent_rules"] {
                let text = bundled(tier, key);
                assert!(
                    text.contains("chrome_") && text.contains("Playwright"),
                    "{}/{key}.md must instruct preferring chrome_* over Playwright",
                    tier.as_str()
                );
            }
        }
    }
}
