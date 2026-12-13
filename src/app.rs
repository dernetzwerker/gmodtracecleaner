use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Button, Color32, Frame, Layout, Margin, RichText, ScrollArea, Sense, Stroke, TextEdit, Vec2, vec2,
};

use crate::cleaner::{self, Blocked, ITEMS, IoErr, ItemState, Kind, Msg, Op, PathError};
use crate::config::{self, Config, ImportError, LoadWarning, SaveError};
use crate::i18n::{self, Catalog, Tr};
use crate::theme::{self, CUSTOM_ID, PRESETS, Rgb, Theme, alpha, mix, semibold};

#[derive(Clone, Debug)]
enum Arg {
    Plain(String),
    Size(u64),
    Sub(Text),
}

#[derive(Clone, Debug)]
struct Text {
    key: &'static str,
    args: Vec<(&'static str, Arg)>,
}

// Creates a translatable text from a language key
fn txt(key: &'static str) -> Text {
    Text { key, args: Vec::new() }
}

impl Text {
    // Adds a plain placeholder value
    fn arg(mut self, name: &'static str, v: impl ToString) -> Self {
        self.args.push((name, Arg::Plain(v.to_string())));
        self
    }
    // Adds a file size placeholder (formatted in the current language)
    fn size(mut self, name: &'static str, bytes: u64) -> Self {
        self.args.push((name, Arg::Size(bytes)));
        self
    }
    // Adds a nested translatable text as placeholder value
    fn sub(mut self, name: &'static str, t: Text) -> Self {
        self.args.push((name, Arg::Sub(t)));
        self
    }
    // Resolves the text in the current language
    fn render(&self, tr: &Tr) -> String {
        let args: Vec<(&str, String)> = self
            .args
            .iter()
            .map(|(k, a)| {
                let v = match a {
                    Arg::Plain(s) => s.clone(),
                    Arg::Size(b) => tr.size(*b),
                    Arg::Sub(t) => t.render(tr),
                };
                (*k, v)
            })
            .collect();
        tr.f(self.key, &args)
    }
}

// Maps a file system error to a translatable text
fn io_text(e: &IoErr) -> Text {
    match e {
        IoErr::InUse => txt("err.in_use"),
        IoErr::AccessDenied => txt("err.access_denied"),
        IoErr::NotFound => txt("err.not_found"),
        IoErr::Other(s) => txt("err.other").arg("error", s),
    }
}

// Maps a path validation error to a translatable text
fn path_text(e: &PathError) -> Text {
    match e {
        PathError::Empty => txt("patherr.empty"),
        PathError::NotAbsolute => txt("patherr.not_absolute"),
        PathError::NotFound => txt("patherr.not_found"),
        PathError::Unreadable(io) => txt("patherr.unreadable").sub("error", io_text(io)),
        PathError::NotADir => txt("patherr.not_dir"),
        PathError::WrongName => txt("patherr.wrong_name"),
        PathError::NotGmod => txt("patherr.not_gmod"),
    }
}

// Maps a blocked reason to a translatable text
fn blocked_text(b: &Blocked) -> Text {
    match b {
        Blocked::Outside => txt("state.outside"),
        Blocked::Io(e) => io_text(e),
    }
}

// Display name of a theme (presets are translated, imported names kept)
fn theme_name(tr: &Tr, name: &str) -> String {
    if name == CUSTOM_ID || PRESETS.iter().any(|p| p.id == name) {
        tr.t(&format!("preset.{name}")).to_string()
    } else {
        name.to_string()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Info,
    Ok,
    Warn,
    Err,
}

struct Busy {
    label: &'static str,
    done: usize,
    total: usize,
    current: Option<usize>,
    handle: JoinHandle<()>,
}

struct PathCheck {
    for_path: String,
    result: Result<(), PathError>,
    suggestion: Option<String>,
}

struct Confirm {
    path: String,
    indices: Vec<usize>,
}

struct Report {
    ok: bool,
    deleted: usize,
    freed: u64,
    problems: Vec<(&'static str, Text)>,
}

pub struct CleanerApp {
    cfg: Config,
    catalog: Catalog,
    tr: Tr,
    states: Vec<ItemState>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    busy: Option<Busy>,
    status: (Tone, Text),
    path_check: PathCheck,
    confirm: Option<Confirm>,
    report: Option<Report>,
    pending_delete: Vec<(usize, u64)>,
    show_settings: bool,
    grew_window: bool,
    applied_theme: Option<Theme>,
    applied_font: Option<bool>,
    font_available: bool,
    dirty_since: Option<Instant>,
    detect_results: Vec<String>,
    detect_user: bool,
    detect_running: bool,
    hex_buf: HashMap<&'static str, String>,
}

impl CleanerApp {
    // Loads config, languages and theme, then starts the first scan or auto-detection
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let loaded = config::load();
        let (catalog, issues) = Catalog::load(i18n::lang_dir().as_deref());
        let tr = catalog.tr(&loaded.config.language);
        let (tx, rx) = mpsc::channel();
        let font_available = theme::system_font_available();

        theme::apply_fonts(&cc.egui_ctx, loaded.config.theme.system_font && font_available);
        theme::apply(&cc.egui_ctx, &loaded.config.theme);

        let mut app = Self {
            path_check: PathCheck { for_path: String::new(), result: Err(PathError::Empty), suggestion: None },
            cfg: loaded.config,
            catalog,
            tr,
            states: vec![ItemState::NotScanned; ITEMS.len()],
            tx,
            rx,
            busy: None,
            status: (Tone::Info, txt("status.ready")),
            confirm: None,
            report: None,
            pending_delete: Vec::new(),
            show_settings: false,
            grew_window: false,
            applied_theme: None,
            applied_font: None,
            font_available,
            dirty_since: None,
            detect_results: Vec::new(),
            detect_user: false,
            detect_running: false,
            hex_buf: HashMap::new(),
        };
        app.applied_theme = Some(app.cfg.theme.clone());
        app.applied_font = Some(app.cfg.theme.system_font && font_available);
        if let Some(issue) = issues.first() {
            app.status = (Tone::Warn, txt("status.lang_warning").arg("file", &issue.file).arg("error", &issue.error));
        }
        match loaded.warning {
            Some(LoadWarning::Corrupt) => app.status = (Tone::Warn, txt("status.config_corrupt")),
            Some(LoadWarning::Unreadable(e)) => app.status = (Tone::Warn, txt("status.config_unreadable").arg("error", e)),
            None => {}
        }
        app.revalidate_path();

        if app.path_check.result.is_ok() {
            app.start_scan(&cc.egui_ctx, false);
        } else if !loaded.had_saved_path || app.path_check.suggestion.is_none() {
            app.start_detect(&cc.egui_ctx, false);
        }
        app
    }

    // Marks the settings as changed (saved shortly after)
    fn mark_dirty(&mut self) {
        self.dirty_since = Some(Instant::now());
    }

    // Saves the settings immediately and reports errors in the status line
    fn save_now(&mut self) {
        self.dirty_since = None;
        if let Err(e) = config::save(&self.cfg) {
            let err = match e {
                SaveError::NoDir => txt("status.no_config_dir"),
                SaveError::Io(s) => txt("err.other").arg("error", s),
            };
            self.status = (Tone::Warn, txt("status.save_failed").sub("error", err));
        }
    }

    // Saves the settings once no changes happened for a short time
    fn autosave(&mut self, ctx: &egui::Context) {
        let Some(since) = self.dirty_since else { return };
        let wait = Duration::from_millis(700);
        if since.elapsed() >= wait {
            self.save_now();
        } else {
            ctx.request_repaint_after(wait);
        }
    }

    // Switches the UI language
    fn set_language(&mut self, code: &str) {
        self.cfg.language = code.to_string();
        self.tr = self.catalog.tr(code);
        self.mark_dirty();
    }

    // Reloads all language files from the language folder
    fn reload_languages(&mut self) {
        let (catalog, issues) = Catalog::load(i18n::lang_dir().as_deref());
        self.catalog = catalog;
        self.tr = self.catalog.tr(&self.cfg.language);
        self.status = match issues.first() {
            Some(i) => (Tone::Warn, txt("status.lang_warning").arg("file", &i.file).arg("error", &i.error)),
            None => (Tone::Ok, txt("status.lang_reloaded").arg("count", self.catalog.langs.len())),
        };
    }

    // Creates the language folder with a template and opens it
    fn open_language_folder(&mut self) {
        let result = match i18n::lang_dir() {
            Some(dir) => i18n::prepare_folder(&dir).and_then(|()| i18n::open_folder(&dir)).map_err(|e| e.to_string()),
            None => Err(self.tr.t("status.no_config_dir").to_string()),
        };
        if let Err(e) = result {
            self.status = (Tone::Err, txt("status.lang_folder_failed").arg("error", e));
        }
    }

    // Returns whether an item is selected
    fn is_selected(&self, idx: usize) -> bool {
        self.cfg.selected.get(ITEMS[idx].rel).copied().unwrap_or(ITEMS[idx].default_on)
    }

    // Selects or deselects an item
    fn set_selected(&mut self, idx: usize, v: bool) {
        self.cfg.selected.insert(ITEMS[idx].rel.to_string(), v);
        self.mark_dirty();
    }

    // Checks the entered path again if it has changed
    fn revalidate_path(&mut self) {
        if self.path_check.for_path == self.cfg.path {
            return;
        }
        let result = cleaner::validate_base(&self.cfg.path).map(|_| ());
        let suggestion = if result.is_err() { cleaner::suggest_fix(&self.cfg.path) } else { None };
        self.path_check = PathCheck { for_path: self.cfg.path.clone(), result, suggestion };
    }

    // Sets a new path and optionally starts a scan
    fn set_path(&mut self, ctx: &egui::Context, p: String, scan: bool) {
        self.cfg.path = p;
        self.on_path_changed();
        if scan && self.path_check.result.is_ok() && self.busy.is_none() {
            self.start_scan(ctx, false);
        }
    }

    // Resets scan results after the path changed
    fn on_path_changed(&mut self) {
        self.mark_dirty();
        self.revalidate_path();
        self.states.iter_mut().for_each(|s| *s = ItemState::NotScanned);
    }

    // Starts a background scan (optionally followed by the delete confirmation)
    fn start_scan(&mut self, ctx: &egui::Context, then_confirm: bool) {
        if self.busy.is_some() {
            return;
        }
        if let Err(e) = &self.path_check.result {
            self.status = (Tone::Err, txt("status.invalid_path").sub("error", path_text(e)));
            return;
        }
        let handle = cleaner::spawn_scan(self.cfg.path.clone(), then_confirm, self.tx.clone(), ctx.clone());
        self.busy = Some(Busy { label: "busy.scan", done: 0, total: ITEMS.len(), current: None, handle });
        self.status = (Tone::Info, txt("status.scanning"));
    }

    // Starts deleting the confirmed items in the background
    fn start_delete(&mut self, ctx: &egui::Context, c: Confirm) {
        if self.busy.is_some() {
            return;
        }
        self.pending_delete = c.indices.iter().map(|&i| (i, self.states[i].bytes())).collect();
        let total = c.indices.len();
        let handle = cleaner::spawn_delete(c.path, c.indices, self.tx.clone(), ctx.clone());
        self.busy = Some(Busy { label: "busy.delete", done: 0, total, current: None, handle });
        self.status = (Tone::Info, txt("status.deleting"));
    }

    // Starts searching for Garry Mod installations in the background
    fn start_detect(&mut self, ctx: &egui::Context, user: bool) {
        if self.detect_running {
            return;
        }
        self.detect_running = true;
        self.detect_user = user;
        cleaner::spawn_detect(self.tx.clone(), ctx.clone());
        if user {
            self.status = (Tone::Info, txt("status.detecting"));
        }
    }

    // Processes messages from background threads
    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            self.handle_msg(ctx, msg);
        }

        if self.busy.as_ref().is_some_and(|b| b.handle.is_finished()) {
            while let Ok(msg) = self.rx.try_recv() {
                self.handle_msg(ctx, msg);
            }
            if self.busy.take().is_some() {
                self.status = (Tone::Err, txt("status.internal_error"));
            }
        }
    }

