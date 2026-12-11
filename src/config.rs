use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::Deserialize;

pub const DEFAULT_TOML: &str = r#"# rsvp-tui configuration
wpm = 300
chunk_words = 1
pause_punctuation = 1.6
pause_long_word = 1.4
pause_paragraph = 2.0
long_word_chars = 8
orp_position = 0.35
accent = "cyan"
auto_save_secs = 5
cleanup = true
"#;

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct Config {
    pub wpm: u32,
    pub chunk_words: usize,
    pub pause_punctuation: f64,
    pub pause_long_word: f64,
    pub pause_paragraph: f64,
    pub long_word_chars: usize,
    pub orp_position: f64,
    pub accent: String,
    pub auto_save_secs: u64,
    pub cleanup: bool,
}

impl Config {
    /// Clamp values from the config file into ranges the reader can honour.
    pub fn sanitize(&mut self) {
        self.wpm = self.wpm.clamp(30, 2000);
        self.chunk_words = self.chunk_words.clamp(1, 10);
        self.pause_punctuation = sane(self.pause_punctuation, 1.6);
        self.pause_long_word = sane(self.pause_long_word, 1.4);
        self.pause_paragraph = sane(self.pause_paragraph, 2.0);
        self.long_word_chars = self.long_word_chars.clamp(3, 100);
        self.orp_position = if self.orp_position.is_finite() {
            self.orp_position.clamp(0.0, 1.0)
        } else {
            0.35
        };
        self.auto_save_secs = self.auto_save_secs.clamp(1, 3600);
    }
}

fn sane(value: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.5, 10.0)
    } else {
        fallback
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            wpm: 300,
            chunk_words: 1,
            pause_punctuation: 1.6,
            pause_long_word: 1.4,
            pause_paragraph: 2.0,
            long_word_chars: 8,
            orp_position: 0.35,
            accent: "cyan".into(),
            auto_save_secs: 5,
            cleanup: true,
        }
    }
}

pub fn config_path() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(dirs::config_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("rsvp-tui/config.toml")
}

pub fn load() -> Config {
    let path = config_path();
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Config::default();
    };
    match toml::from_str::<Config>(&raw) {
        Ok(mut cfg) => {
            warn_unknown_keys(&raw);
            cfg.sanitize();
            cfg
        }
        Err(err) => {
            eprintln!("warning: {}: {err}; using defaults", path.display());
            Config::default()
        }
    }
}

fn warn_unknown_keys(raw: &str) {
    const KNOWN: &[&str] = &[
        "wpm",
        "chunk_words",
        "pause_punctuation",
        "pause_long_word",
        "pause_paragraph",
        "long_word_chars",
        "orp_position",
        "accent",
        "auto_save_secs",
        "cleanup",
    ];
    let Ok(table) = raw.parse::<toml::Table>() else {
        return;
    };
    for key in table.keys() {
        if !KNOWN.contains(&key.as_str()) {
            eprintln!("warning: unknown config key `{key}` ignored");
        }
    }
}

pub fn parse_accent(name: &str) -> ratatui::style::Color {
    use ratatui::style::Color;
    match name.to_ascii_lowercase().as_str() {
        "red" => Color::Red,
        "green" => Color::Green,
        "yellow" => Color::Yellow,
        "blue" => Color::Blue,
        "magenta" => Color::Magenta,
        "white" => Color::White,
        "lightblue" => Color::LightBlue,
        "lightgreen" => Color::LightGreen,
        _ => Color::Cyan,
    }
}

pub fn init() -> Result<PathBuf> {
    let path = config_path();
    if path.exists() {
        return Ok(path);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).context("create config dir")?;
    }
    std::fs::write(&path, DEFAULT_TOML).context("write default config")?;
    Ok(path)
}

pub fn edit() -> Result<()> {
    let path = init()?;
    let editor = std::env::var("EDITOR").unwrap_or_else(|_| "vi".into());
    let status = std::process::Command::new(&editor)
        .arg(&path)
        .status()
        .with_context(|| format!("run editor `{editor}`"))?;
    anyhow::ensure!(status.success(), "editor exited with {status}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_clamps_absurd_values() {
        let mut cfg = Config {
            wpm: 0,
            chunk_words: 500,
            pause_paragraph: -3.0,
            orp_position: 42.0,
            auto_save_secs: 0,
            ..Config::default()
        };
        cfg.sanitize();
        assert_eq!(cfg.wpm, 30);
        assert_eq!(cfg.chunk_words, 10);
        assert_eq!(cfg.pause_paragraph, 0.5);
        assert_eq!(cfg.orp_position, 1.0);
        assert_eq!(cfg.auto_save_secs, 1);
    }

    #[test]
    fn sanitize_replaces_nan() {
        let mut cfg = Config {
            orp_position: f64::NAN,
            ..Config::default()
        };
        cfg.sanitize();
        assert_eq!(cfg.orp_position, 0.35);
    }
}
