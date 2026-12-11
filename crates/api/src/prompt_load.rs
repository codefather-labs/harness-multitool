//! Three-tier harness prompt load setting (CON-234, journal#2558).
//!
//! Controls how much harness instruction text and dynamic journal/map context is injected into
//! a model's system prompt, mode rules, MCP instructions, and workflow specification:
//! - `Strong`: minimal tokens for frontier models (e.g. Carbon, Fable).
//! - `Medium`: balanced guidance for mid-tier models (e.g. Opus, Neon).
//! - `Weak`: full harness instruction pool for smaller/weaker models (e.g. Sonnet).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptLoad {
    Strong,
    #[default]
    Medium,
    Weak,
}

impl PromptLoad {
    /// Ordered options for the `Settings > Provider` dropdown.
    pub const ALL: [PromptLoad; 3] = [PromptLoad::Strong, PromptLoad::Medium, PromptLoad::Weak];

    /// Stable config/directory key (`"strong"`, `"medium"`, `"weak"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            PromptLoad::Strong => "strong",
            PromptLoad::Medium => "medium",
            PromptLoad::Weak => "weak",
        }
    }

    /// Parses `"strong"`, `"medium"`, or `"weak"` (case-insensitive).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "strong" => Some(PromptLoad::Strong),
            "medium" => Some(PromptLoad::Medium),
            "weak" => Some(PromptLoad::Weak),
            _ => None,
        }
    }

    /// Human-readable option label shown in the `Settings > Provider` dropdown (CON-234).
    pub const fn label(self) -> &'static str {
        match self {
            PromptLoad::Strong => "This is strong model",
            PromptLoad::Medium => "This is medium model",
            PromptLoad::Weak => "This is weak model",
        }
    }

    /// Short explanation shown beside each option in the dropdown.
    pub const fn short_help(self) -> &'static str {
        match self {
            PromptLoad::Strong => "minimal prompts (Carbon/Fable)",
            PromptLoad::Medium => "balanced prompts (Opus/Neon)",
            PromptLoad::Weak => "full prompts (Sonnet/smaller)",
        }
    }

    /// Detailed help text shown under the `Prompt load` row in `Settings > Provider`.
    pub const fn help(self) -> &'static str {
        match self {
            PromptLoad::Strong => "Minimal harness, pipeline and workflow instructions + compact journal context. Best for frontier models like Carbon or Fable to avoid token bloat.",
            PromptLoad::Medium => "Balanced harness rules, concise pipeline steps and moderate journal context. Recommended for models like Opus or Neon.",
            PromptLoad::Weak => "Full pool of harness instructions, detailed workflow rules and complete journal/map context. Best for models like Sonnet that benefit from explicit step-by-step guidance.",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&v| v == self).unwrap_or(1)
    }

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serde_labels_and_help_round_trip() {
        for (i, tier) in PromptLoad::ALL.iter().enumerate() {
            assert_eq!(tier.index(), i);
            assert_eq!(PromptLoad::from_index(i), *tier);
            assert_eq!(PromptLoad::parse(tier.as_str()), Some(*tier));
            let json = serde_json::to_string(tier).unwrap();
            assert_eq!(serde_json::from_str::<PromptLoad>(&json).unwrap(), *tier);
            assert!(!tier.label().is_empty());
            assert!(!tier.short_help().is_empty());
            assert!(!tier.help().is_empty());
        }
        assert_eq!(PromptLoad::default(), PromptLoad::Medium);
        assert_eq!(PromptLoad::Strong.label(), "This is strong model");
        assert_eq!(PromptLoad::Medium.label(), "This is medium model");
        assert_eq!(PromptLoad::Weak.label(), "This is weak model");
    }
}
