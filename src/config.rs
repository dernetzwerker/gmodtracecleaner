use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cleaner::{ITEMS, read_capped};
use crate::i18n::DEFAULT_LANG;
use crate::theme::Theme;

const MAX_CONFIG_BYTES: u64 = 256 * 1024;
pub const DEFAULT_PATH: &str = r"C:\SteamLibrary\steamapps\common\GarrysMod\garrysmod";

pub const CONFIG_VERSION: u64 = 2;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub version: u64,
    pub language: String,
    pub path: String,
    pub selected: BTreeMap<String, bool>,
    pub theme: Theme,
}

impl Default for Config {
    // Default settings
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            language: DEFAULT_LANG.into(),
            path: DEFAULT_PATH.into(),
            selected: ITEMS.iter().map(|i| (i.rel.to_string(), i.default_on)).collect(),
            theme: Theme::default(),
        }
    }
}

// Folder for settings (Windows: %APPDATA%/GModCleaner)
pub fn config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("GModCleaner"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .map(|p| p.join("gmod-cleaner"))
    }
}

// Path of config.json
fn config_file() -> Option<PathBuf> {
    config_dir().map(|d| d.join("config.json"))
}

pub enum LoadWarning {
    Corrupt,
    Unreadable(String),
}

pub struct Loaded {
    pub config: Config,
    pub had_saved_path: bool,
    pub warning: Option<LoadWarning>,
}

// Loads the settings, falls back to defaults on errors
pub fn load() -> Loaded {
    let mut cfg = Config::default();
    let mut warning = None;
    let mut had_saved_path = false;

    let file = config_file();
    match file.as_deref().map(|f| read_capped(f, MAX_CONFIG_BYTES)) {
        Some(Ok(text)) => match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(v) => had_saved_path = merge(&mut cfg, &v),
            Err(_) => {
                if let Some(f) = &file {
                    let _ = fs::copy(f, f.with_extension("json.bak"));
                }
                warning = Some(LoadWarning::Corrupt);
            }
        },
        Some(Err(e)) if e.kind() != io::ErrorKind::NotFound => warning = Some(LoadWarning::Unreadable(e.to_string())),
        _ => {
            if let Some(old) = legacy_path() {
                cfg.path = old;
                had_saved_path = true;
            }
        }
    }
    cfg.version = CONFIG_VERSION;
    cfg.theme.sanitize();
    Loaded { config: cfg, had_saved_path, warning }
}

// Checks that a language code only contains safe characters
fn valid_lang_code(s: &str) -> bool {
    !s.is_empty() && s.len() <= 16 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

// Takes over only valid fields from the saved settings
fn merge(cfg: &mut Config, v: &serde_json::Value) -> bool {
    let mut had_path = false;
    let version = v.get("version").and_then(|x| x.as_u64()).unwrap_or(1);

    if let Some(p) = v.get("path").and_then(|p| p.as_str())
        && p.len() <= 4096
    {
        cfg.path = p.to_string();
        had_path = true;
    }
    if let Some(l) = v.get("language").and_then(|l| l.as_str())
        && valid_lang_code(l)
    {
        cfg.language = l.to_string();
    }

    if version >= CONFIG_VERSION
        && let Some(sel) = v.get("selected").and_then(|s| s.as_object())
    {
        for item in ITEMS {
            if let Some(b) = sel.get(item.rel).and_then(|b| b.as_bool()) {
                cfg.selected.insert(item.rel.to_string(), b);
            }
        }
    }
    if let Some(t) = v.get("theme")
        && let Ok(theme) = serde_json::from_value::<Theme>(t.clone())
    {
        cfg.theme = theme;
    }
    had_path
}

// Reads the path from the old Python version config next to the exe
fn legacy_path() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let f = exe.parent()?.join("cleaner_config.json");
    let text = read_capped(&f, MAX_CONFIG_BYTES).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v.get("path")?.as_str().filter(|p| p.len() <= 4096).map(String::from)
}

pub enum SaveError {
    NoDir,
    Io(String),
}

