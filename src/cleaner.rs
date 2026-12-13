use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;

use eframe::egui;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    File,
    Folder,
}

pub struct Item {
    pub rel: &'static str,
    pub kind: Kind,
    pub default_on: bool,
    pub user_content: bool,
    pub desc_key: &'static str,
}

// Creates an item entry (all items are selected by default)
const fn item(rel: &'static str, kind: Kind, user_content: bool, desc_key: &'static str) -> Item {
    Item { rel, kind, default_on: true, user_content, desc_key }
}

pub const ITEMS: &[Item] = &[
    item("cl.db", Kind::File, false, "item.cl_db"),
    item("mn.db", Kind::File, false, "item.mn_db"),
    item("data", Kind::Folder, false, "item.data"),
    item("dupes", Kind::Folder, true, "item.dupes"),
    item("demos", Kind::Folder, true, "item.demos"),
    item("media", Kind::Folder, false, "item.media"),
    item("saves", Kind::Folder, true, "item.saves"),
    item("screenshots", Kind::Folder, true, "item.screenshots"),
    item("videos", Kind::Folder, true, "item.videos"),
    item("voice_ban.dt", Kind::File, false, "item.voice_ban"),
    item("cache/workshop", Kind::Folder, false, "item.workshop"),
    item("sv.db", Kind::File, false, "item.sv_db"),
];

