//! The small settings file. It holds preferences only: never the user's text, never history.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::mask::MaskStyle;

/// How thoroughly to look for personal data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Fast,
    #[default]
    Thorough,
    Maximum,
}

impl Mode {
    pub fn key(self) -> &'static str {
        match self {
            Mode::Fast => "fast",
            Mode::Thorough => "thorough",
            Mode::Maximum => "maximum",
        }
    }

    pub fn from_key(key: &str) -> Mode {
        match key {
            "fast" => Mode::Fast,
            "maximum" => Mode::Maximum,
            _ => Mode::Thorough,
        }
    }
}

/// The local language model engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LlmEngine {
    #[default]
    Llamacpp,
    Ollama,
    Applefm,
}

impl LlmEngine {
    pub fn key(self) -> &'static str {
        match self {
            LlmEngine::Llamacpp => "llamacpp",
            LlmEngine::Ollama => "ollama",
            LlmEngine::Applefm => "applefm",
        }
    }

    pub fn from_key(key: &str) -> Option<LlmEngine> {
        match key {
            "llamacpp" => Some(LlmEngine::Llamacpp),
            "ollama" => Some(LlmEngine::Ollama),
            "applefm" => Some(LlmEngine::Applefm),
            _ => None,
        }
    }

    /// The engines offered on this platform. Apple's `fm` is macOS only.
    #[allow(unused_mut)]
    pub fn available() -> Vec<LlmEngine> {
        let mut out = vec![LlmEngine::Llamacpp, LlmEngine::Ollama];
        #[cfg(target_os = "macos")]
        out.push(LlmEngine::Applefm);
        out
    }
}

/// Overrides the system appearance only when explicitly selected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    Light,
    Dark,
    #[default]
    #[serde(other)]
    System,
}

impl From<ThemePreference> for cpui::Appearance {
    fn from(value: ThemePreference) -> Self {
        match value {
            ThemePreference::System => Self::System,
            ThemePreference::Light => Self::Light,
            ThemePreference::Dark => Self::Dark,
        }
    }
}

/// Everything the app remembers between runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Text language code, or `"auto"`.
    pub language: String,
    pub mode: Mode,
    pub mask_style: String,
    pub llm_engine: LlmEngine,
    /// Interface language tag, or `"system"`.
    pub ui_language: String,
    pub theme: ThemePreference,
    /// The agreement wording the user accepted, or empty.
    pub accepted_agreement_hash: String,
    pub first_run_done: bool,
    /// The Ollama model to run; empty means the engine's default.
    pub ollama_model: String,
    /// A GGUF file chosen from "Scan this computer"; empty means CONFIDE's own download.
    pub llm_model_path: String,
    pub qwen_size: String,
    /// Python interpreters chosen from "Scan this computer", by layer. Last: it is a TOML table.
    pub layer_python: std::collections::BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            language: "auto".into(),
            mode: Mode::Thorough,
            mask_style: MaskStyle::Labels.key().into(),
            llm_engine: LlmEngine::Llamacpp,
            ui_language: "system".into(),
            theme: ThemePreference::System,
            accepted_agreement_hash: String::new(),
            first_run_done: false,
            ollama_model: String::new(),
            llm_model_path: String::new(),
            qwen_size: "auto".into(),
            layer_python: Default::default(),
        }
    }
}

impl Settings {
    pub fn mask_style(&self) -> MaskStyle {
        MaskStyle::from_key(&self.mask_style)
    }

    pub fn set_mask_style(&mut self, style: MaskStyle) {
        self.mask_style = style.key().into();
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }

    pub fn from_toml(text: &str) -> Settings {
        toml::from_str(text).unwrap_or_default()
    }

    pub fn load(path: &Path) -> Settings {
        std::fs::read_to_string(path).map(|t| Settings::from_toml(&t)).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::store::write_private(path, self.to_toml())
    }
}

/// The app's data directory: `CONFIDE_HOME`, else `~/.confide`.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("CONFIDE_HOME") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join(".confide")
}

pub fn settings_path() -> PathBuf {
    data_dir().join("settings.toml")
}

pub fn list_path() -> PathBuf {
    data_dir().join("list.enc")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_safe() {
        let s = Settings::default();
        assert_eq!(s.language, "auto");
        assert_eq!(s.mode, Mode::Thorough);
        assert_eq!(s.llm_engine, LlmEngine::Llamacpp);
        assert!(!s.first_run_done);
    }

    #[test]
    fn round_trips_through_toml() {
        let mut s = Settings {
            language: "ru".into(),
            theme: ThemePreference::Dark,
            ui_language: "ru-RU".into(),
            mode: Mode::Maximum,
            llm_engine: LlmEngine::Ollama,
            first_run_done: true,
            ..Settings::default()
        };
        s.set_mask_style(MaskStyle::Pseudonyms);
        let text = s.to_toml();
        assert!(!text.to_lowercase().contains("marina"));
        assert_eq!(Settings::from_toml(&text), s);
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let s = Settings::from_toml("language = \"en\"\n");
        assert_eq!(s.language, "en");
        assert_eq!(s.theme, ThemePreference::System);
        assert_eq!(s.ui_language, "system");
        assert_eq!(s.mode, Mode::Thorough);
    }

    #[test]
    fn garbage_is_ignored() {
        assert_eq!(Settings::from_toml("this is not toml ["), Settings::default());
    }

    #[test]
    fn engine_keys_round_trip() {
        for e in LlmEngine::available() {
            assert!(!e.key().is_empty());
        }
        for m in [Mode::Fast, Mode::Thorough, Mode::Maximum] {
            assert_eq!(Mode::from_key(m.key()), m);
        }
    }
}

impl Settings {
    /// A download always uses the pinned model, never a discovered model or path.
    /// The caller retains the original settings until installation succeeds.
    pub(crate) fn managed_qwen_target(&self) -> Self {
        let mut target = self.clone();
        target.ollama_model.clear();
        target.llm_model_path.clear();
        target
    }
}

/// Prefer headroom for the other detectors. Use the highest-recall option on Macs with extra headroom.
pub fn recommended_qwen(gib: u64) -> &'static str {
    if gib >= 24 { "8" } else if gib >= 16 { "4" } else { "1.7" }
}

pub fn automatic_qwen() -> &'static str {
    static RAM: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    recommended_qwen(*RAM.get_or_init(|| {
        std::process::Command::new("/usr/sbin/sysctl").args(["-n", "hw.memsize"])
            .output().ok().filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0) >> 30
    }))
}

impl Settings {
    pub fn qwen(&self) -> &'static str {
        match self.qwen_size.as_str() {
            "1.7" => "1.7", "4" => "4", "8" => "8", _ => automatic_qwen(),
        }
    }

    pub fn qwen_digest(&self) -> &'static str {
        match self.qwen() {
            "1.7" => "b139949c5bd74937ad8ed8c8cf3d9ffb1e99c866c823204dc42c0d91fa181897",
            "4" => "7485fe6f11af29433bc51cab58009521f205840f5b4ae3a32fa7f92e8534fdf5",
            _ => "d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785",
        }
    }
}

#[test]
fn qwen_memory_and_override() {
    for (gb, size) in [(0,"1.7"),(8,"1.7"),(15,"1.7"),(16,"4"),(23,"4"),(24,"8"),(64,"8")] {
        assert_eq!(recommended_qwen(gb),size);
    }
    for size in ["1.7","4","8"] {
        let settings = Settings {qwen_size:size.into(), ..Default::default()};
        assert_eq!(settings.managed_qwen_target().qwen(), size);
        assert_eq!(settings.qwen_digest().len(),64);
    }
}