    // Handles a single message from a background thread
    fn handle_msg(&mut self, ctx: &egui::Context, msg: Msg) {
        match msg {
            Msg::Progress { idx } => {
                if let Some(b) = &mut self.busy {
                    b.current = Some(idx);
                }
            }
            Msg::Result { idx, state } => {
                if let Some(s) = self.states.get_mut(idx) {
                    *s = state;
                }
                if let Some(b) = &mut self.busy {
                    b.done += 1;
                }
            }
            Msg::Finished { op, error } => {
                self.busy = None;
                if let Some(e) = error {
                    self.status = (Tone::Err, txt("status.invalid_path").sub("error", path_text(&e)));
                    return;
                }
                match op {
                    Op::Scan { then_confirm } => self.after_scan(then_confirm),
                    Op::Delete => self.after_delete(),
                }
            }
            Msg::Detected(list) => self.after_detect(ctx, list),
        }
    }

    // Updates the status after a scan and opens the confirmation if requested
    fn after_scan(&mut self, then_confirm: bool) {
        let found = self.states.iter().filter(|s| s.is_present()).count();
        let total: u64 = self.states.iter().map(ItemState::bytes).sum();
        self.status = (
            Tone::Ok,
            txt("status.scan_done").arg("found", found).arg("total", ITEMS.len()).size("size", total),
        );
        if then_confirm {
            let indices: Vec<usize> =
                (0..ITEMS.len()).filter(|&i| self.is_selected(i) && self.states[i].is_present()).collect();
            if indices.is_empty() {
                self.status = (Tone::Info, txt("status.nothing"));
            } else {
                self.confirm = Some(Confirm { path: self.cfg.path.clone(), indices });
            }
        }
    }