#[derive(Clone, Debug, PartialEq)]
pub enum IoErr {
    #[cfg_attr(not(windows), allow(dead_code))]
    InUse,
    AccessDenied,
    NotFound,
    Other(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum PathError {
    Empty,
    NotAbsolute,
    NotFound,
    Unreadable(IoErr),
    NotADir,
    WrongName,
    NotGmod,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Blocked {
    Outside,
    Io(IoErr),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ItemState {
    NotScanned,
    Missing,
    Found { bytes: u64, files: u64, link: bool },
    WrongType,
    Blocked(Blocked),
    Deleted,
    Error(IoErr),
}

impl ItemState {
    // Size of the item in bytes (0 if not found)
    pub fn bytes(&self) -> u64 {
        match self {
            ItemState::Found { bytes, .. } => *bytes,
            _ => 0,
        }
    }
    // Returns whether the item exists
    pub fn is_present(&self) -> bool {
        matches!(self, ItemState::Found { .. })
    }
}

pub enum Op {
    Scan { then_confirm: bool },
    Delete,
}

pub enum Msg {
    Progress { idx: usize },
    Result { idx: usize, state: ItemState },
    Finished { op: Op, error: Option<PathError> },
    Detected(Vec<String>),
}

// Trims whitespace and quotes from a user entered path
fn clean_input(raw: &str) -> &str {
    raw.trim().trim_matches('"').trim()
}

// Checks that the path is a real garrysmod folder and returns its canonical path
pub fn validate_base(raw: &str) -> Result<PathBuf, PathError> {
    let s = clean_input(raw);
    if s.is_empty() {
        return Err(PathError::Empty);
    }
    let p = Path::new(s);
    if !p.is_absolute() {
        return Err(PathError::NotAbsolute);
    }
    let canon = match fs::canonicalize(p) {
        Ok(c) => c,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(PathError::NotFound),
        Err(e) => return Err(PathError::Unreadable(io_err(&e))),
    };
    if !canon.is_dir() {
        return Err(PathError::NotADir);
    }
    let name_ok = canon
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("garrysmod"));
    if !name_ok {
        return Err(PathError::WrongName);
    }
    if !looks_like_gmod(&canon) {
        return Err(PathError::NotGmod);
    }
    Ok(canon)
}

// Checks for files that every Garry Mod installation has
fn looks_like_gmod(dir: &Path) -> bool {
    dir.join("gameinfo.txt").is_file()
        || dir.join("garrysmod_dir.vpk").is_file()
        || (dir.join("cfg").is_dir() && dir.join("lua").is_dir())
}

// Suggests the garrysmod subfolder if a parent folder was entered
pub fn suggest_fix(raw: &str) -> Option<String> {
    let s = clean_input(raw);
    if s.is_empty() || !Path::new(s).is_absolute() {
        return None;
    }
    let base = Path::new(s);
    let candidates = [
        base.join("garrysmod"),
        base.join("GarrysMod").join("garrysmod"),
        base.join("common").join("GarrysMod").join("garrysmod"),
        base.join("steamapps").join("common").join("GarrysMod").join("garrysmod"),
    ];
    candidates
        .iter()
        .find(|c| validate_base(&c.to_string_lossy()).is_ok())
        .map(|c| c.to_string_lossy().into_owned())
}

// Builds a platform path from a relative path with / separators
fn rel_path(rel: &str) -> PathBuf {
    let mut p = PathBuf::new();
    for part in rel.split('/') {
        debug_assert!(!part.is_empty() && part != "." && part != "..");
        p.push(part);
    }
    p
}

// Resolves the real target path and blocks paths that leave the base folder
fn resolve_target(base: &Path, item: &Item) -> Result<Option<PathBuf>, Blocked> {
    let target = base.join(rel_path(item.rel));
    let (Some(parent), Some(name)) = (target.parent(), target.file_name()) else {
        return Err(Blocked::Io(IoErr::Other("invalid path".into())));
    };
    let parent_canon = match fs::canonicalize(parent) {
        Ok(p) => p,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Blocked::Io(io_err(&e))),
    };
    if !parent_canon.starts_with(base) {
        return Err(Blocked::Outside);
    }
    Ok(Some(parent_canon.join(name)))
}

// Determines whether an item exists and how large it is
pub fn scan_item(base: &Path, item: &Item) -> ItemState {
    let target = match resolve_target(base, item) {
        Ok(Some(t)) => t,
        Ok(None) => return ItemState::Missing,
        Err(e) => return ItemState::Blocked(e),
    };
    let md = match fs::symlink_metadata(&target) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return ItemState::Missing,
        Err(e) => return ItemState::Error(io_err(&e)),
    };

    if md.file_type().is_symlink() {
        return ItemState::Found { bytes: 0, files: 0, link: true };
    }
    match item.kind {
        Kind::File if md.is_file() => ItemState::Found { bytes: md.len(), files: 1, link: false },
        Kind::Folder if md.is_dir() => {
            let (bytes, files) = dir_size(&target);
            ItemState::Found { bytes, files, link: false }
        }
        _ => ItemState::WrongType,
    }
}

// Total size and file count of a folder without following links
fn dir_size(root: &Path) -> (u64, u64) {
    let mut bytes: u64 = 0;
    let mut files: u64 = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(entry.path());
            } else if ft.is_file()
                && let Ok(m) = entry.metadata() {
                    bytes = bytes.saturating_add(m.len());
                    files = files.saturating_add(1);
                }
        }
    }
    (bytes, files)
}

// Deletes a single item after all safety checks
pub fn delete_item(base: &Path, item: &Item) -> ItemState {
    let target = match resolve_target(base, item) {
        Ok(Some(t)) => t,
        Ok(None) => return ItemState::Missing,
        Err(e) => return ItemState::Blocked(e),
    };
    let md = match fs::symlink_metadata(&target) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return ItemState::Missing,
        Err(e) => return ItemState::Error(io_err(&e)),
    };
    let result = if md.file_type().is_symlink() {
        remove_link(&target)
    } else {
        match item.kind {
            Kind::File if md.is_file() => remove_file_robust(&target),
            Kind::Folder if md.is_dir() => remove_dir_robust(&target),
            _ => return ItemState::WrongType,
        }
    };
    match result {
        Ok(()) => ItemState::Deleted,
        Err(e) => ItemState::Error(io_err(&e)),
    }
}

