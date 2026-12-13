use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const DEFAULT_LANG: &str = "en";
const MAX_FILE_BYTES: u64 = 256 * 1024;
const MAX_FILES: usize = 64;
const MAX_KEYS: usize = 2000;
const MAX_KEY_LEN: usize = 100;
const MAX_VALUE_LEN: usize = 2000;
pub const TEMPLATE_FILE: &str = "_template_en.json";

pub const BUILTIN: &[&str] = &[
    include_str!("../lang/en.json"),
    include_str!("../lang/de.json"),
    include_str!("../lang/es.json"),
    include_str!("../lang/fr.json"),
    include_str!("../lang/pl.json"),
    include_str!("../lang/pt-BR.json"),
    include_str!("../lang/ru.json"),
    include_str!("../lang/tr.json"),
];

#[derive(Debug, Clone)]
pub struct Lang {
    pub code: String,
    pub name: String,
    pub custom: bool,
    strings: HashMap<String, String>,
}

// Removes control and text direction characters from a text
fn clean(s: &str, max: usize) -> String {
    s.chars()
        .filter(|&c| (!c.is_control() || c == '\n') && !matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
        .take(max)
        .collect()
}

// Checks that a language code only contains safe characters
fn valid_code(code: &str) -> bool {
    !code.is_empty() && code.len() <= 16 && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

// Parses a language JSON file
pub fn parse(text: &str) -> Result<Lang, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let obj = v.as_object().ok_or("JSON object expected")?;
    let code = obj.get("_code").and_then(|c| c.as_str()).ok_or("\"_code\" missing")?;
    if !valid_code(code) {
        return Err("\"_code\" invalid (allowed: a-z, 0-9, -, _)".into());
    }
    let name = obj
        .get("_language")
        .and_then(|n| n.as_str())
        .map(|n| clean(n, 40))
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| code.to_string());
    let mut strings = HashMap::new();
    for (k, v) in obj {
        if k.starts_with('_') || k.len() > MAX_KEY_LEN || strings.len() >= MAX_KEYS {
            continue;
        }
        if let Some(s) = v.as_str() {
            strings.insert(k.clone(), clean(s, MAX_VALUE_LEN));
        }
    }
    Ok(Lang { code: code.to_string(), name, custom: false, strings })
}

// Replaces {placeholders} in a single pass
pub fn fill(template: &str, args: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(template.len() + 32);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) if end <= 32 => {
                let name = &after[..end];
                match args.iter().find(|(k, _)| *k == name) {
                    Some((_, v)) => out.push_str(v),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[derive(Clone)]
pub struct Tr {
    cur: Arc<Lang>,
    en: Arc<Lang>,
}

impl Tr {
    // Code of the current language
    pub fn code(&self) -> &str {
        &self.cur.code
    }

    // Translated text for a key (falls back to English, then to the key)
    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        self.cur
            .strings
            .get(key)
            .or_else(|| self.en.strings.get(key))
            .map(String::as_str)
            .unwrap_or(key)
    }

    // Translated text with placeholders filled in
    pub fn f(&self, key: &str, args: &[(&str, String)]) -> String {
        fill(self.t(key), args)
    }

    // Formats a file size with localized units and decimal separator
    pub fn size(&self, bytes: u64) -> String {
        const FALLBACK: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
        let raw = self.t("fmt.units");
        let parsed: Vec<&str> = raw.split(',').map(str::trim).collect();
        let units: Vec<&str> = if parsed.len() == 5 && parsed.iter().all(|u| !u.is_empty() && u.len() <= 12) {
            parsed
        } else {
            FALLBACK.to_vec()
        };
        let dec = self.t("fmt.decimal");
        let dec = if dec.chars().count() == 1 { dec } else { "." };
        if bytes < 1024 {
            return format!("{bytes} {}", units[0]);
        }
        let mut v = bytes as f64;
        let mut i = 0;
        while v >= 1024.0 && i < 4 {
            v /= 1024.0;
            i += 1;
        }
        format!("{v:.2} {}", units[i]).replacen('.', dec, 1)
    }
}

pub struct LoadIssue {
    pub file: String,
    pub error: String,
}

pub struct Catalog {
    pub langs: Vec<Arc<Lang>>,
}

impl Catalog {
    // Loads the built-in languages plus custom files from the language folder
    pub fn load(dir: Option<&Path>) -> (Self, Vec<LoadIssue>) {
        let mut langs: Vec<Lang> = BUILTIN.iter().filter_map(|t| parse(t).ok()).collect();
        if !langs.iter().any(|l| l.code == DEFAULT_LANG) {
            langs.insert(0, Lang { code: DEFAULT_LANG.into(), name: "English".into(), custom: false, strings: HashMap::new() });
        }
        let mut issues = Vec::new();
        if let Some(dir) = dir {
            for path in custom_files(dir) {
                let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                match read_lang_file(&path) {
                    Ok(mut l) => {
                        l.custom = true;
                        if let Some(existing) = langs.iter_mut().find(|x| x.code.eq_ignore_ascii_case(&l.code)) {
                            existing.strings.extend(l.strings);
                            existing.custom = true;
                        } else {
                            langs.push(l);
                        }
                    }
                    Err(error) => issues.push(LoadIssue { file, error }),
                }
            }
        }
        (Self { langs: langs.into_iter().map(Arc::new).collect() }, issues)
    }

    // Returns the translator for a language code (English if unknown)
    pub fn tr(&self, code: &str) -> Tr {
        let en = self.langs.iter().find(|l| l.code == DEFAULT_LANG).cloned().unwrap_or_else(|| self.langs[0].clone());
        let cur = self.langs.iter().find(|l| l.code.eq_ignore_ascii_case(code)).cloned().unwrap_or_else(|| en.clone());
        Tr { cur, en }
    }

    // Display name of a language
    pub fn name_of<'a>(&'a self, code: &'a str) -> &'a str {
        self.langs.iter().find(|l| l.code == code).map(|l| l.name.as_str()).unwrap_or(code)
    }
}

// Lists the custom language files in the language folder
fn custom_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")))
        .filter(|p| !p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('_')))
        .collect();
    files.sort();
    files.truncate(MAX_FILES);
    files
}