    // Builds the result report after deleting
    fn after_delete(&mut self) {
        let mut deleted = 0;
        let mut freed = 0u64;
        let mut problems = Vec::new();
        for &(idx, bytes) in &self.pending_delete {
            let name = ITEMS[idx].rel;
            match &self.states[idx] {
                ItemState::Deleted => {
                    deleted += 1;
                    freed += bytes;
                }
                ItemState::Missing => {}
                ItemState::Error(e) => problems.push((name, io_text(e))),
                ItemState::Blocked(b) => problems.push((name, blocked_text(b))),
                ItemState::WrongType => problems.push((name, txt("report.wrong_type"))),
                ItemState::NotScanned | ItemState::Found { .. } => problems.push((name, txt("state.error"))),
            }
        }
        self.pending_delete.clear();
        let ok = problems.is_empty();
        self.status = if ok {
            (Tone::Ok, txt("status.deleted").arg("count", deleted).size("size", freed))
        } else {
            (Tone::Warn, txt("status.deleted_errors").arg("count", deleted).arg("errors", problems.len()))
        };
        self.report = Some(Report { ok, deleted, freed, problems });
    }

    // Applies the result of the installation search
    fn after_detect(&mut self, ctx: &egui::Context, list: Vec<String>) {
        self.detect_running = false;
        let user = std::mem::take(&mut self.detect_user);
        if list.is_empty() {
            if user || self.path_check.result.is_err() {
                self.status = (Tone::Warn, txt("status.detect_none"));
            }
            self.detect_results.clear();
            return;
        }
        if self.path_check.result.is_err() {
            self.set_path(ctx, list[0].clone(), true);
        }
        if user {
            self.status = (Tone::Ok, txt("status.detect_found").arg("count", list.len()));
        }
        let current_listed = list.iter().any(|p| p.eq_ignore_ascii_case(&self.cfg.path));
        self.detect_results = if list.len() > 1 || (user && !current_listed) { list } else { Vec::new() };
    }

    // Applies theme and font changes to egui
    fn sync_style(&mut self, ctx: &egui::Context) {
        let want_font = self.cfg.theme.system_font && self.font_available;
        if self.applied_font != Some(want_font) {
            theme::apply_fonts(ctx, want_font);
            self.applied_font = Some(want_font);
        }
        if self.applied_theme.as_ref() != Some(&self.cfg.theme) {
            theme::apply(ctx, &self.cfg.theme);
            self.applied_theme = Some(self.cfg.theme.clone());
            ctx.request_repaint();
        }
    }

    // Frame style for cards
    fn card(t: &Theme) -> Frame {
        Frame::new()
            .fill(t.surface.c())
            .stroke(Stroke::new(1.0, t.border.c()))
            .corner_radius(t.radius())
            .inner_margin(Margin::same(t.px(16.0) as i8))
    }

    // Small colored label (e.g. Own content)
    fn chip(ui: &mut egui::Ui, t: &Theme, text: &str, color: Rgb) {
        let font = egui::FontId::proportional(11.0 * t.font_scale);
        let galley = ui.painter().layout_no_wrap(text.to_string(), font, color.c());
        let pad = vec2(7.0, 2.0);
        let (rect, _) = ui.allocate_exact_size(galley.size() + pad * 2.0, Sense::hover());
        if ui.is_rect_visible(rect) {
            let r = (t.corner_radius.min(galley.size().y) as u8).max(3);
            ui.painter().rect_filled(rect, r, alpha(color, 0.16));
            ui.painter().galley(rect.min + pad, galley, color.c());
        }
    }

    // Draws the file or folder icon
    fn kind_icon(ui: &mut egui::Ui, kind: Kind, t: &Theme) {
        let size = 18.0 * t.font_scale;
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let p = ui.painter();
        let (x, y, s) = (rect.min.x, rect.min.y, size);
        let pt = |fx: f32, fy: f32| egui::pos2(x + fx * s, y + fy * s);
        match kind {
            Kind::Folder => {
                let col = t.accent.c();
                p.rect_filled(egui::Rect::from_min_max(pt(0.06, 0.16), pt(0.48, 0.40)), 2u8, col);
                p.rect_filled(egui::Rect::from_min_max(pt(0.06, 0.26), pt(0.94, 0.86)), 3u8, col);
                p.rect_filled(egui::Rect::from_min_max(pt(0.06, 0.38), pt(0.94, 0.86)), 3u8, mix(t.accent, t.text, 0.25));
            }
            Kind::File => {
                let col = t.text_muted.c();
                let stroke = Stroke::new(1.5 * t.font_scale.max(1.0), col);
                let body = vec![pt(0.18, 0.06), pt(0.60, 0.06), pt(0.84, 0.30), pt(0.84, 0.94), pt(0.18, 0.94)];
                p.add(egui::Shape::convex_polygon(body, alpha(t.text_muted, 0.12), stroke));
                p.add(egui::Shape::line(vec![pt(0.60, 0.06), pt(0.60, 0.30), pt(0.84, 0.30)], stroke));
                for fy in [0.52, 0.70] {
                    p.line_segment([pt(0.32, fy), pt(0.70, fy)], Stroke::new(1.2, alpha(t.text_muted, 0.8)));
                }
            }
        }
    }

