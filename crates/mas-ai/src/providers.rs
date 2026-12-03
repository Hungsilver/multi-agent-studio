//! Provider identities and static metadata (mirrors `shared/constants/providers.ts`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderId {
    Claude,
    Codex,
    Agy,
}

pub const ALL: [ProviderId; 3] = [ProviderId::Claude, ProviderId::Codex, ProviderId::Agy];

impl ProviderId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Agy => "agy",
        }
    }
    /// Unknown values map to `agy`, as v1 did.
    pub fn parse_lenient(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "claude" => Self::Claude,
            "codex" => Self::Codex,
            _ => Self::Agy,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "OpenAI Codex",
            Self::Agy => "Antigravity CLI",
        }
    }
    pub fn executable(self) -> &'static str {
        self.as_str()
    }
    pub fn package_name(self) -> &'static str {
        match self {
            Self::Claude => "@anthropic-ai/claude-code",
            Self::Codex => "@openai/codex",
            Self::Agy => "antigravity-cli",
        }
    }
    pub fn install_command(self) -> &'static str {
        match self {
            Self::Claude => "npm install -g @anthropic-ai/claude-code@latest",
            Self::Codex => "npm install -g @openai/codex@latest",
            Self::Agy => "irm https://antigravity.google/cli/install.ps1 | iex",
        }
    }
    pub fn preset_models(self) -> &'static [&'static str] {
        match self {
            Self::Claude => &["sonnet", "opus", "haiku"],
            Self::Codex => &["gpt-6-luna", "gpt-5.6-terra", "gpt-5.6-luna"],
            Self::Agy => &[
                "gemini-4-neon-high",
                "gemini-4-neon-medium",
                "gemini-4-carbon-high",
                "gemini-pro-orchestrator-neon",
                "gemini-pro-orchestrator",
                "gemini-3.8-flash-high",
                "claude-opus-5-5-high",
                "claude-sonnet-5-5-high",
            ],
        }
    }
    pub fn upper(self) -> String {
        self.as_str().to_uppercase()
    }
}

impl std::fmt::Display for ProviderId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}