// Removes only a link itself, never its target
fn remove_link(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(first) => fs::remove_dir(path).map_err(|_| first),
    }
}

// Deletes a file and retries once without the read-only flag
fn remove_file_robust(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied && clear_readonly(path) => fs::remove_file(path),
        other => other,
    }
}

// Deletes a folder and retries once without read-only flags
fn remove_dir_robust(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(e) => {
            if cfg!(windows) && path.exists() {
                clear_readonly_tree(path);
                fs::remove_dir_all(path)
            } else {
                Err(e)
            }
        }
    }
}

// Removes the read-only flag of a file (Windows only)
#[cfg(windows)]
fn clear_readonly(path: &Path) -> bool {
    let Ok(md) = fs::symlink_metadata(path) else { return false };
    if md.file_type().is_symlink() {
        return false;
    }
    let mut perm = md.permissions();
    if !perm.readonly() {
        return false;
    }
    #[allow(clippy::permissions_set_readonly_false)]
    perm.set_readonly(false);
    fs::set_permissions(path, perm).is_ok()
}

// Removes the read-only flag of a file (Windows only)
#[cfg(not(windows))]
fn clear_readonly(_path: &Path) -> bool {
    false
}

// Removes read-only flags in a whole folder without following links
fn clear_readonly_tree(root: &Path) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            clear_readonly(&p);
            if ft.is_dir() {
                stack.push(p);
            }
        }
    }
}

// Converts an OS error into a language neutral error
pub fn io_err(e: &io::Error) -> IoErr {
    #[cfg(windows)]
    {
        match e.raw_os_error() {
            Some(32) | Some(33) => return IoErr::InUse,
            Some(5) => return IoErr::AccessDenied,
            _ => {}
        }
    }
    match e.kind() {
        io::ErrorKind::PermissionDenied => IoErr::AccessDenied,
        io::ErrorKind::NotFound => IoErr::NotFound,
        _ => IoErr::Other(e.to_string()),
    }
}

// Sends a message to the UI and requests a repaint
fn send(tx: &Sender<Msg>, ctx: &egui::Context, msg: Msg) {
    let _ = tx.send(msg);
    ctx.request_repaint();
}

// Background thread: scans all items
pub fn spawn_scan(raw_path: String, then_confirm: bool, tx: Sender<Msg>, ctx: egui::Context) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let base = match validate_base(&raw_path) {
            Ok(b) => b,
            Err(e) => {
                send(&tx, &ctx, Msg::Finished { op: Op::Scan { then_confirm }, error: Some(e) });
                return;
            }
        };
        for (idx, item) in ITEMS.iter().enumerate() {
            send(&tx, &ctx, Msg::Progress { idx });
            let state = scan_item(&base, item);
            send(&tx, &ctx, Msg::Result { idx, state });
        }
        send(&tx, &ctx, Msg::Finished { op: Op::Scan { then_confirm }, error: None });
    })
}

// Background thread: deletes the given items
pub fn spawn_delete(raw_path: String, indices: Vec<usize>, tx: Sender<Msg>, ctx: egui::Context) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let base = match validate_base(&raw_path) {
            Ok(b) => b,
            Err(e) => {
                send(&tx, &ctx, Msg::Finished { op: Op::Delete, error: Some(e) });
                return;
            }
        };
        for idx in indices {
            let Some(item) = ITEMS.get(idx) else { continue };
            send(&tx, &ctx, Msg::Progress { idx });
            let state = delete_item(&base, item);
            send(&tx, &ctx, Msg::Result { idx, state });
        }
        send(&tx, &ctx, Msg::Finished { op: Op::Delete, error: None });
    })
}

// Background thread: searches for Garry Mod installations
pub fn spawn_detect(tx: Sender<Msg>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let found = detect_installs();
        send(&tx, &ctx, Msg::Detected(found));
    });
}