    // Top bar: logo, title, language menu and settings button
    fn header(&mut self, ui: &mut egui::Ui, t: &Theme) {
        let tr = self.tr.clone();
        let s = t.font_scale;
        let mut toggle = false;
        let mut new_lang: Option<String> = None;
        egui::Panel::top("header")
            .frame(Frame::new().fill(t.background.c()).inner_margin(Margin { left: 22, right: 22, top: 16, bottom: 10 }))
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let size = 44.0 * s;
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(rect, (t.corner_radius + 4.0).min(size / 2.0) as u8, t.accent.c());
                    p.text(rect.center(), egui::Align2::CENTER_CENTER, "🗑", egui::FontId::proportional(24.0 * s), t.on(t.accent));
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.add_space(2.0);
                        ui.label(RichText::new(tr.t("app.title")).font(semibold(23.0 * s)).color(t.text.c()));
                        ui.label(RichText::new(tr.t("app.subtitle")).color(t.text_muted.c()));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let h = 34.0 * t.density;
                        let btn = Button::new(format!("⚙  {}", tr.t("header.settings")))
                            .selected(self.show_settings)
                            .min_size(vec2(0.0, h));
                        if ui.add(btn).on_hover_text(tr.t("header.settings_tip")).clicked() {
                            toggle = true;
                        }
                        ui.add_space(2.0);

                        let resp = egui::ComboBox::from_id_salt("language")
                            .selected_text(format!("🌐  {}", self.catalog.name_of(tr.code())))
                            .height(420.0)
                            .show_ui(ui, |ui| {
                                for l in &self.catalog.langs {
                                    if ui.selectable_label(l.code == tr.code(), l.name.as_str()).clicked() {
                                        new_lang = Some(l.code.clone());
                                    }
                                }
                            });
                        resp.response.on_hover_text(tr.t("header.language_tip"));
                    });
                });
            });
        if let Some(code) = new_lang {
            self.set_language(&code);
        }
        if toggle {
            let ctx = ui.ctx().clone();
            self.set_settings_open(&ctx, !self.show_settings);
        }
    }

    // Opens or closes the settings panel and resizes the window if needed
    fn set_settings_open(&mut self, ctx: &egui::Context, open: bool) {
        const PANEL_W: f32 = 350.0;
        self.show_settings = open;
        let rect = ctx.content_rect();
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if open {
            if !maximized && rect.width() < 1170.0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(rect.width() + PANEL_W, rect.height())));
                self.grew_window = true;
            }
        } else if std::mem::take(&mut self.grew_window) && !maximized {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2((rect.width() - PANEL_W).max(680.0), rect.height())));
        }
    }

    // Bottom bar: selection summary, delete button and status line
    fn footer(&mut self, ui: &mut egui::Ui, t: &Theme) {
        let tr = self.tr.clone();
        let busy = self.busy.is_some();
        let selected: Vec<usize> = (0..ITEMS.len()).filter(|&i| self.is_selected(i)).collect();
        let scanned = self.states.iter().any(|s| !matches!(s, ItemState::NotScanned));
        let sel_bytes: u64 = selected.iter().map(|&i| self.states[i].bytes()).sum();
        let sel_present = selected.iter().filter(|&&i| self.states[i].is_present()).count();
        let path_ok = self.path_check.result.is_ok();
        let mut delete_clicked = false;

        egui::Panel::bottom("footer")
            .frame(
                Frame::new()
                    .fill(t.surface.c())
                    .stroke(Stroke::new(1.0, t.border.c()))
                    .inner_margin(Margin { left: 22, right: 22, top: 14, bottom: 12 }),
            )
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        let head = tr.f("footer.selected", &[("selected", selected.len().to_string()), ("total", ITEMS.len().to_string())]);
                        ui.label(RichText::new(head).font(semibold(15.5 * t.font_scale)).color(t.text.c()));
                        let sub = if scanned {
                            tr.f("footer.freed", &[("present", sel_present.to_string()), ("size", tr.size(sel_bytes))])
                        } else {
                            tr.t("footer.not_scanned").to_string()
                        };
                        ui.label(RichText::new(sub).color(t.text_muted.c()));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let enabled = !busy && path_ok && !selected.is_empty();
                        let label = format!("🗑  {}", tr.t("footer.delete"));
                        let btn = Button::new(RichText::new(label).font(semibold(15.5 * t.font_scale)).color(t.on(t.danger)))
                            .fill(t.danger.c())
                            .stroke(Stroke::NONE)
                            .min_size(vec2(230.0, 42.0 * t.density));
                        let resp = ui.add_enabled(enabled, btn);
                        let resp = if path_ok {
                            resp.on_hover_text(tr.t("footer.delete_tip"))
                        } else {
                            resp.on_disabled_hover_text(tr.t("footer.delete_disabled"))
                        };
                        if resp.clicked() {
                            delete_clicked = true;
                        }
                    });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if let Some(b) = &self.busy {
                        ui.add(egui::Spinner::new().size(14.0 * t.font_scale).color(t.accent.c()));
                        let frac = if b.total == 0 { 0.0 } else { b.done as f32 / b.total as f32 };
                        let cur = b.current.map(|i| ITEMS[i].rel).unwrap_or("");
                        let text = tr.f(
                            "busy.progress",
                            &[
                                ("action", tr.t(b.label).to_string()),
                                ("item", cur.to_string()),
                                ("done", b.done.to_string()),
                                ("total", b.total.to_string()),
                            ],
                        );
                        ui.label(RichText::new(text).color(t.text_muted.c()));
                        ui.add(
                            egui::ProgressBar::new(frac)
                                .desired_width(ui.available_width().min(220.0))
                                .desired_height(6.0)
                                .fill(t.accent.c()),
                        );
                    } else {
                        let (tone, text) = &self.status;
                        let (icon, col) = match tone {
                            Tone::Info => ("ℹ", t.text_muted),
                            Tone::Ok => ("✔", t.success),
                            Tone::Warn => ("⚠", t.warning),
                            Tone::Err => ("✖", t.danger),
                        };
                        ui.label(RichText::new(icon).color(col.c()));
                        ui.add(egui::Label::new(RichText::new(text.render(&tr)).color(col.c())).truncate());
                    }
                });
            });

        if delete_clicked {
            let ctx = ui.ctx().clone();
            self.start_scan(&ctx, true);
        }
    }

    // Settings panel: language, theme presets, colors, appearance, import/export
    fn settings_panel(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr.clone();
        let t0 = self.cfg.theme.clone();
        let mut preset_clicked = false;
        let mut close = false;
        let mut import_req = false;
        let mut export_req = false;
        let mut reset_req = false;
        let mut open_lang = false;
        let mut reload_lang = false;

        egui::Panel::right("settings")
            .resizable(false)
            .exact_size(350.0)
            .frame(
                Frame::new()
                    .fill(t0.surface.c())
                    .stroke(Stroke::new(1.0, t0.border.c()))
                    .inner_margin(Margin { left: 18, right: 14, top: 16, bottom: 16 }),
            )
            .show_separator_line(false)
            .show(ui, |ui| {
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    ui.set_max_width((ui.available_width() - 6.0).max(200.0));
                    let Self { cfg, hex_buf, font_available, .. } = self;
                    let t = &mut cfg.theme;
                    let s = t0.font_scale;
                    let section = |ui: &mut egui::Ui, title: &str| {
                        ui.add_space(14.0);
                        ui.label(RichText::new(title).font(semibold(15.0 * s)).color(t0.text.c()));
                        ui.add_space(4.0);
                    };

                    ui.horizontal(|ui| {
                        ui.label(RichText::new(tr.t("settings.title")).font(semibold(19.0 * s)).color(t0.text.c()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let x = Button::new(RichText::new("×").size(20.0)).frame(false);
                            if ui.add(x).on_hover_text(tr.t("settings.close")).clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.label(RichText::new(tr.t("settings.autosave")).small().color(t0.text_muted.c()));

                    section(ui, tr.t("lang.section"));
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(tr.t("lang.open_folder")).on_hover_text(tr.t("lang.open_folder_tip")).clicked() {
                            open_lang = true;
                        }
                        if ui.button(format!("⟳  {}", tr.t("lang.reload"))).on_hover_text(tr.t("lang.reload_tip")).clicked() {
                            reload_lang = true;
                        }
                    });

                    section(ui, tr.t("design.presets"));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                        for p in PRESETS {
                            let pt = p.build();
                            let name = tr.t(&format!("preset.{}", p.id)).to_string();
                            let (rect, resp) = ui.allocate_exact_size(vec2(92.0, 50.0), Sense::click());
                            let active = t.name == p.id;
                            let painter = ui.painter();
                            let r = 8u8;
                            painter.rect_filled(rect, r, pt.background.c());
                            let card = egui::Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(rect.width() - 16.0, 16.0));
                            painter.rect_filled(card, 4u8, pt.surface.c());
                            painter.circle_filled(card.left_center() + vec2(9.0, 0.0), 4.5, pt.accent.c());
                            painter.rect_filled(
                                egui::Rect::from_min_size(card.left_center() + vec2(18.0, -2.0), vec2(30.0, 4.0)),
                                2u8,
                                pt.text_muted.c(),
                            );

                            let max_w = rect.width() - 8.0;
                            let mut galley = painter.layout_no_wrap(name.clone(), egui::FontId::proportional(11.0), pt.text.c());
                            if galley.size().x > max_w {
                                let size = (11.0 * max_w / galley.size().x).max(8.0);
                                galley = painter.layout_no_wrap(name.clone(), egui::FontId::proportional(size), pt.text.c());
                            }
                            let pos = egui::pos2(rect.center().x - galley.size().x / 2.0, rect.bottom() - 8.0 - galley.size().y);
                            painter.with_clip_rect(rect.shrink(3.0)).galley(pos, galley, pt.text.c());
                            let stroke = if active {
                                Stroke::new(2.0, t0.accent.c())
                            } else if resp.hovered() {
                                Stroke::new(1.0, t0.text_muted.c())
                            } else {
                                Stroke::new(1.0, t0.border.c())
                            };
                            painter.rect_stroke(rect, r, stroke, egui::StrokeKind::Inside);
                            if resp.on_hover_text(&name).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                p.apply_colors(t);
                                preset_clicked = true;
                            }
                        }
                    });

                    section(ui, tr.t("design.colors"));
                    egui::Grid::new("colors").num_columns(3).spacing(vec2(10.0, 6.0)).show(ui, |ui| {
                        let fields: [(&'static str, &'static str, &mut Rgb); 10] = [
                            ("bg", "color.background", &mut t.background),
                            ("surface", "color.surface", &mut t.surface),
                            ("surface_alt", "color.surface_alt", &mut t.surface_alt),
                            ("border", "color.border", &mut t.border),
                            ("text", "color.text", &mut t.text),
                            ("muted", "color.text_muted", &mut t.text_muted),
                            ("accent", "color.accent", &mut t.accent),
                            ("success", "color.success", &mut t.success),
                            ("warning", "color.warning", &mut t.warning),
                            ("danger", "color.danger", &mut t.danger),
                        ];
                        for (id, key, rgb) in fields {
                            ui.label(RichText::new(tr.t(key)).color(t0.text.c()));
                            ui.color_edit_button_srgb(&mut rgb.0);
                            let buf = hex_buf.entry(id).or_insert_with(|| rgb.to_hex());
                            let resp = ui.add(
                                TextEdit::singleline(buf)
                                    .desired_width(78.0)
                                    .font(egui::TextStyle::Monospace)
                                    .char_limit(7),
                            );
                            if resp.changed()
                                && let Some(c) = Rgb::parse(buf)
                            {
                                *rgb = c;
                            }
                            if !resp.has_focus() {
                                *buf = rgb.to_hex();
                            }
                            ui.end_row();
                        }
                    });

                    section(ui, tr.t("design.layout"));
                    ui.spacing_mut().slider_width = (ui.available_width() - 80.0).clamp(100.0, 240.0);
                    ui.label(tr.t("design.font_size"));
                    ui.add(
                        egui::Slider::new(&mut t.font_scale, 0.8..=1.6)
                            .step_by(0.05)
                            .custom_formatter(|v, _| format!("{:.0} %", v * 100.0))
                            .custom_parser(|s| s.trim().trim_end_matches('%').trim().parse::<f64>().ok().map(|v| v / 100.0)),
                    );
                    ui.label(tr.t("design.radius"));
                    ui.add(egui::Slider::new(&mut t.corner_radius, 0.0..=16.0).step_by(1.0).suffix(" px"));
                    ui.label(tr.t("design.spacing"));
                    let (compact, normal, airy) =
                        (tr.t("design.compact").to_string(), tr.t("design.normal").to_string(), tr.t("design.airy").to_string());
                    ui.add(egui::Slider::new(&mut t.density, 0.7..=1.4).step_by(0.05).custom_formatter(move |v, _| {
                        if v < 0.85 {
                            compact.clone()
                        } else if v > 1.15 {
                            airy.clone()
                        } else {
                            normal.clone()
                        }
                    }));
                    ui.add_space(6.0);
                    ui.checkbox(&mut t.show_descriptions, tr.t("design.descriptions"));
                    ui.checkbox(&mut t.show_size_bars, tr.t("design.size_bars"));
                    ui.add_enabled_ui(*font_available, |ui| {
                        ui.checkbox(&mut t.system_font, tr.t("design.system_font"))
                            .on_disabled_hover_text(tr.t("design.system_font_missing"));
                    });

                    section(ui, tr.t("design.share"));
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(format!("⬆  {}", tr.t("design.export"))).clicked() {
                            export_req = true;
                        }
                        if ui.button(format!("⬇  {}", tr.t("design.import"))).clicked() {
                            import_req = true;
                        }
                    });
                    ui.add_space(6.0);
                    if ui.button(format!("↺  {}", tr.t("design.reset"))).clicked() {
                        reset_req = true;
                    }
                });
            });

        {
            let t = &mut self.cfg.theme;
            let colors_changed = [
                (t.background, t0.background),
                (t.surface, t0.surface),
                (t.surface_alt, t0.surface_alt),
                (t.border, t0.border),
                (t.text, t0.text),
                (t.text_muted, t0.text_muted),
                (t.accent, t0.accent),
                (t.success, t0.success),
                (t.warning, t0.warning),
                (t.danger, t0.danger),
            ]
            .iter()
            .any(|(a, b)| a != b);
            if colors_changed && !preset_clicked {
                t.name = CUSTOM_ID.into();
            }
            t.sanitize();
        }

        if close {
            let ctx = ui.ctx().clone();
            self.set_settings_open(&ctx, false);
        }
        if reset_req {
            self.cfg.theme = Theme::default();
            self.status = (Tone::Info, txt("status.design_reset"));
        }
        if export_req {
            self.export_theme();
        }
        if import_req {
            self.import_theme();
        }
        if open_lang {
            self.open_language_folder();
        }
        if reload_lang {
            self.reload_languages();
        }
        if self.cfg.theme != t0 {
            self.mark_dirty();
        }
    }

    // Saves the current theme as a JSON file
    fn export_theme(&mut self) {
        let name: String = self
            .cfg
            .theme
            .name
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let Some(path) = rfd::FileDialog::new()
            .add_filter(self.tr.t("design.theme_filter"), &["json"])
            .set_file_name(format!("gmod-cleaner-theme-{name}.json"))
            .save_file()
        else {
            return;
        };
        self.status = match config::export_theme(&self.cfg.theme, &path) {
            Ok(()) => (Tone::Ok, txt("status.theme_exported").arg("path", path.display())),
            Err(e) => (Tone::Err, txt("status.theme_export_failed").arg("error", e)),
        };
    }

    // Loads a theme from a JSON file
    fn import_theme(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter(self.tr.t("design.theme_filter"), &["json"]).pick_file() else {
            return;
        };
        match config::import_theme(&path) {
            Ok(t) => {
                self.cfg.theme = t;
                self.hex_buf.clear();
                self.mark_dirty();
                let name = theme_name(&self.tr, &self.cfg.theme.name);
                self.status = (Tone::Ok, txt("status.theme_imported").arg("name", name));
            }
            Err(e) => {
                let err = match e {
                    ImportError::TooLarge => txt("theme.too_large"),
                    ImportError::Invalid(s) => txt("theme.invalid").arg("error", s),
                    ImportError::Io(s) => txt("err.other").arg("error", s),
                };
                self.status = (Tone::Err, txt("status.theme_import_failed").sub("error", err));
            }
        }
    }

    // Card with the Garry Mod folder input, browse and auto-detect
    fn path_card(&mut self, ui: &mut egui::Ui, t: &Theme) {
        let tr = self.tr.clone();
        let busy = self.busy.is_some();
        let s = t.font_scale;
        let mut browse = false;
        let mut detect = false;
        let mut new_path: Option<String> = None;

        Self::card(t).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(tr.t("path.title")).font(semibold(15.5 * s)).color(t.text.c()));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let h = 30.0 * t.density;
                let browse_btn = Button::new(tr.t("path.browse")).min_size(vec2(0.0, h));
                let detect_label = if self.detect_running {
                    format!("⏳  {}", tr.t("path.auto_running"))
                } else {
                    format!("🔎  {}", tr.t("path.auto"))
                };
                let detect_btn = Button::new(detect_label).min_size(vec2(0.0, h));

                let font = egui::TextStyle::Button.resolve(ui.style());
                let text_w = |s: &str| ui.painter().layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x;
                let pad = ui.spacing().button_padding.x * 2.0 + ui.spacing().item_spacing.x;
                let btns = text_w(tr.t("path.browse")) + text_w(&format!("🔎  {}", tr.t("path.auto"))) + 2.0 * pad + 8.0;
                let w = (ui.available_width() - btns).max(160.0);
                let resp = ui.add_enabled(
                    !busy,
                    TextEdit::singleline(&mut self.cfg.path)
                        .desired_width(w)
                        .min_size(vec2(0.0, h))
                        .align(egui::Align2::LEFT_CENTER)
                        .hint_text(r"C:\…\steamapps\common\GarrysMod\garrysmod"),
                );
                if resp.changed() {
                    new_path = Some(self.cfg.path.clone());
                }
                if ui.add_enabled(!busy, browse_btn).clicked() {
                    browse = true;
                }
                if ui.add_enabled(!busy && !self.detect_running, detect_btn).on_hover_text(tr.t("path.auto_tip")).clicked() {
                    detect = true;
                }
            });
            ui.add_space(6.0);
            match &self.path_check.result {
                Ok(()) => {
                    ui.label(RichText::new(format!("✔  {}", tr.t("path.ok"))).color(t.success.c()));
                }
                Err(e) => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(format!("⚠  {}", path_text(e).render(&tr))).color(t.warning.c()));
                        if let Some(sug) = &self.path_check.suggestion {
                            let link = Button::new(RichText::new(tr.t("path.use_sub")).color(t.accent.c())).frame(false);
                            if ui.add_enabled(!busy, link).on_hover_text(sug.as_str()).clicked() {
                                new_path = Some(sug.clone());
                            }
                        }
                    });
                }
            }
            if !self.detect_results.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new(tr.t("path.found_list")).small().color(t.text_muted.c()));
                for p in &self.detect_results {
                    let current = p.eq_ignore_ascii_case(&self.cfg.path);
                    let txt = RichText::new(format!("{}  {p}", if current { "●" } else { "○" }))
                        .color(if current { t.accent.c() } else { t.text.c() });
                    if ui.add_enabled(!busy, Button::new(txt).frame(false)).clicked() && !current {
                        new_path = Some(p.clone());
                    }
                }
            }
        });

        let ctx = ui.ctx().clone();
        if let Some(p) = new_path {
            let changed_by_typing = p == self.cfg.path;
            self.set_path(&ctx, p, !changed_by_typing);
        }
        if browse {
            let mut dlg = rfd::FileDialog::new().set_title(tr.t("path.dialog_title"));
            let start = std::path::Path::new(self.cfg.path.trim());
            if start.is_dir() {
                dlg = dlg.set_directory(start);
            }
            if let Some(p) = dlg.pick_folder() {
                self.set_path(&ctx, p.to_string_lossy().into_owned(), true);
                if let Some(sug) = self.path_check.suggestion.clone() {
                    self.set_path(&ctx, sug, true);
                }
            }
        }
        if detect {
            self.start_detect(&ctx, true);
        }
    }

    // Scan button and select all / none
    fn toolbar(&mut self, ui: &mut egui::Ui, t: &Theme) {
        let tr = self.tr.clone();
        let busy = self.busy.is_some();
        let path_ok = self.path_check.result.is_ok();
        let mut scan = false;
        let mut set_all: Option<bool> = None;

        ui.horizontal(|ui| {
            let h = 34.0 * t.density;
            let label = format!("🔍  {}", tr.t("toolbar.scan"));
            let scan_btn = Button::new(RichText::new(label).font(semibold(15.0 * t.font_scale)).color(t.on(t.accent)))
                .fill(t.accent.c())
                .stroke(Stroke::NONE)
                .min_size(vec2(130.0, h));
            if ui.add_enabled(!busy && path_ok, scan_btn).on_hover_text(tr.t("toolbar.scan_tip")).clicked() {
                scan = true;
            }
            ui.add_space(10.0);
            ui.label(RichText::new(tr.t("toolbar.selection")).color(t.text_muted.c()));
            for (key, v) in [("toolbar.all", true), ("toolbar.none", false)] {
                if ui.add_enabled(!busy, Button::new(tr.t(key)).min_size(vec2(0.0, h - 4.0))).clicked() {
                    set_all = Some(v);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let found = self.states.iter().filter(|s| s.is_present()).count();
                let total: u64 = self.states.iter().map(ItemState::bytes).sum();
                if self.states.iter().any(|s| !matches!(s, ItemState::NotScanned)) {
                    let summary = tr.f("toolbar.summary", &[("found", found.to_string()), ("size", tr.size(total))]);
                    let text = RichText::new(summary).color(t.text_muted.c());
                    let galley = egui::WidgetText::from(text.clone()).into_galley(
                        ui,
                        Some(egui::TextWrapMode::Extend),
                        f32::INFINITY,
                        egui::TextStyle::Body,
                    );

                    if galley.size().x + 8.0 < ui.available_width() {
                        ui.label(text);
                    }
                }
            });
        });

        if scan {
            let ctx = ui.ctx().clone();
            self.start_scan(&ctx, false);
        }
        if let Some(v) = set_all {
            for item in ITEMS {
                self.cfg.selected.insert(item.rel.to_string(), v);
            }
            self.mark_dirty();
        }
    }

    // Text, color and tooltip for the state of an item
    fn state_text(state: &ItemState, item: &cleaner::Item, t: &Theme, tr: &Tr) -> (String, Color32, Option<String>) {
        match state {
            ItemState::NotScanned => ("—".into(), t.text_muted.c(), Some(tr.t("state.not_scanned").into())),
            ItemState::Missing => (tr.t("state.missing").into(), t.text_muted.c(), None),
            ItemState::Found { link: true, .. } => (tr.t("state.link").into(), t.accent.c(), Some(tr.t("state.link_tip").into())),
            ItemState::Found { bytes, files, .. } => (
                tr.size(*bytes),
                t.text.c(),
                (item.kind == Kind::Folder).then(|| tr.f("state.files", &[("count", files.to_string())])),
            ),
            ItemState::WrongType => (tr.t("state.skipped").into(), t.warning.c(), Some(tr.t("state.wrong_type_tip").into())),
            ItemState::Blocked(b) => (tr.t("state.blocked").into(), t.warning.c(), Some(blocked_text(b).render(tr))),
            ItemState::Deleted => (format!("✔ {}", tr.t("state.deleted")), t.success.c(), None),
            ItemState::Error(e) => (format!("✖ {}", tr.t("state.error")), t.danger.c(), Some(io_text(e).render(tr))),
        }
    }

    // List of all items with checkbox, description and size
    fn item_list(&mut self, ui: &mut egui::Ui, t: &Theme) {
        let tr = self.tr.clone();
        let busy = self.busy.is_some();
        let s = t.font_scale;
        let max_bytes = self.states.iter().map(ItemState::bytes).max().unwrap_or(0);
        let current = self.busy.as_ref().and_then(|b| b.current);
        let mut toggles: Vec<(usize, bool)> = Vec::new();

        Self::card(t).inner_margin(Margin::same(t.px(6.0) as i8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, item) in ITEMS.iter().enumerate() {
                if i > 0 {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                    ui.painter().hline(r.x_range().shrink(12.0), r.center().y, Stroke::new(1.0, alpha(t.border, 0.55)));
                }
                let sel = self.is_selected(i);
                let state = &self.states[i];
                let row = Frame::new()
                    .inner_margin(Margin {
                        left: t.px(14.0) as i8,
                        right: t.px(12.0) as i8,
                        top: t.px(8.0) as i8,
                        bottom: t.px(8.0) as i8,
                    })
                    .corner_radius(t.radius());
                let mut prepared = row.begin(ui);
                {
                    let ui = &mut prepared.content_ui;
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing = vec2(8.0, 3.0 * t.density);
                    ui.horizontal(|ui| {
                        let left_w = (ui.available_width() - 140.0 * s).max(120.0);
                        ui.allocate_ui_with_layout(vec2(left_w, 0.0), Layout::top_down(Align::Min), |ui| {
                            let col_left = ui.cursor().min.x;
                            let mut indent = 0.0;
                            ui.horizontal(|ui| {
                                let mut v = sel;
                                if ui.add_enabled(!busy, egui::Checkbox::without_text(&mut v)).changed() {
                                    toggles.push((i, v));
                                }
                                Self::kind_icon(ui, item.kind, t);
                                let name = ui.add(
                                    egui::Label::new(RichText::new(item.rel).font(semibold(14.5 * s)).color(t.text.c()))
                                        .sense(Sense::click()),
                                );
                                indent = name.rect.min.x - col_left;
                                if !busy && name.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    toggles.push((i, !sel));
                                }
                                if item.user_content {
                                    Self::chip(ui, t, tr.t("chip.user_content"), t.warning);
                                }
                                if let ItemState::Found { link: true, .. } = state {
                                    Self::chip(ui, t, tr.t("chip.link"), t.accent);
                                }
                            });
                            if t.show_descriptions {
                                Frame::new()
                                    .inner_margin(Margin { left: indent.clamp(0.0, 120.0) as i8, ..Margin::ZERO })
                                    .show(ui, |ui| {
                                        let desc = RichText::new(tr.t(item.desc_key)).small().color(t.text_muted.c());
                                        ui.add(egui::Label::new(desc).wrap());
                                    });
                            }
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.allocate_ui_with_layout(vec2(130.0 * s, 0.0), Layout::top_down(Align::Max), |ui| {
                                if current == Some(i) {
                                    ui.add(egui::Spinner::new().size(16.0 * s).color(t.accent.c()));
                                    return;
                                }
                                let (text, col, tip) = Self::state_text(state, item, t, &tr);
                                let resp = ui.label(RichText::new(text).font(semibold(14.0 * s)).color(col));
                                if let Some(tip) = tip {
                                    resp.on_hover_text(tip);
                                }
                                let bytes = state.bytes();
                                if t.show_size_bars && bytes > 0 && max_bytes > 0 {
                                    let frac = (bytes as f64 / max_bytes as f64) as f32;
                                    let (rect, _) = ui.allocate_exact_size(vec2(110.0 * s, 4.0), Sense::hover());
                                    ui.painter().rect_filled(rect, 2u8, alpha(t.border, 0.6));
                                    let mut fill = rect;
                                    fill.set_width((rect.width() * frac).max(4.0));
                                    let col = if sel { t.accent.c() } else { alpha(t.text_muted, 0.7) };
                                    ui.painter().rect_filled(fill, 2u8, col);
                                }
                            });
                        });
                    });
                }
                let outer = prepared.content_ui.min_rect() + prepared.frame.inner_margin;
                let hovered = !busy && ui.rect_contains_pointer(outer);
                prepared.frame.fill = if hovered { mix(t.surface, t.surface_alt, 0.75) } else { Color32::TRANSPARENT };
                prepared.end(ui);
                if sel {
                    let stripe = egui::Rect::from_min_size(outer.min + vec2(0.0, 8.0), vec2(3.0, (outer.height() - 16.0).max(4.0)));
                    ui.painter().rect_filled(stripe, 2u8, t.accent.c());
                }
            }
        });

        for (i, v) in toggles {
            self.set_selected(i, v);
        }
    }

    // Confirmation dialog before deleting
    fn confirm_modal(&mut self, ctx: &egui::Context, t: &Theme) {
        let Some(c) = &self.confirm else { return };
        let tr = self.tr.clone();
        let s = t.font_scale;
        let mut action: Option<bool> = None;
        let total: u64 = c.indices.iter().map(|&i| self.states[i].bytes()).sum();
        let user_items: Vec<&str> = c.indices.iter().filter(|&&i| ITEMS[i].user_content).map(|&i| ITEMS[i].rel).collect();

        let modal = egui::Modal::new(egui::Id::unique("confirm_delete"))
            .backdrop_color(Color32::from_black_alpha(150))
            .frame(Self::card(t).inner_margin(Margin::same(22)).corner_radius((t.corner_radius + 4.0) as u8))
            .show(ctx, |ui| {
                ui.set_width(460.0 * s.min(1.3));
                ui.label(RichText::new(tr.t("confirm.title")).font(semibold(21.0 * s)).color(t.text.c()));
                ui.add_space(2.0);
                ui.label(RichText::new(tr.t("confirm.text")).color(t.text_muted.c()));
                ui.add_space(10.0);
                Frame::new()
                    .fill(t.surface_alt.c())
                    .corner_radius(t.radius())
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                            for &i in &c.indices {
                                ui.horizontal(|ui| {
                                    Self::kind_icon(ui, ITEMS[i].kind, t);
                                    ui.label(RichText::new(ITEMS[i].rel).color(t.text.c()));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let txt = match &self.states[i] {
                                            ItemState::Found { link: true, .. } => tr.t("state.link").to_string(),
                                            st => tr.size(st.bytes()),
                                        };
                                        ui.label(RichText::new(txt).color(t.text_muted.c()));
                                    });
                                });
                            }
                        });
                    });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr.t("confirm.total")).font(semibold(15.0 * s)).color(t.text.c()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(tr.size(total)).font(semibold(15.0 * s)).color(t.text.c()));
                    });
                });
                if !user_items.is_empty() {
                    ui.add_space(8.0);
                    Frame::new()
                        .fill(alpha(t.warning, 0.12))
                        .stroke(Stroke::new(1.0, alpha(t.warning, 0.5)))
                        .corner_radius(t.radius())
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let warn = tr.f("confirm.user_content", &[("items", user_items.join(", "))]);
                            ui.label(RichText::new(format!("⚠  {warn}")).color(t.warning.c()));
                        });
                }
                ui.add_space(16.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let del = Button::new(RichText::new(tr.t("confirm.delete")).font(semibold(15.0 * s)).color(t.on(t.danger)))
                        .fill(t.danger.c())
                        .stroke(Stroke::NONE)
                        .min_size(vec2(170.0, 38.0));
                    if ui.add(del).clicked() {
                        action = Some(true);
                    }
                    if ui.add(Button::new(tr.t("confirm.cancel")).min_size(vec2(110.0, 38.0))).clicked() {
                        action = Some(false);
                    }
                });
            });

        if modal.should_close() && action.is_none() {
            action = Some(false);
        }
        match action {
            Some(true) => {
                if let Some(c) = self.confirm.take() {
                    self.start_delete(ctx, c);
                }
            }
            Some(false) => {
                self.confirm = None;
                self.status = (Tone::Info, txt("status.cancelled"));
            }
            None => {}
        }
    }

    // Result dialog after deleting
    fn report_modal(&mut self, ctx: &egui::Context, t: &Theme) {
        let Some(r) = &self.report else { return };
        let tr = self.tr.clone();
        let s = t.font_scale;
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::unique("report"))
            .backdrop_color(Color32::from_black_alpha(150))
            .frame(Self::card(t).inner_margin(Margin::same(22)).corner_radius((t.corner_radius + 4.0) as u8))
            .show(ctx, |ui| {
                ui.set_width(420.0 * s.min(1.3));
                let (icon, title, col) = if r.ok {
                    ("✔", tr.t("report.done"), t.success)
                } else {
                    ("⚠", tr.t("report.with_errors"), t.warning)
                };
                ui.label(RichText::new(format!("{icon}  {title}")).font(semibold(21.0 * s)).color(col.c()));
                ui.add_space(6.0);
                let summary = tr.f("report.summary", &[("count", r.deleted.to_string()), ("size", tr.size(r.freed))]);
                ui.label(RichText::new(summary).color(t.text.c()));
                if !r.problems.is_empty() {
                    ui.add_space(10.0);
                    Frame::new()
                        .fill(t.surface_alt.c())
                        .corner_radius(t.radius())
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                                for (name, msg) in &r.problems {
                                    ui.label(RichText::new(format!("• {name}: {}", msg.render(&tr))).color(t.danger.c()));
                                }
                            });
                        });
                }
                ui.add_space(16.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let ok = Button::new(RichText::new(tr.t("report.ok")).color(t.on(t.accent)))
                        .fill(t.accent.c())
                        .stroke(Stroke::NONE)
                        .min_size(vec2(100.0, 36.0));
                    if ui.add(ok).clicked() {
                        close = true;
                    }
                });
            });
        if close || modal.should_close() {
            self.report = None;
        }
    }
}