// Reads a custom language file with a size limit
fn read_lang_file(path: &Path) -> Result<Lang, String> {
    let len = fs::metadata(path).map_err(|e| e.to_string())?.len();
    if len > MAX_FILE_BYTES {
        return Err(format!("> {} KB", MAX_FILE_BYTES / 1024));
    }
    let text = crate::cleaner::read_capped(path, MAX_FILE_BYTES).map_err(|e| e.to_string())?;
    parse(text.trim_start_matches('\u{feff}'))
}

// Folder for custom language files
pub fn lang_dir() -> Option<PathBuf> {
    crate::config::config_dir().map(|d| d.join("lang"))
}

// Creates the language folder and writes the English template
pub fn prepare_folder(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    crate::config::write_atomic(&dir.join(TEMPLATE_FILE), BUILTIN[0].as_bytes())
}

// Opens a folder in the file manager
#[cfg(windows)]
pub fn open_folder(dir: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    if !dir.is_absolute() || !dir.is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "folder missing"));
    }
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let verb = wide(std::ffi::OsStr::new("open"));
    let file = wide(dir.as_os_str());

    let res = unsafe {
        ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL)
    };

    if res as isize > 32 { Ok(()) } else { Err(io::Error::other(format!("ShellExecute error {}", res as isize))) }
}