// Collects Steam library folders and returns valid Garry Mod folders
fn detect_installs() -> Vec<String> {
    let mut libs: Vec<PathBuf> = Vec::new();
    let mut steam_roots: Vec<PathBuf> = Vec::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(pf) = std::env::var_os(var) {
            steam_roots.push(PathBuf::from(pf).join("Steam"));
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        steam_roots.push(PathBuf::from(&home).join(".steam").join("steam"));
        steam_roots.push(PathBuf::from(&home).join(".local").join("share").join("Steam"));
    }
    for root in &steam_roots {
        libs.push(root.clone());
        let vdf = root.join("steamapps").join("libraryfolders.vdf");
        if let Ok(text) = read_capped(&vdf, 1024 * 1024) {
            libs.extend(parse_library_paths(&text).into_iter().map(PathBuf::from));
        }
    }
    if cfg!(windows) {
        for letter in b'C'..=b'Z' {
            let drive = format!("{}:\\", letter as char);
            libs.push(PathBuf::from(&drive).join("SteamLibrary"));
            libs.push(PathBuf::from(&drive).join("Steam"));
        }
    }
    let mut out: Vec<String> = Vec::new();
    for lib in libs {
        let cand = lib.join("steamapps").join("common").join("GarrysMod").join("garrysmod");
        let s = cand.to_string_lossy().into_owned();
        if validate_base(&s).is_ok() && !out.iter().any(|o| o.eq_ignore_ascii_case(&s)) {
            out.push(s);
        }
    }
    out
}

// Reads library paths from Steam libraryfolders.vdf
fn parse_library_paths(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines().take(10_000) {
        let parts: Vec<&str> = line.split('"').collect();

        if parts.len() >= 4 && parts[1].eq_ignore_ascii_case("path") {
            let value = parts[3].replace("\\\\", "\\");
            if !value.is_empty() && value.len() < 1024 {
                out.push(value);
            }
        }
    }
    out
}