impl eframe::App for CleanerApp {
    // Draws the whole window every frame
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        self.sync_style(&ctx);

        if ctx.input(|i| i.key_pressed(egui::Key::F5)) && self.confirm.is_none() && self.report.is_none() {
            self.start_scan(&ctx, false);
        }

        let t = self.cfg.theme.clone();
        self.header(ui, &t);
        if self.show_settings {
            self.settings_panel(ui);
        }
        self.footer(ui, &t);

        egui::CentralPanel::default()
            .frame(Frame::new().fill(t.background.c()).inner_margin(Margin { left: 22, right: 22, top: 6, bottom: 10 }))
            .show(ui, |ui| {
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    ui.set_max_width((ui.available_width() - 14.0).max(200.0));
                    self.path_card(ui, &t);
                    ui.add_space(t.px(14.0));
                    self.toolbar(ui, &t);
                    ui.add_space(t.px(10.0));
                    self.item_list(ui, &t);
                    ui.add_space(8.0);
                    ui.label(RichText::new(self.tr.t("tip.user_content")).small().color(t.text_muted.c()));
                });
            });

        self.confirm_modal(&ctx, &t);
        self.report_modal(&ctx, &t);
        self.autosave(&ctx);
    }

    // Saves unsaved settings when the app closes
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.dirty_since.is_some() {
            self.save_now();
        }
    }
}