// Saves the settings
pub fn save(cfg: &Config) -> Result<(), SaveError> {
    let file = config_file().ok_or(SaveError::NoDir)?;
    let json = serde_json::to_string_pretty(cfg).map_err(|e| SaveError::Io(e.to_string()))?;
    write_atomic(&file, json.as_bytes()).map_err(|e| SaveError::Io(e.to_string()))
}

// Writes a file via a temporary file so it is never half written
pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

pub enum ImportError {
    TooLarge,
    Invalid(String),
    Io(String),
}

// Writes a theme as JSON
pub fn export_theme(theme: &Theme, path: &Path) -> Result<(), String> {
    let json = serde_json::to_string_pretty(theme).map_err(|e| e.to_string())?;
    fs::write(path, json).map_err(|e| e.to_string())
}

// Reads and validates a theme JSON file
pub fn import_theme(path: &Path) -> Result<Theme, ImportError> {
    let len = fs::metadata(path).map_err(|e| ImportError::Io(e.to_string()))?.len();
    if len > MAX_CONFIG_BYTES {
        return Err(ImportError::TooLarge);
    }
    let text = read_capped(path, MAX_CONFIG_BYTES).map_err(|e| ImportError::Io(e.to_string()))?;
    let mut t: Theme = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| ImportError::Invalid(e.to_string()))?;
    t.sanitize();
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Test: invalid fields do not break the whole config
    #[test]
    fn merge_is_lenient() {
        let mut c = Config::default();
        let v: serde_json::Value = serde_json::json!({
            "version": 2,
            "language": "de",
            "path": "D:\\x\\garrysmod",
            "selected": { "sv.db": false, "unknown": true, "cl.db": "broken" },
            "theme": { "accent": "not-hex" }
        });
        assert!(merge(&mut c, &v));
        assert_eq!(c.path, "D:\\x\\garrysmod");
        assert_eq!(c.language, "de");
        assert_eq!(c.selected.get("sv.db"), Some(&false));
        assert!(!c.selected.contains_key("unknown"));
        assert_eq!(c.selected.get("cl.db"), Some(&true));
        assert_eq!(c.theme, Theme::default());
    }

    // Test: old configs are migrated to all items selected
    #[test]
    fn old_config_migrates_to_all_selected() {
        let mut c = Config::default();
        let v = serde_json::json!({ "path": "D:\\x\\garrysmod", "selected": { "sv.db": false, "saves": false } });
        merge(&mut c, &v);
        assert!(c.selected.values().all(|&b| b), "version 1 -> everything selected");
        assert_eq!(c.language, "en");
    }

    // Test: invalid language codes are ignored
    #[test]
    fn rejects_bad_language_codes() {
        let mut c = Config::default();
        merge(&mut c, &serde_json::json!({ "language": "../../x" }));
        assert_eq!(c.language, "en");
    }

    // Test: out of range and NaN theme values are fixed
    #[test]
    fn theme_sanitize_handles_nan() {
        let json = r##"{"font_scale": 1e30, "corner_radius": -5, "density": 0.0, "accent": "#ff00ff", "name": "x\u0000y"}"##;
        let mut t: Theme = serde_json::from_str(json).unwrap();
        t.sanitize();
        assert_eq!(t.font_scale, 1.6);
        assert_eq!(t.corner_radius, 0.0);
        assert_eq!(t.density, 0.7);
        assert_eq!(t.name, "xy");
        let mut t2 = Theme { font_scale: f32::NAN, ..Theme::default() };
        t2.sanitize();
        assert_eq!(t2.font_scale, 1.0);
    }

    // Test: old German preset names are migrated to IDs
    #[test]
    fn old_german_theme_names_migrate() {
        let mut t = Theme { name: "Bernstein".into(), ..Theme::default() };
        t.sanitize();
        assert_eq!(t.name, "amber");
        let mut t = Theme { name: "Eigenes".into(), ..Theme::default() };
        t.sanitize();
        assert_eq!(t.name, crate::theme::CUSTOM_ID);
    }
}