// Reads a text file with a size limit
pub fn read_capped(path: &Path, max: u64) -> io::Result<String> {
    use std::io::Read;
    let f = fs::File::open(path)?;
    let mut s = String::new();
    f.take(max).read_to_string(&mut s)?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Test helper: creates an empty temporary folder
    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("gmc_test_{}_{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    // Test helper: creates a fake Garry Mod installation
    fn fake_gmod(root: &Path) -> PathBuf {
        let g = root.join("GarrysMod").join("garrysmod");
        fs::create_dir_all(g.join("cfg")).unwrap();
        fs::create_dir_all(g.join("lua")).unwrap();
        fs::write(g.join("gameinfo.txt"), "x").unwrap();
        g
    }

    // Test: folders that are not Garry Mod are rejected
    #[test]
    fn rejects_non_gmod_dirs() {
        let t = tmp("reject");
        assert!(validate_base("").is_err());
        assert!(validate_base("relative/garrysmod").is_err());
        assert!(validate_base(&t.to_string_lossy()).is_err());
        let fake = t.join("garrysmod");
        fs::create_dir_all(&fake).unwrap();
        assert!(validate_base(&fake.to_string_lossy()).is_err(), "name alone is not enough");
        let _ = fs::remove_dir_all(&t);
    }

    // Test: the garrysmod subfolder is suggested
    #[test]
    fn suggests_subfolder() {
        let t = tmp("suggest");
        let g = fake_gmod(&t);
        let parent = g.parent().unwrap();
        assert!(validate_base(&parent.to_string_lossy()).is_err());
        assert_eq!(suggest_fix(&parent.to_string_lossy()).as_deref(), Some(g.to_string_lossy().as_ref()));
        let _ = fs::remove_dir_all(&t);
    }

    // Test: scanning and deleting work and wrong types are skipped
    #[test]
    fn scan_and_delete_roundtrip() {
        let t = tmp("roundtrip");
        let g = fake_gmod(&t);
        fs::write(g.join("cl.db"), vec![0u8; 1000]).unwrap();
        fs::create_dir_all(g.join("data").join("sub")).unwrap();
        fs::write(g.join("data").join("sub").join("a.txt"), vec![0u8; 500]).unwrap();
        fs::create_dir_all(g.join("cache").join("workshop")).unwrap();
        fs::write(g.join("cache").join("workshop").join("x.gma"), vec![0u8; 10]).unwrap();
        fs::create_dir_all(g.join("mn.db")).unwrap();

        let base = validate_base(&g.to_string_lossy()).unwrap();
        let idx = |n: &str| ITEMS.iter().position(|i| i.rel == n).unwrap();
        assert_eq!(scan_item(&base, &ITEMS[idx("cl.db")]), ItemState::Found { bytes: 1000, files: 1, link: false });
        assert_eq!(scan_item(&base, &ITEMS[idx("data")]), ItemState::Found { bytes: 500, files: 1, link: false });
        assert_eq!(scan_item(&base, &ITEMS[idx("mn.db")]), ItemState::WrongType);
        assert_eq!(scan_item(&base, &ITEMS[idx("saves")]), ItemState::Missing);

        assert_eq!(delete_item(&base, &ITEMS[idx("data")]), ItemState::Deleted);
        assert_eq!(delete_item(&base, &ITEMS[idx("cache/workshop")]), ItemState::Deleted);
        assert_eq!(delete_item(&base, &ITEMS[idx("mn.db")]), ItemState::WrongType);
        assert!(!g.join("data").exists());
        assert!(g.join("cache").exists(), "only cache/workshop, not cache itself");
        assert!(g.join("mn.db").is_dir(), "wrong type must not be deleted");
        let _ = fs::remove_dir_all(&t);
    }

    // Test: links are never followed when scanning or deleting
    #[cfg(unix)]
    #[test]
    fn symlinks_are_never_followed() {
        use std::os::unix::fs::symlink;
        let t = tmp("symlink");
        let g = fake_gmod(&t);

        let outside = t.join("outside");
        fs::create_dir_all(outside.join("workshop")).unwrap();
        fs::write(outside.join("workshop").join("keep.txt"), "important").unwrap();
        fs::write(outside.join("keep2.txt"), "important").unwrap();

        symlink(&outside, g.join("cache")).unwrap();

        symlink(&outside, g.join("data")).unwrap();

        fs::create_dir_all(g.join("saves")).unwrap();
        symlink(&outside, g.join("saves").join("evil")).unwrap();

        let base = validate_base(&g.to_string_lossy()).unwrap();
        let idx = |n: &str| ITEMS.iter().position(|i| i.rel == n).unwrap();

        assert!(scan_item(&base, &ITEMS[idx("cache/workshop")]) == ItemState::Blocked(Blocked::Outside));
        assert!(delete_item(&base, &ITEMS[idx("cache/workshop")]) == ItemState::Blocked(Blocked::Outside));
        assert_eq!(scan_item(&base, &ITEMS[idx("data")]), ItemState::Found { bytes: 0, files: 0, link: true });
        assert_eq!(delete_item(&base, &ITEMS[idx("data")]), ItemState::Deleted);
        assert_eq!(delete_item(&base, &ITEMS[idx("saves")]), ItemState::Deleted);

        assert!(outside.join("workshop").join("keep.txt").exists());
        assert!(outside.join("keep2.txt").exists());
        assert!(!g.join("data").exists());
        let _ = fs::remove_dir_all(&t);
    }

    // Test: all items are selected by default
    #[test]
    fn everything_selected_by_default() {
        assert!(ITEMS.iter().all(|i| i.default_on));
    }

    // Test: Steam library paths are parsed correctly
    #[test]
    fn vdf_parsing() {
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n}";
        assert_eq!(parse_library_paths(vdf), vec!["D:\\SteamLibrary".to_string()]);
    }
}