// Opens a folder in the file manager
#[cfg(not(windows))]
pub fn open_folder(dir: &Path) -> io::Result<()> {
    let prog = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    std::process::Command::new(prog).arg(dir).spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    // Test helper: collects all placeholders of a text
    fn placeholders(s: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut rest = s;
        while let Some(a) = rest.find('{') {
            let after = &rest[a + 1..];
            if let Some(b) = after.find('}') {
                out.insert(after[..b].to_string());
                rest = &after[b + 1..];
            } else {
                break;
            }
        }
        out
    }

    // Test: every language has all texts with the same placeholders
    #[test]
    fn builtin_languages_are_complete() {
        let en = parse(BUILTIN[0]).expect("en.json valid");
        assert_eq!(en.code, "en");
        for text in BUILTIN {
            let l = parse(text).expect("language file valid");
            for (k, v) in &en.strings {
                let other = l.strings.get(k).unwrap_or_else(|| panic!("{}: missing key: {k}", l.code));
                assert_eq!(placeholders(v), placeholders(other), "{}: placeholders differ for {k}", l.code);
                assert!(!other.trim().is_empty(), "{}: empty text for {k}", l.code);
            }
            for k in l.strings.keys() {
                assert!(en.strings.contains_key(k), "{}: unknown key {k}", l.code);
            }
        }
    }

    // Test: every key used in the code exists in en.json
    #[test]
    fn all_used_keys_exist() {
        let en = parse(BUILTIN[0]).unwrap();
        let prefixes = [
            "app.", "header.", "settings.", "lang.", "design.", "color.", "path.", "patherr.", "toolbar.", "item.",
            "chip.", "state.", "err.", "footer.", "busy.", "status.", "theme.", "confirm.", "report.", "tip.", "fmt.",
        ];
        let sources = [include_str!("app.rs"), include_str!("cleaner.rs")];
        let mut checked = 0;
        for src in sources {
            for lit in src.split('"').skip(1).step_by(2) {
                let is_key = prefixes.iter().any(|p| lit.starts_with(p))
                    && lit.len() < 60
                    && lit.chars().all(|c| c.is_ascii_lowercase() || c == '.' || c == '_' || c.is_ascii_digit());
                if is_key {
                    assert!(en.strings.contains_key(lit), "key missing in en.json: {lit}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 100, "too few keys found ({checked}), test checks nothing");
        for p in crate::theme::PRESETS {
            assert!(en.strings.contains_key(&format!("preset.{}", p.id)));
        }
        assert!(en.strings.contains_key(&format!("preset.{}", crate::theme::CUSTOM_ID)));
    }

    // Test: inserted values are never replaced again
    #[test]
    fn fill_is_single_pass() {
        let args = [("a", "{b}".to_string()), ("b", "X".to_string())];
        assert_eq!(fill("{a}-{b}-{c}", &args), "{b}-X-{c}");
        assert_eq!(fill("no } { placeholder {", &[]), "no } { placeholder {");
        assert_eq!(fill("ä{a}ö", &[("a", "ü".into())]), "äüö");
    }

    // Test: invalid or manipulated language files are rejected or cleaned
    #[test]
    fn malicious_files_are_sanitized() {
        assert!(parse("[]").is_err());
        assert!(parse(r#"{"_code": "../../evil"}"#).is_err());
        assert!(parse(r#"{"_code": ""}"#).is_err());
        let l = parse("{\"_code\": \"xx\", \"_language\": \"A\\u202eB\\u0007\", \"k.a\": \"x\\u0000y\\nz\", \"k.b\": 5}").unwrap();
        assert_eq!(l.name, "AB");
        assert_eq!(l.strings.get("k.a").map(String::as_str), Some("xy\nz"));
        assert!(!l.strings.contains_key("k.b"));
    }

    // Test: custom files override texts and missing texts fall back to English
    #[test]
    fn fallback_and_override() {
        let dir = std::env::temp_dir().join(format!("gmc_lang_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("de_fix.json"), r#"{"_code": "de", "toolbar.scan": "Los!"}"#).unwrap();
        fs::write(dir.join("it.json"), "\u{feff}{\"_code\": \"it\", \"_language\": \"Italiano\", \"toolbar.scan\": \"Scansiona\"}").unwrap();
        fs::write(dir.join("broken.json"), "{ nope").unwrap();
        fs::write(dir.join("_ignored.json"), "{ nope").unwrap();
        let (cat, issues) = Catalog::load(Some(&dir));
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].file, "broken.json");
        let de = cat.tr("de");
        assert_eq!(de.t("toolbar.scan"), "Los!");
        assert_eq!(de.t("toolbar.all"), "Alle");
        let it = cat.tr("it");
        assert_eq!(it.t("toolbar.scan"), "Scansiona");
        assert_eq!(it.t("toolbar.all"), "All", "missing texts -> English");
        assert_eq!(cat.tr("xx").code(), "en");
        assert_eq!(it.t("does.not.exist"), "does.not.exist");
        let _ = fs::remove_dir_all(&dir);
    }

    // Test: sizes use localized units and separators
    #[test]
    fn sizes_are_localized() {
        let (cat, _) = Catalog::load(None);
        assert_eq!(cat.tr("en").size(1536), "1.50 KB");
        assert_eq!(cat.tr("de").size(1536), "1,50 KB");
        assert_eq!(cat.tr("fr").size(5 * 1024 * 1024), "5,00 Mo");
        assert_eq!(cat.tr("ru").size(500), "500 Б");
        assert!(cat.tr("en").size(u64::MAX).ends_with(" TB"));
    }
}
