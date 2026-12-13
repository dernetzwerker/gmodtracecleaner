<div align="center">

<img src="./docs/icon.png" width="110" alt="Garry's Mod Cleaner icon">

# Garry's Mod Cleaner

**Remove traces, caches and server data from Garry's Mod with one click.**

Fast, safe, and fully customizable, written in Rust.

[![Rust](https://img.shields.io/badge/Rust-2024-000000?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![egui](https://img.shields.io/badge/GUI-egui-5b8cff?style=for-the-badge)](https://github.com/emilk/egui)
[![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6?style=for-the-badge&logo=windows&logoColor=white)](#-download)
[![Languages](https://img.shields.io/badge/Languages-8-3ccf7e?style=for-the-badge&logo=googletranslate&logoColor=white)](#-languages)

<br>

<img src="./docs/screenshot-main.png" width="720" alt="Main window">

</div>

---

## ✨ Features

| | |
|---|---|
| 🧹 **One-click cleanup** | Deletes client databases, addon data, workshop cache, demos, screenshots and more |
| 🔍 **Scan first** | Shows the size of every item before anything is deleted |
| 🛡️ **Safe by design** | Only touches a verified `garrysmod` folder and never follows links or junctions |
| ⚡ **No freezing** | Scanning and deleting run in the background |
| 🔎 **Auto-detect** | Finds your Garry's Mod installation in all Steam libraries |
| 🎨 **Customizable design** | 7 themes, every color, font size, corner radius and spacing |
| 🌐 **8 languages** | English by default, with your own translations without recompiling |
| 💾 **Remembers everything** | Path, selection, language and theme are saved automatically |
| 📦 **Single exe** | About 7 MB, no installer, no extra DLLs, no console window |

---

## 🗂️ What gets cleaned

| Item | Type | Description |
|---|:---:|---|
| `cl.db` | 📄 | Client database: data that servers and addons store on your PC |
| `mn.db` | 📄 | Main menu database |
| `sv.db` | 📄 | Server database (singleplayer / your own server) |
| `data` | 📁 | Files stored by addons and servers (incl. addon settings) |
| `cache/workshop` | 📁 | Workshop cache from servers (downloaded again when needed) |
| `media` | 📁 | Media folder |
| `voice_ban.dt` | 📄 | List of muted players |
| `dupes` ⚠️ | 📁 | Saved duplicator builds |
| `demos` ⚠️ | 📁 | Recorded demos |
| `saves` ⚠️ | 📁 | Saved games |
| `screenshots` ⚠️ | 📁 | Screenshots |
| `videos` ⚠️ | 📁 | Recorded videos |

> [!WARNING]
> All items are selected by default and deletion is **permanent** (no recycle bin).
> Items marked with ⚠️ contain **your own content**. The app highlights them and lists them again in the confirmation dialog, so uncheck them if you want to keep them.

---

## 📥 Download

1. Download `GModCleaner.exe` from the [**Releases**](../../releases) page
2. Run it. No installation needed
3. Click **Scan**, check the list, then click **Delete selected**

> [!NOTE]
> The exe is not code-signed, so Windows SmartScreen may show a warning.
> Click **More info → Run anyway**, or build it yourself (see below).

---

## 🎨 Customization

<div align="center">
<img src="./docs/screenshot-settings.png" width="720" alt="Settings panel">
</div>

<br>

Open **Settings** in the top right corner:

- **Themes:** Graphite, Classic, Light, Midnight, Amber, Forest, High contrast
- **Colors:** all 10 colors via color picker or hex code
- **Layout:** font size (80–160 %), corner radius and spacing from compact to spacious
- **Options:** show or hide descriptions and size bars, use Segoe UI as the font
- **Share:** export and import themes as `.json`

---

## 🌐 Languages

🇬🇧 English · 🇩🇪 Deutsch · 🇪🇸 Español · 🇫🇷 Français · 🇵🇱 Polski · 🇧🇷 Português (Brasil) · 🇷🇺 Русский · 🇹🇷 Türkçe

Switch the language at any time with the 🌐 menu in the top right corner.

### Add or edit a translation (no recompiling)

1. **Settings → Open language folder** (`%APPDATA%\GModCleaner\lang`)
2. Copy `_template_en.json`, rename it (e.g. `it.json`) and translate the texts
3. Click **Reload**, and the new language appears in the menu

Missing texts fall back to English automatically. A file with the code of a built-in language (e.g. `de`) only replaces the texts it contains.

---

## 🛡️ Safety

The cleaner deletes files, so safety comes first:

- ✅ Only runs inside a folder named `garrysmod` that looks like a real installation (`gameinfo.txt`, `garrysmod_dir.vpk` or `cfg` + `lua`). A wrong path like `C:\` cannot delete anything
- ✅ Only the fixed built-in item paths are touched, never free user input
- ✅ Symlinks and junctions are **never followed**. If an item is a link, only the link is removed. If a parent folder points outside the installation, the item is blocked
- ✅ Items with an unexpected type (file instead of folder or vice versa) are skipped
- ✅ All checks are repeated right before deleting
- ✅ Config, theme and language files are size-limited and validated, so broken or manipulated files cannot crash the app
- ✅ Covered by automated tests, including link and junction scenarios

---

## 🔧 Build from source

```powershell
# Install Rust: https://rustup.rs
git clone https://github.com/dernetzwerker/gmodtracecleaner.git
cd gmod-cleaner
cargo build --release
# → target\release\gmod_cleaner.exe
```

Run the tests:

```powershell
cargo test
```

### Project structure

```
src/
├── main.rs      Entry point and window setup
├── app.rs       User interface
├── cleaner.rs   Scanning, deleting and safety checks
├── config.rs    Saving and loading settings
├── i18n.rs      Translations
└── theme.rs     Themes, colors and fonts
lang/            Built-in languages (JSON)
assets/          App icon
```

---

<div align="center">

Made with 🦀 Rust and ❤️ for the Garry's Mod community

<sub>Garry's Mod is a trademark of Facepunch Studios. This project is not affiliated with Facepunch Studios or Valve.</sub>

</div>
