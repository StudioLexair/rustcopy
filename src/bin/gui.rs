#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! The window. One screen, nothing hidden behind a menu: what to copy, where to, how, and what is
//! happening right now.
//!
//! Interface icons are drawn with lines and shapes; the window uses the official RustCopy artwork.
//! There is no icon font or emoji anywhere in the interface.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{
    self, Align, Align2, Color32, FontId, Layout, Margin, Pos2, Rect, Response, RichText, Rounding,
    Sense, Stroke, Vec2,
};
use rustcopy::feed::{Feed, Phase, Status};
use rustcopy::i18n::{self, Lang};
use rustcopy::plan::Policy;
use rustcopy::{detect, engine, journal, plan, progress::Reporter, util, verify::Verify};

// ---------------------------------------------------------------- palette

const BG: Color32 = Color32::from_rgb(0x09, 0x0D, 0x14);
const PANEL: Color32 = Color32::from_rgb(0x15, 0x1D, 0x29);
const PANEL_HI: Color32 = Color32::from_rgb(0x20, 0x2B, 0x3A);
const LINE: Color32 = Color32::from_rgb(0x34, 0x44, 0x5A);
const TEXT: Color32 = Color32::from_rgb(0xF1, 0xF5, 0xFC);
const MUTED: Color32 = Color32::from_rgb(0xA8, 0xB4, 0xC7);
const ACCENT: Color32 = Color32::from_rgb(0xFF, 0x5C, 0x38);
const ACCENT_SOFT: Color32 = Color32::from_rgb(0x3A, 0x1C, 0x16);
const OK: Color32 = Color32::from_rgb(0x35, 0xC0, 0x8A);
const WARN: Color32 = Color32::from_rgb(0xF0, 0xA9, 0x3B);
const ERR: Color32 = Color32::from_rgb(0xF2, 0x55, 0x5A);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Copy,
    Move,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MainView {
    Transfer,
    Explorer,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExplorerFilter {
    All,
    Files,
    Folders,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExplorerSort {
    Name,
    Size,
    Modified,
}

enum ExplorerAction {
    AddToTransfer(PathBuf),
    SetDestination(PathBuf),
    Open(PathBuf),
    CopyPath(PathBuf),
    Favorite(PathBuf),
    Rename(PathBuf),
}

// ---------------------------------------------------------------- main

fn main() -> eframe::Result<()> {
    let lang = Lang::detect();

    // Antes de abrir la ventana: lo que se hace desde el menú contextual del Explorador.
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.iter().any(|a| a == "--uninstall") {
        let _ = rustcopy::sysint::uninstall();
        rustcopy::sysint::remove_self_later();
        return Ok(());
    }
    if argv.iter().any(|a| a == "--install") {
        if let Ok(exe) = std::env::current_exe() {
            let _ = rustcopy::sysint::install(&exe, lang);
        }
        return Ok(());
    }
    if let Some(at) = argv.iter().position(|a| a == "--copy") {
        // «Copiar con RustCopy»: apunta lo elegido y se va sin molestar. Explorer llama una vez
        // por archivo seleccionado; queue_append los junta todos mientras lleguen seguidos.
        let paths: Vec<PathBuf> = argv[at + 1..]
            .iter()
            .filter(|a| !a.starts_with("--"))
            .map(PathBuf::from)
            .filter(|p| p.exists())
            .collect();
        let _ = rustcopy::sysint::queue_append(&paths);
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([940.0, 640.0])
            .with_title("RustCopy")
            .with_icon(Arc::new(icon())),
        ..Default::default()
    };
    eframe::run_native(
        "RustCopy",
        options,
        Box::new(move |cc| {
            style(&cc.egui_ctx);
            Ok(Box::new(App::new(lang)))
        }),
    )
}

fn style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = Color32::from_rgb(0x10, 0x16, 0x21);
    visuals.faint_bg_color = PANEL_HI;
    visuals.override_text_color = Some(TEXT);
    visuals.widgets.noninteractive.bg_fill = PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    visuals.widgets.inactive.weak_bg_fill = PANEL_HI;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, LINE);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x2B, 0x3A, 0x4E);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, MUTED);
    visuals.widgets.active.weak_bg_fill = ACCENT_SOFT;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.open.weak_bg_fill = Color32::from_rgb(0x2B, 0x3A, 0x4E);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.inactive.rounding = Rounding::same(8.0);
    visuals.widgets.hovered.rounding = Rounding::same(8.0);
    visuals.widgets.active.rounding = Rounding::same(8.0);
    visuals.selection.bg_fill = ACCENT_SOFT;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    ctx.set_visuals(visuals);
    let spacing = egui::style::Spacing {
        item_spacing: Vec2::new(8.0, 8.0),
        button_padding: Vec2::new(12.0, 7.0),
        ..Default::default()
    };
    ctx.style_mut(|s| {
        s.spacing = spacing;
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Heading, FontId::proportional(19.0));
    });
}

// ---------------------------------------------------------------- state

struct App {
    lang: Lang,
    sources: Vec<PathBuf>,
    dest: String,
    policy: Policy,
    verify: Verify,
    threads: usize,
    limit_bps: u64,
    journal_on: bool,
    mode: Mode,
    feed: Arc<Feed>,
    active_view: MainView,
    explorer_path: Option<PathBuf>,
    explorer_back: Vec<Option<PathBuf>>,
    explorer_forward: Vec<Option<PathBuf>>,
    explorer_address: String,
    explorer_entries: Vec<ExplorerEntry>,
    explorer_selected: HashSet<PathBuf>,
    explorer_query: String,
    explorer_new_folder: String,
    explorer_error: Option<String>,
    explorer_filter: ExplorerFilter,
    explorer_sort: ExplorerSort,
    explorer_favorites: Vec<PathBuf>,
    explorer_preview: Option<PathBuf>,
    explorer_preview_image: Option<(PathBuf, egui::TextureHandle)>,
    rename_target: Option<PathBuf>,
    rename_text: String,
    picker: Option<Picker>,
    rusty: Option<PathBuf>,
    updating: bool,
    update_msg: Option<(bool, String)>,
    update_rx: Option<std::sync::mpsc::Receiver<Result<rustcopy::update::Update, String>>>,
    /// `--go`: arranca sola en cuanto hay origen y destino.
    autostart: bool,
    /// `--include-system`: copiar también pagefile.sys, $RECYCLE.BIN y compañía.
    include_system: bool,
    /// Lo último que dijo instalar/desinstalar, para la barra de abajo.
    sys_msg: Option<(bool, String)>,
}

struct Picker {
    dir: PathBuf,
    /// Folders only when picking the destination.
    folders_only: bool,
    entries: Vec<Entry>,
    chosen: Vec<PathBuf>,
    error: Option<String>,
}

#[derive(Clone)]
struct Entry {
    path: PathBuf,
    is_dir: bool,
    size: u64,
    count: Option<usize>,
}

#[derive(Clone)]
struct ExplorerEntry {
    path: PathBuf,
    is_dir: bool,
    size: u64,
    modified: Option<std::time::SystemTime>,
    drive_space: Option<(u64, u64)>,
}

impl App {
    fn new(lang: Lang) -> Self {
        // Sin destino puesto a proposito: la ventana ensena la pista y el usuario elige.
        // (Antes salia la carpeta de datos del programa, que no es sitio para copias.)
        let dest = String::new();
        let mut app = App {
            lang,
            sources: Vec::new(),
            dest,
            policy: Policy::Ask,
            verify: Verify::Quick,
            threads: std::thread::available_parallelism().map(|n| n.get().clamp(1, 8)).unwrap_or(4),
            limit_bps: 0,
            journal_on: true,
            mode: Mode::Copy,
            feed: Arc::new(Feed::new()),
            active_view: MainView::Transfer,
            explorer_path: None,
            explorer_back: Vec::new(),
            explorer_forward: Vec::new(),
            explorer_address: String::new(),
            explorer_entries: Vec::new(),
            explorer_selected: HashSet::new(),
            explorer_query: String::new(),
            explorer_new_folder: String::new(),
            explorer_error: None,
            explorer_filter: ExplorerFilter::All,
            explorer_sort: ExplorerSort::Name,
            explorer_favorites: read_explorer_favorites(),
            explorer_preview: None,
            explorer_preview_image: None,
            rename_target: None,
            rename_text: String::new(),
            picker: None,
            rusty: detect::rustyfiles(),
            updating: false,
            update_msg: None,
            update_rx: None,
            autostart: false,
            include_system: false,
            sys_msg: None,
        };
        // Files dragged onto the exe in Explorer arrive as arguments. Tambien se puede
        // decir el destino y que empiece solo:
        //     RustCopy.exe "C:\fotos" --dest "D:\backup" --limit 20M --go
        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--dest" | "-d" => {
                    if let Some(dir) = it.next() {
                        app.dest = dir;
                    }
                }
                "--threads" | "-t" => {
                    if let Some(n) = it.next().and_then(|n| n.parse::<usize>().ok()) {
                        app.threads = n.clamp(1, 8);
                    }
                }
                "--limit" | "-l" => {
                    if let Some(v) = it.next() {
                        if let Ok(bps) = util::parse_size(&v) {
                            app.limit_bps = bps;
                        }
                    }
                }
                "--verify" => {
                    if let Some(v) = it.next() {
                        app.verify = match v.as_str() {
                            "full" => Verify::Full,
                            "none" => Verify::None,
                            _ => Verify::Quick,
                        };
                    }
                }
                "--go" | "-g" => app.autostart = true,
                "--include-system" => app.include_system = true,
                "--paste" | "-p" => {
                    // «Pegar con RustCopy»: lo que se copió antes + esta carpeta como destino.
                    if let Some(dir) = it.next() {
                        app.dest = dir;
                    }
                    app.sources = rustcopy::sysint::queue_read();
                }
                _ => {
                    let p = PathBuf::from(&arg);
                    if p.exists() && !app.sources.contains(&p) {
                        app.sources.push(p);
                    }
                }
            }
        }
        // Si había algo copiado con el menú contextual, aparece ya en la lista.
        if app.sources.is_empty() {
            let queued = rustcopy::sysint::queue_read();
            if !queued.is_empty() {
                app.sources = queued;
            }
        }
        app
    }

    /// Instalar (o quitar) el menú contextual y los accesos directos, desde la propia ventana.
    /// Es lo mismo que hace `RustCopy-Setup.exe`, sin tener que bajar el instalador si ya está
    /// el programa en la mano.
    fn install_button(&mut self, ui: &mut egui::Ui) {
        let installed = rustcopy::sysint::is_installed();
        let (label, icon, tint) = if installed {
            (self.t(i18n::Key::Uninstall), Icon::Trash, MUTED)
        } else {
            (self.t(i18n::Key::Install), Icon::Download, ACCENT)
        };
        if ghost_button(ui, "install", label, icon, tint).clicked() {
            let rep = if installed {
                let r = rustcopy::sysint::uninstall();
                rustcopy::sysint::remove_self_later();
                r
            } else {
                match std::env::current_exe() {
                    Ok(exe) => rustcopy::sysint::install(&exe, self.lang),
                    Err(e) => {
                        self.sys_msg = Some((false, format!("{e}")));
                        return;
                    }
                }
            };
            let bad = rep.failures();
            let msg = if installed {
                self.t(i18n::Key::UninstallDone).to_string()
            } else if bad == 0 {
                self.t(i18n::Key::InstallDone).to_string()
            } else {
                format!("{}: {bad}", self.t(i18n::Key::Install))
            };
            self.sys_msg = Some((bad == 0, msg));
        }
    }

    fn t(&self, key: i18n::Key) -> &'static str {
        key.text(self.lang)
    }

    fn busy(&self) -> bool {
        self.feed.is_running()
    }

    fn start(&mut self, mode: Mode) {
        if self.busy() || self.sources.is_empty() || self.dest.trim().is_empty() {
            return;
        }
        let dest = PathBuf::from(self.dest.trim());
        if std::fs::create_dir_all(&dest).is_err() {
            self.feed.set_message(format!("{}", dest.display()));
            self.feed.set_phase(Phase::Failed);
            return;
        }

        self.mode = mode;
        self.feed.reset();
        let feed = self.feed.clone();
        let sources = self.sources.clone();
        let policy = self.policy;
        let verify = self.verify;
        let threads = self.threads;
        let limit = self.limit_bps;
        let move_mode = mode == Mode::Move;
        let journal_on = self.journal_on;
        let include_system = self.include_system;
        // Ya está en marcha: la cola del menú contextual deja de hacer falta.
        rustcopy::sysint::queue_clear();

        std::thread::spawn(move || {
            let mut asker = plan::ConsoleAsker::new();
            let job = match plan::build_with(&sources, &dest, policy, &mut asker, include_system) {
                Ok(j) => j,
                Err(e) => {
                    feed.set_message(e);
                    feed.set_phase(Phase::Failed);
                    return;
                }
            };
            if job.pairs.is_empty() && job.dirs.is_empty() {
                feed.set_message(match policy {
                    Policy::Skip => "(todos omitidos)".to_string(),
                    _ => "(nada que copiar)".to_string(),
                });
                feed.set_phase(Phase::Failed);
                return;
            }

            let rep = Reporter::with_feed(feed.clone(), job.total);
            rep.plan(
                job.pairs.len(),
                job.total,
                job.skipped,
                job.missing.len(),
                job.dirs.len(),
                match verify {
                    Verify::None => "none",
                    Verify::Quick => "quick",
                    Verify::Full => "full",
                },
            );

            let journal_dir = util::data_dir().join("jobs");
            let made = if journal_on {
                journal::Journal::create(
                    &journal_dir,
                    if move_mode { "mv" } else { "cp" },
                    &dest,
                    &job.pairs,
                )
                .ok()
            } else {
                None
            };
            let journal = Mutex::new(made);
            let results = Mutex::new(None);

            let mut opts = engine::Options::new(threads, verify, limit, move_mode);
            opts.cancel = feed.cancel.clone();
            opts.paused = feed.paused.clone();

            let outcome = engine::run(&job, &opts, &rep, &journal, &results, HashSet::new());
            if move_mode {
                engine::tidy_sources(&job);
            }
            rep.end(outcome.copied, outcome.failed, outcome.skipped, None);
            drop(opts);
        });
    }

    fn add(&mut self, p: PathBuf) {
        if !self.sources.contains(&p) {
            self.sources.push(p);
        }
    }

    fn size_of(&self) -> u64 {
        self.sources
            .iter()
            .map(|p| std::fs::metadata(p).map(|m| if m.is_dir() { dir_size(p, 0) } else { m.len() }).unwrap_or(0))
            .sum()
    }
}

// ---------------------------------------------------------------- drawing

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.autostart && !self.sources.is_empty() && !self.dest.trim().is_empty() {
            self.autostart = false;
            self.start(Mode::Copy);
        }
        if self.busy() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
        // The update answer arrives on its own thread.
        if let Some(rx) = &self.update_rx {
            match rx.try_recv() {
                Ok(Ok(u)) => {
                    self.updating = false;
                    self.update_msg = Some(if u.newer {
                        (true, format!("{} {}  ({})", self.t(i18n::Key::UpdateAvailable), u.latest, u.url))
                    } else {
                        (false, self.t(i18n::Key::UpToDate).to_string())
                    });
                    self.update_rx = None;
                }
                Ok(Err(e)) => {
                    self.updating = false;
                    self.update_msg = Some((false, e));
                    self.update_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.updating = false;
                    self.update_rx = None;
                }
            }
        }
        // Dropping files or folders on the window.
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        for p in dropped {
            self.add(p);
        }

        egui::TopBottomPanel::top("bar")
            .frame(egui::Frame::none().fill(PANEL).inner_margin(Margin::symmetric(18.0, 12.0)))
            .show(ctx, |ui| self.top_bar(ui));

        egui::TopBottomPanel::bottom("foot")
            .frame(egui::Frame::none().fill(PANEL).inner_margin(Margin::symmetric(18.0, 8.0)))
            .show(ctx, |ui| self.footer(ui));

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG).inner_margin(Margin::same(18.0)))
            .show(ctx, |ui| {
                if self.active_view == MainView::Explorer {
                    self.explorer_panel(ui);
                } else {
                    ui.horizontal_top(|ui| {
                        let total = ui.available_width();
                        let left = (total * 0.42).max(320.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(left, ui.available_height()),
                            Layout::top_down(Align::Min),
                            |ui| self.sources_panel(ui),
                        );
                        ui.add_space(14.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(ui.available_width(), ui.available_height()),
                            Layout::top_down(Align::Min),
                            |ui| self.dest_panel(ui),
                        );
                    });
                }
            });

        if self.picker.is_some() {
            self.picker_window(ctx);
        }
    }
}

impl App {
    fn refresh_explorer(&mut self) {
        self.explorer_entries.clear();
        self.explorer_selected.clear();
        self.explorer_preview = None;
        self.explorer_preview_image = None;
        self.explorer_error = None;
        if let Some(dir) = self.explorer_path.clone() {
            self.explorer_address = dir.display().to_string();
            match std::fs::read_dir(&dir) {
                Ok(items) => {
                    for item in items.flatten() {
                        let path = item.path();
                        let Ok(meta) = item.metadata() else { continue };
                        self.explorer_entries.push(ExplorerEntry {
                            path,
                            is_dir: meta.is_dir(),
                            size: if meta.is_dir() { 0 } else { meta.len() },
                            modified: meta.modified().ok(),
                            drive_space: None,
                        });
                    }
                }
                Err(error) => self.explorer_error = Some(format!("{}: {error}", dir.display())),
            }
        } else {
            self.explorer_address = self.t(i18n::Key::ThisPC).to_string();
            #[cfg(windows)]
            let roots: Vec<PathBuf> = ('A'..='Z')
                .map(|letter| PathBuf::from(format!("{letter}:\\")))
                .filter(|path| path.is_dir())
                .collect();
            #[cfg(not(windows))]
            let roots: Vec<PathBuf> = vec![PathBuf::from("/")];
            for path in roots {
                self.explorer_entries.push(ExplorerEntry {
                    drive_space: disk_space(&path),
                    path,
                    is_dir: true,
                    size: 0,
                    modified: None,
                });
            }
        }
        self.explorer_entries.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| file_name(&a.path).to_lowercase().cmp(&file_name(&b.path).to_lowercase()))
        });
    }

    fn navigate_explorer(&mut self, path: Option<PathBuf>) {
        if self.explorer_path != path {
            self.explorer_back.push(self.explorer_path.clone());
            if self.explorer_back.len() > 40 {
                self.explorer_back.remove(0);
            }
            self.explorer_forward.clear();
            self.explorer_path = path;
            self.refresh_explorer();
        }
    }

    fn explorer_back(&mut self) {
        if let Some(path) = self.explorer_back.pop() {
            self.explorer_forward.push(self.explorer_path.clone());
            self.explorer_path = path;
            self.refresh_explorer();
        }
    }

    fn explorer_forward(&mut self) {
        if let Some(path) = self.explorer_forward.pop() {
            self.explorer_back.push(self.explorer_path.clone());
            self.explorer_path = path;
            self.refresh_explorer();
        }
    }

    fn toggle_explorer_favorite(&mut self, path: PathBuf) {
        if self.explorer_favorites.contains(&path) {
            self.explorer_favorites.retain(|saved| saved != &path);
        } else if path.is_dir() {
            self.explorer_favorites.push(path);
        }
        let file = util::data_dir().join("favorites.txt");
        if let Some(parent) = file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let body = self.explorer_favorites.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n");
        let _ = std::fs::write(file, body);
    }

    fn apply_explorer_rename(&mut self) {
        let Some(old_path) = self.rename_target.clone() else { return };
        let name = self.rename_text.trim();
        let name_path = Path::new(name);
        let has_windows_invalid_char = name.chars().any(|ch| {
            ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        });
        let is_reserved_windows_name = name
            .split('.')
            .next()
            .map(|stem| {
                let stem = stem.to_ascii_uppercase();
                matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                    || (stem.len() == 4
                        && (stem.starts_with("COM") || stem.starts_with("LPT"))
                        && stem.as_bytes()[3].is_ascii_digit()
                        && stem.as_bytes()[3] != b'0')
            })
            .unwrap_or(false);
        if name.is_empty()
            || name_path.components().count() != 1
            || name == "."
            || name == ".."
            || name.ends_with(' ')
            || name.ends_with('.')
            || has_windows_invalid_char
            || is_reserved_windows_name
        {
            self.explorer_error = Some("Escribe un nombre válido para Windows, sin rutas ni caracteres reservados.".into());
            return;
        }
        let Some(parent) = old_path.parent() else { return };
        let new_path = parent.join(name);
        if new_path.exists() {
            self.explorer_error = Some(format!("Ya existe: {}", new_path.display()));
            return;
        }
        match std::fs::rename(&old_path, &new_path) {
            Ok(()) => {
                self.rename_target = None;
                self.rename_text.clear();
                self.explorer_error = None;
                self.refresh_explorer();
            }
            Err(error) => self.explorer_error = Some(format!("{}: {error}", old_path.display())),
        }
    }

    fn explorer_panel(&mut self, ui: &mut egui::Ui) {
        let new_folder_hint = self.t(i18n::Key::NewFolder).to_string();
        let add_action_label = self.t(i18n::Key::AddSelection).to_string();
        let destination_action_label = self.t(i18n::Key::SetDestination).to_string();
        let open_action_label = self.t(i18n::Key::OpenItem).to_string();
        let copy_path_label = self.t(i18n::Key::CopyPath).to_string();
        let favorite_action_label = self.t(i18n::Key::AddFavorite).to_string();
        let rename_action_label = self.t(i18n::Key::Rename).to_string();
        card(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.add_enabled(!self.explorer_back.is_empty(), egui::Button::new(self.t(i18n::Key::Back))).clicked() {
                    self.explorer_back();
                }
                if ui.add_enabled(!self.explorer_forward.is_empty(), egui::Button::new(self.t(i18n::Key::Forward))).clicked() {
                    self.explorer_forward();
                }
                if outline_button(ui, "this-pc", self.t(i18n::Key::ThisPC), Icon::FolderOpen).clicked() {
                    self.navigate_explorer(None);
                }
                if outline_button(ui, "up", self.t(i18n::Key::Up), Icon::ArrowUp).clicked() {
                    let parent = self.explorer_path.as_ref().and_then(|p| p.parent()).map(Path::to_path_buf);
                    self.navigate_explorer(parent);
                }
                if outline_button(ui, "refresh-explorer", self.t(i18n::Key::Refresh), Icon::Download).clicked() {
                    self.refresh_explorer();
                }
                ui.add_space(4.0);
                let address_width = (ui.available_width() - 58.0).max(150.0);
                ui.add_sized(Vec2::new(address_width, 32.0), egui::TextEdit::singleline(&mut self.explorer_address));
                if ui.button(RichText::new(self.t(i18n::Key::Choose)).color(TEXT)).clicked() {
                    let text = self.explorer_address.trim().to_string();
                    if text.eq_ignore_ascii_case(self.t(i18n::Key::ThisPC)) || text.is_empty() {
                        self.navigate_explorer(None);
                    } else {
                        let path = PathBuf::from(text);
                        if path.is_dir() {
                            self.navigate_explorer(Some(path));
                        } else {
                            self.explorer_error = Some(format!("No se encuentra la carpeta: {}", path.display()));
                        }
                    }
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.t(i18n::Key::SearchFiles)).size(12.0).color(MUTED));
                ui.add_sized(Vec2::new(ui.available_width(), 32.0), egui::TextEdit::singleline(&mut self.explorer_query));
            });
            ui.horizontal(|ui| {
                let sort_name = self.t(i18n::Key::SortName).to_string();
                let sort_size = self.t(i18n::Key::SortSize).to_string();
                let sort_modified = self.t(i18n::Key::SortModified).to_string();
                let sort_label = match self.explorer_sort {
                    ExplorerSort::Name => sort_name.as_str(),
                    ExplorerSort::Size => sort_size.as_str(),
                    ExplorerSort::Modified => sort_modified.as_str(),
                };
                ui.label(RichText::new(self.t(i18n::Key::SortBy)).size(11.5).color(MUTED));
                egui::ComboBox::new("explorer-sort", "")
                    .selected_text(sort_label)
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.explorer_sort, ExplorerSort::Name, sort_name);
                        ui.selectable_value(&mut self.explorer_sort, ExplorerSort::Size, sort_size);
                        ui.selectable_value(&mut self.explorer_sort, ExplorerSort::Modified, sort_modified);
                    });
                ui.add_space(8.0);
                let all = self.t(i18n::Key::AllItems);
                let folders = self.t(i18n::Key::FoldersOnly);
                let files = self.t(i18n::Key::FilesOnly);
                if segment(ui, all, self.explorer_filter == ExplorerFilter::All).clicked() {
                    self.explorer_filter = ExplorerFilter::All;
                }
                if segment(ui, folders, self.explorer_filter == ExplorerFilter::Folders).clicked() {
                    self.explorer_filter = ExplorerFilter::Folders;
                }
                if segment(ui, files, self.explorer_filter == ExplorerFilter::Files).clicked() {
                    self.explorer_filter = ExplorerFilter::Files;
                }
                if let Some(path) = self.explorer_path.clone() {
                    if outline_button(ui, "favorite-current", self.t(i18n::Key::AddFavorite), Icon::Plus).clicked() {
                        self.toggle_explorer_favorite(path);
                    }
                }
            });
            if !self.explorer_favorites.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(self.t(i18n::Key::Favorites)).size(11.5).color(MUTED));
                    for path in self.explorer_favorites.clone() {
                        let label = file_name(&path);
                        if ui.small_button(RichText::new(short(&label, 28)).color(TEXT)).clicked() {
                            self.navigate_explorer(Some(path.clone()));
                        }
                        if ui.small_button("×").clicked() {
                            self.toggle_explorer_favorite(path);
                        }
                    }
                });
            }
            if let Some(error) = &self.explorer_error {
                ui.label(RichText::new(error).size(12.0).color(ERR));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.explorer_address.as_str()).size(13.0).strong().color(TEXT));
                if let Some(path) = &self.explorer_path {
                    if let Some((available, total)) = disk_space(path) {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(format!("{} {} / {}", util::human(available), self.t(i18n::Key::FreeSpace), util::human(total)))
                                .size(11.5)
                                .color(MUTED));
                        });
                    }
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.t(i18n::Key::Name)).size(11.5).color(MUTED));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(self.t(i18n::Key::SizeModified)).size(11.5).color(MUTED));
                });
            });

            let query = self.explorer_query.to_lowercase();
            let mut rows: Vec<ExplorerEntry> = self.explorer_entries.iter()
                .filter(|entry| query.is_empty() || file_name(&entry.path).to_lowercase().contains(&query))
                .filter(|entry| match self.explorer_filter {
                    ExplorerFilter::All => true,
                    ExplorerFilter::Files => !entry.is_dir,
                    ExplorerFilter::Folders => entry.is_dir,
                })
                .cloned()
                .collect();
            rows.sort_by(|a, b| {
                b.is_dir.cmp(&a.is_dir).then_with(|| match self.explorer_sort {
                    ExplorerSort::Name => file_name(&a.path).to_lowercase().cmp(&file_name(&b.path).to_lowercase()),
                    ExplorerSort::Size => b.size.cmp(&a.size),
                    ExplorerSort::Modified => b.modified.cmp(&a.modified),
                })
            });
            if !ui.ctx().wants_keyboard_input() {
                let (select_all, go_back, go_forward, enter) = ui.input(|i| (
                    i.modifiers.ctrl && i.key_pressed(egui::Key::A),
                    i.modifiers.alt && i.key_pressed(egui::Key::ArrowLeft),
                    i.modifiers.alt && i.key_pressed(egui::Key::ArrowRight),
                    i.key_pressed(egui::Key::Enter),
                ));
                if select_all {
                    self.explorer_selected = rows.iter().map(|entry| entry.path.clone()).collect();
                }
                if go_back { self.explorer_back(); }
                if go_forward { self.explorer_forward(); }
                if enter && self.explorer_selected.len() == 1 {
                    if let Some(path) = self.explorer_selected.iter().next().cloned() {
                        if path.is_dir() { self.navigate_explorer(Some(path)); } else { open_default(&path); }
                    }
                }
            }
            let mut open_path = None;
            let mut clicked_path = None;
            let mut ctrl_click = false;
            let mut context_action = None;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for entry in &rows {
                    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
                    let selected = self.explorer_selected.contains(&entry.path);
                    if selected {
                        ui.painter().rect_filled(rect, Rounding::same(7.0), ACCENT_SOFT);
                    } else if response.hovered() {
                        ui.painter().rect_filled(rect, Rounding::same(7.0), PANEL_HI);
                    }
                    let badge_rect = Rect::from_min_size(Pos2::new(rect.min.x + 7.0, rect.min.y + 8.0), Vec2::new(26.0, 22.0));
                    if entry.is_dir {
                        draw(ui.painter(), badge_rect.shrink(4.0), Icon::FolderOpen, ACCENT, 1.5);
                    } else {
                        draw_file_badge(ui.painter(), badge_rect, &entry.path);
                    }
                    let name = file_name(&entry.path);
                    ui.painter().text(
                        Pos2::new(badge_rect.max.x + 8.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        short(&name, 64),
                        FontId::proportional(12.5),
                        TEXT,
                    );
                    let details = if let Some((free, total)) = entry.drive_space {
                        format!("{} {} / {}", util::human(free), self.t(i18n::Key::FreeSpace), util::human(total))
                    } else if !entry.is_dir {
                        let age = entry.modified.map(|time| format_age(time, self.lang)).unwrap_or_default();
                        format!("{}  ·  {}", util::human(entry.size), age)
                    } else {
                        self.t(i18n::Key::Folder).to_string()
                    };
                    ui.painter().text(
                        Pos2::new(rect.max.x - 10.0, rect.center().y),
                        Align2::RIGHT_CENTER,
                        details,
                        FontId::proportional(10.5),
                        MUTED,
                    );
                    if response.clicked() {
                        clicked_path = Some(entry.path.clone());
                        ctrl_click = ui.input(|i| i.modifiers.ctrl);
                    }
                    if response.double_clicked() {
                        if entry.is_dir {
                            open_path = Some(entry.path.clone());
                        } else {
                            open_default(&entry.path);
                        }
                    }
                    response.context_menu(|ui| {
                        if ui.button(&add_action_label).clicked() {
                            context_action = Some(ExplorerAction::AddToTransfer(entry.path.clone()));
                            ui.close_menu();
                        }
                        if entry.is_dir && ui.button(&destination_action_label).clicked() {
                            context_action = Some(ExplorerAction::SetDestination(entry.path.clone()));
                            ui.close_menu();
                        }
                        if ui.button(&open_action_label).clicked() {
                            context_action = Some(ExplorerAction::Open(entry.path.clone()));
                            ui.close_menu();
                        }
                        if ui.button(&copy_path_label).clicked() {
                            context_action = Some(ExplorerAction::CopyPath(entry.path.clone()));
                            ui.close_menu();
                        }
                        if entry.is_dir && ui.button(&favorite_action_label).clicked() {
                            context_action = Some(ExplorerAction::Favorite(entry.path.clone()));
                            ui.close_menu();
                        }
                        if ui.button(&rename_action_label).clicked() {
                            context_action = Some(ExplorerAction::Rename(entry.path.clone()));
                            ui.close_menu();
                        }
                    });
                }
            });
            if let Some(path) = open_path {
                self.navigate_explorer(Some(path));
            } else if let Some(path) = clicked_path {
                let next_preview = (!path.is_dir()).then(|| path.clone());
                if self.explorer_preview != next_preview {
                    self.explorer_preview_image = None;
                }
                self.explorer_preview = next_preview;
                if ctrl_click {
                    if !self.explorer_selected.insert(path.clone()) {
                        self.explorer_selected.remove(&path);
                    }
                } else {
                    self.explorer_selected.clear();
                    self.explorer_selected.insert(path);
                }
            }
            if let Some(action) = context_action {
                match action {
                    ExplorerAction::AddToTransfer(path) => {
                        self.add(path);
                        self.active_view = MainView::Transfer;
                    }
                    ExplorerAction::SetDestination(path) => {
                        self.dest = path.display().to_string();
                        self.active_view = MainView::Transfer;
                    }
                    ExplorerAction::Open(path) => {
                        if path.is_dir() {
                            self.navigate_explorer(Some(path));
                        } else {
                            open_default(&path);
                        }
                    }
                    ExplorerAction::CopyPath(path) => {
                        ui.output_mut(|o| o.copied_text = path.display().to_string());
                    }
                    ExplorerAction::Favorite(path) => self.toggle_explorer_favorite(path),
                    ExplorerAction::Rename(path) => {
                        self.rename_text = file_name(&path);
                        self.rename_target = Some(path);
                    }
                }
            }

            if let Some(path) = self.explorer_preview.clone() {
                if path.is_file() {
                    if is_image_file(&path)
                        && self.explorer_preview_image.as_ref().map(|(cached, _)| cached != &path).unwrap_or(true)
                    {
                        self.explorer_preview_image = load_image_preview(ui.ctx(), &path).map(|texture| (path.clone(), texture));
                    }
                    let texture = self.explorer_preview_image.as_ref()
                        .filter(|(cached, _)| cached == &path)
                        .map(|(_, texture)| texture);
                    explorer_preview_panel(ui, &path, self.lang, texture);
                }
            }

            ui.separator();
            ui.horizontal(|ui| {
                let selected_count = self.explorer_selected.len();
                ui.label(RichText::new(format!("{selected_count} {}", self.t(i18n::Key::Selected))).size(11.5).color(MUTED));
                if outline_button(ui, "add-selection", self.t(i18n::Key::AddSelection), Icon::Plus).clicked() {
                    let chosen: Vec<_> = self.explorer_selected.iter().cloned().collect();
                    for path in chosen { self.add(path); }
                    self.active_view = MainView::Transfer;
                }
                if outline_button(ui, "set-destination", self.t(i18n::Key::SetDestination), Icon::FolderOpen).clicked() {
                    let selected_dir = self.explorer_selected.iter().find(|p| p.is_dir()).cloned();
                    let target = selected_dir.or_else(|| self.explorer_path.clone());
                    if let Some(path) = target {
                        self.dest = path.display().to_string();
                        self.active_view = MainView::Transfer;
                    }
                }
                ui.add_sized(Vec2::new(150.0, 32.0), egui::TextEdit::singleline(&mut self.explorer_new_folder)
                    .hint_text(new_folder_hint.as_str()));
                if outline_button(ui, "make-folder", self.t(i18n::Key::NewFolder), Icon::FolderPlus).clicked() {
                    let name = self.explorer_new_folder.trim().to_string();
                    let parent = self.explorer_path.clone().filter(|_| !name.is_empty());
                    if let Some(parent) = parent {
                        let path = parent.join(name);
                        match std::fs::create_dir(&path) {
                            Ok(()) => {
                                self.explorer_new_folder.clear();
                                self.refresh_explorer();
                            }
                            Err(error) => self.explorer_error = Some(format!("{}: {error}", path.display())),
                        }
                    }
                }
                if outline_button(ui, "open-location", self.t(i18n::Key::OpenFolder), Icon::FolderOpen).clicked() {
                    if let Some(path) = &self.explorer_path { open_in_explorer(path); }
                }
            });
        });

        if let Some(target) = self.rename_target.clone() {
            let title = self.t(i18n::Key::Rename).to_string();
            let apply_label = self.t(i18n::Key::Apply).to_string();
            let cancel_label = self.t(i18n::Key::Cancel).to_string();
            let location = target.display().to_string();
            let ctx = ui.ctx().clone();
            egui::Window::new(title)
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(&ctx, |ui| {
                    ui.label(RichText::new(location).size(11.0).color(MUTED));
                    ui.add(egui::TextEdit::singleline(&mut self.rename_text).desired_width(320.0));
                    ui.horizontal(|ui| {
                        if ui.button(&apply_label).clicked() {
                            self.apply_explorer_rename();
                        }
                        if ui.button(&cancel_label).clicked() {
                            self.rename_target = None;
                            self.rename_text.clear();
                        }
                    });
                });
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            // logo: a rounded square with two arrows, drawn here and used as the window icon too
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
            logo(ui.painter(), rect);
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.label(RichText::new("RustCopy").size(19.0).strong().color(TEXT));
                ui.label(
                    RichText::new(format!("v{}  ·  {}", env!("CARGO_PKG_VERSION"), self.t(i18n::Key::Tagline)))
                        .size(11.5)
                        .color(MUTED),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if segment(ui, self.t(i18n::Key::Explorer), self.active_view == MainView::Explorer).clicked() {
                    self.active_view = MainView::Explorer;
                    if self.explorer_entries.is_empty() {
                        self.refresh_explorer();
                    }
                }
                if segment(ui, self.t(i18n::Key::Transfer), self.active_view == MainView::Transfer).clicked() {
                    self.active_view = MainView::Transfer;
                }
                egui::ComboBox::new("lang", "")
                    .selected_text(RichText::new(self.lang.name()).size(12.5).color(MUTED))
                    .width(112.0)
                    .show_ui(ui, |ui| {
                        for l in i18n::ALL {
                            if ui.selectable_label(self.lang == l, l.name()).clicked() {
                                self.lang = l;
                            }
                        }
                    });
                self.install_button(ui);
                if let Some((ok, msg)) = &self.sys_msg {
                    ui.label(RichText::new(msg).size(11.5).color(if *ok { OK } else { ERR }));
                }

                if ghost_button(ui, "upd", self.t(i18n::Key::CheckUpdates), Icon::Download, MUTED).clicked() {
                    self.updating = true;
                    self.update_msg = None;
                    let current = env!("CARGO_PKG_VERSION").to_string();
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let _ = tx.send(rustcopy::update::check(&current));
                    });
                    self.update_rx = Some(rx);
                }
                if let Some((newer, msg)) = &self.update_msg {
                    let color = if *newer { OK } else { MUTED };
                    ui.label(RichText::new(msg).size(11.5).color(color));
                } else if self.updating {
                    ui.label(RichText::new(self.t(i18n::Key::Checking)).size(11.5).color(MUTED));
                }

                if let Some(path) = &self.rusty {
                    let tip = format!(
                        "{}\n\n{}\n{}",
                        self.t(i18n::Key::RustyfilesFound),
                        self.t(i18n::Key::RustyfilesHow),
                        path.display()
                    );
                    let resp = chip(ui, "rustyfiles", "rustyfiles", OK);
                    if resp.clicked() {
                        ui.output_mut(|o| o.copied_text = path.display().to_string());
                    }
                    resp.on_hover_text(tip);
                }
            });
        });
    }

    fn sources_panel(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.t(i18n::Key::Sources)).size(15.0).strong().color(TEXT));
                ui.label(
                    RichText::new(format!("{} · {}", self.sources.len(), util::human(self.size_of())))
                        .size(11.5)
                        .color(MUTED),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ghost_button(ui, "clear", "", Icon::Trash, MUTED).clicked() {
                        self.sources.clear();
                    }
                    if ghost_button(ui, "addfolder", self.t(i18n::Key::AddFolder), Icon::FolderPlus, MUTED).clicked() {
                        self.open_picker(false);
                    }
                    if ghost_button(ui, "addfiles", self.t(i18n::Key::AddFiles), Icon::Plus, MUTED).clicked() {
                        self.open_picker(true);
                    }
                });
            });
            ui.add_space(8.0);

            let height = ui.available_height() - 4.0;
            egui::Frame::none()
                .fill(PANEL)
                .rounding(Rounding::same(12.0))
                .stroke(Stroke::new(1.0_f32, LINE))
                .inner_margin(Margin::same(10.0))
                .show(ui, |ui| {
                    ui.set_min_height(height);
                    if self.sources.is_empty() {
                        drop_zone(ui, self.t(i18n::Key::DropHint), self.t(i18n::Key::Empty));
                        return;
                    }
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        let mut remove = None;
                        for (i, path) in self.sources.iter().enumerate() {
                            if source_row(ui, i, path, self.lang).clicked() {
                                remove = Some(i);
                            }
                        }
                        if let Some(i) = remove {
                            self.sources.remove(i);
                        }
                    });
                });
        });
    }

    fn dest_panel(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.label(RichText::new(self.t(i18n::Key::Destination)).size(15.0).strong().color(TEXT));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let w = ui.available_width() - 108.0;
                egui::Frame::none()
                    .fill(Color32::from_rgb(0x0E, 0x12, 0x1A))
                    .rounding(Rounding::same(9.0))
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .inner_margin(Margin::symmetric(10.0, 8.0))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.dest)
                                .desired_width(w)
                                .frame(false)
                                .hint_text("D:\\copia"),
                        );
                    });
                if outline_button(ui, "pick", self.t(i18n::Key::Choose), Icon::FolderOpen).clicked() {
                    self.open_picker(false);
                }
            });

            ui.add_space(12.0);
            ui.label(RichText::new(self.t(i18n::Key::Options)).size(12.0).color(MUTED));
            ui.add_space(2.0);

            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    label_small(ui, self.t(i18n::Key::Conflict));
                    egui::ComboBox::new("policy", "")
                        .selected_text(policy_name(self.lang, self.policy))
                        .width(196.0)
                        .show_ui(ui, |ui| {
                            for p in [
                                Policy::Ask,
                                Policy::Overwrite,
                                Policy::Skip,
                                Policy::KeepBoth,
                                Policy::Newer,
                                Policy::Smaller,
                            ] {
                                if ui.selectable_label(self.policy == p, policy_name(self.lang, p)).clicked() {
                                    self.policy = p;
                                }
                            }
                        });
                });
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    label_small(ui, self.t(i18n::Key::Limit));
                    egui::ComboBox::new("limit", "")
                        .selected_text(limit_name(self.lang, self.limit_bps))
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            for (bps, name) in limits(self.lang) {
                                if ui.selectable_label(self.limit_bps == bps, name).clicked() {
                                    self.limit_bps = bps;
                                }
                            }
                        });
                });
            });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                label_small(ui, self.t(i18n::Key::Verify));
                ui.add_space(6.0);
                for (v, key) in [
                    (Verify::None, i18n::Key::VerifyNone),
                    (Verify::Quick, i18n::Key::VerifyQuick),
                    (Verify::Full, i18n::Key::VerifyFull),
                ] {
                    if segment(ui, self.t(key), self.verify == v).clicked() {
                        self.verify = v;
                    }
                }
            });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                label_small(ui, self.t(i18n::Key::Threads));
                ui.add(egui::Slider::new(&mut self.threads, 1..=8).show_value(true));
                ui.add_space(16.0);
                label_small(ui, self.t(i18n::Key::Journal));
                ui.checkbox(&mut self.journal_on, "");
            });

            ui.add_space(14.0);
            self.actions(ui);
            ui.add_space(12.0);
            self.progress(ui);
        });
    }

    fn actions(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let busy = self.busy();
            let ready = !self.sources.is_empty() && !self.dest.trim().is_empty();
            if !busy {
                let copy = primary_button(ui, "copy", self.t(i18n::Key::Copy), Icon::Copy, ready);
                if copy.clicked() && ready {
                    self.start(Mode::Copy);
                }
                let mv = outline_button(ui, "move", self.t(i18n::Key::Move), Icon::Move);
                if mv.clicked() && ready {
                    self.start(Mode::Move);
                }
            } else {
                let paused = self.feed.paused.load(Ordering::Relaxed);
                let label = if paused { self.t(i18n::Key::Resume) } else { self.t(i18n::Key::Pause) };
                let icon = if paused { Icon::Play } else { Icon::Pause };
                if outline_button(ui, "pause", label, icon).clicked() {
                    let now = self.feed.paused.load(Ordering::Relaxed);
                    self.feed.paused.store(!now, Ordering::Relaxed);
                }
                let cancel = danger_button(ui, "cancel", self.t(i18n::Key::Cancel), Icon::X);
                if cancel.clicked() {
                    self.feed.cancel.store(true, Ordering::Relaxed);
                    self.feed.paused.store(false, Ordering::Relaxed);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !self.busy()
                    && !self.dest.trim().is_empty()
                    && ghost_button(ui, "open", self.t(i18n::Key::OpenDest), Icon::FolderOpen, MUTED).clicked()
                {
                    open_in_explorer(Path::new(self.dest.trim()));
                }
            });
        });
    }

    fn progress(&mut self, ui: &mut egui::Ui) {
        let feed = self.feed.clone();
        let phase = feed.phase();
        let frac = feed.fraction();
        let done = feed.done_bytes();
        let total = feed.total_bytes();

        egui::Frame::none()
            .fill(PANEL_HI)
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin::same(14.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (state, color) = match phase {
                        Phase::Idle => (self.t(i18n::Key::Ready).to_string(), MUTED),
                        Phase::Planning => (self.t(i18n::Key::Working).to_string(), MUTED),
                        Phase::Working => {
                            if feed.paused.load(Ordering::Relaxed) {
                                (self.t(i18n::Key::Paused).to_string(), WARN)
                            } else if self.mode == Mode::Move {
                                (self.t(i18n::Key::Moving).to_string(), ACCENT)
                            } else {
                                (self.t(i18n::Key::Working).to_string(), ACCENT)
                            }
                        }
                        Phase::Done => (self.t(i18n::Key::FinishedOk).to_string(), OK),
                        Phase::Failed => (self.t(i18n::Key::FinishedBad).to_string(), ERR),
                    };
                    ui.label(RichText::new(state).size(13.0).strong().color(color));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{:.0}%", frac * 100.0))
                                .size(22.0)
                                .strong()
                                .color(TEXT),
                        );
                    });
                });

                ui.add_space(6.0);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 10.0), Sense::hover());
                ui.painter().rect_filled(rect, Rounding::same(6.0), Color32::from_rgb(0x0C, 0x10, 0x18));
                if frac > 0.0 {
                    let mut bar = rect;
                    bar.set_width((rect.width() * frac).max(6.0));
                    ui.painter().rect_filled(bar, Rounding::same(6.0), ACCENT);
                    let glow = Rect::from_min_size(
                        Pos2::new(bar.max.x - 3.0, bar.min.y),
                        Vec2::new(3.0, bar.height()),
                    );
                    ui.painter().rect_filled(glow, Rounding::same(3.0), Color32::from_rgb(0xFF, 0x9A, 0x7A));
                }

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    stat(ui, self.t(i18n::Key::Of), &format!("{} / {}", util::human(done), util::human(total)));
                    ui.add_space(14.0);
                    stat(ui, self.t(i18n::Key::Speed), &format!("{}/s", util::human(feed.speed() as u64)));
                    ui.add_space(14.0);
                    stat(
                        ui,
                        self.t(i18n::Key::Remaining),
                        &feed.eta().map(util::fmt_dur).unwrap_or_else(|| "--:--".into()),
                    );
                    ui.add_space(14.0);
                    let files_done = feed.finished_files.load(Ordering::Relaxed);
                    let planned = feed.planned_files.load(Ordering::Relaxed);
                    stat(ui, self.t(i18n::Key::Files), &format!("{files_done} / {planned}"));
                });

                // what each worker is doing right now
                let current = feed.current.lock().map(|c| c.clone()).unwrap_or_default();
                if !current.is_empty() {
                    ui.add_space(6.0);
                    for (_, path) in current.iter().take(3) {
                        ui.label(
                            RichText::new(short_name(path, 64))
                                .size(11.5)
                                .color(MUTED)
                                .monospace(),
                        );
                    }
                }

                if let Some(end) = feed.end() {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        badge(ui, &format!("{} {}", end.copied, self.t(i18n::Key::Done)), OK);
                        if end.failed > 0 {
                            badge(ui, &format!("{} {}", end.failed, self.t(i18n::Key::FinishedBad)), ERR);
                        }
                        if end.skipped > 0 {
                            badge(ui, &format!("{} {}", end.skipped, self.t(i18n::Key::SkipAll)), WARN);
                        }
                        ui.label(
                            RichText::new(util::fmt_dur(end.seconds))
                                .size(11.5)
                                .color(MUTED),
                        );
                    });
                }

                let rows = feed.rows.lock().map(|r| r.clone()).unwrap_or_default();
                if !rows.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(self.t(i18n::Key::Details)).size(11.5).color(MUTED));
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt("rows")
                        .max_height(140.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for row in rows.iter().take(80) {
                                let (icon, color) = match row.status {
                                    Status::Ok => (Icon::Check, OK),
                                    Status::Skipped => (Icon::Minus, WARN),
                                    Status::Failed => (Icon::Alert, ERR),
                                };
                                ui.horizontal(|ui| {
                                    let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                                    draw(ui.painter(), r, icon, color, 1.5);
                                    ui.label(
                                        RichText::new(short_name(&row.src, 52))
                                            .size(11.5)
                                            .color(TEXT),
                                    );
                                    if let Some(detail) = &row.detail {
                                        let short = shorten(detail, 78);
                                        let color = if row.status == Status::Failed { ERR } else { WARN };
                                        ui.add(egui::Label::new(RichText::new(short).size(11.0).color(color)))
                                            .on_hover_text(detail);
                                    }
                                });
                            }
                        });
                }
            });
    }

    fn footer(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let (text, color) = match self.feed.phase() {
                Phase::Idle => (self.t(i18n::Key::Ready).to_string(), MUTED),
                Phase::Planning | Phase::Working => (self.t(i18n::Key::Working).to_string(), ACCENT),
                Phase::Done => (self.t(i18n::Key::FinishedOk).to_string(), OK),
                Phase::Failed => (self.feed.message(), ERR),
            };
            ui.label(RichText::new(text).size(11.5).color(color));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(util::data_dir().join("jobs").display().to_string())
                        .size(11.0)
                        .color(Color32::from_rgb(0x5A, 0x64, 0x76)),
                );
            });
        });
    }

    // ------------------------------------------------------------ picker

    fn open_picker(&mut self, files: bool) {
        let start = self
            .sources
            .first()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("/"));
        let mut picker = Picker {
            dir: start,
            folders_only: !files,
            entries: Vec::new(),
            chosen: Vec::new(),
            error: None,
        };
        picker.refresh();
        self.picker = Some(picker);
    }

    fn picker_window(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        let mut close = false;
        let mut take: Vec<PathBuf> = Vec::new();
        let mut set_dest: Option<String> = None;

        if let Some(p) = &mut self.picker {
            egui::Window::new(i18n::Key::AddFiles.text(lang))
                .collapsible(false)
                .resizable(true)
                .default_size([620.0, 460.0])
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ghost_button(ui, "up", "", Icon::ArrowUp, MUTED).clicked() {
                            if let Some(parent) = p.dir.parent() {
                                p.dir = parent.to_path_buf();
                                p.refresh();
                            }
                        }
                        ui.label(RichText::new(p.dir.display().to_string()).size(12.0).color(TEXT).monospace());
                    });
                    ui.separator();
                    if let Some(err) = &p.error {
                        ui.label(RichText::new(err).size(11.5).color(ERR));
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("picker")
                        .max_height(300.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let entries = p.entries.clone();
                            for e in entries {
                                let selected = p.chosen.contains(&e.path);
                                let label = if e.is_dir {
                                    format!("{}/", file_name(&e.path))
                                } else {
                                    file_name(&e.path)
                                };
                                ui.horizontal(|ui| {
                                    if e.is_dir {
                                        let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                                        draw(ui.painter(), r, Icon::FolderOpen, MUTED, 1.4);
                                    } else if !p.folders_only {
                                        let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                                        draw(ui.painter(), r, Icon::File, MUTED, 1.4);
                                    }
                                    let text = if let (true, Some(count)) = (e.is_dir, e.count) {
                                        format!("{label}   ({count})")
                                    } else if !e.is_dir {
                                        format!("{label}   ({})", util::human(e.size))
                                    } else {
                                        label
                                    };
                                    let resp = ui.selectable_label(selected, RichText::new(text).size(12.5));
                                    if resp.clicked() {
                                        if e.is_dir {
                                            p.dir = e.path.clone();
                                            p.refresh();
                                        } else if !p.folders_only {
                                            if selected {
                                                p.chosen.retain(|c| c != &e.path);
                                            } else {
                                                p.chosen.push(e.path.clone());
                                            }
                                        }
                                    }
                                });
                            }
                        });
                    ui.separator();
                    ui.horizontal(|ui| {
                        if outline_button(ui, "here", i18n::Key::Choose.text(lang), Icon::FolderOpen).clicked() {
                            set_dest = Some(p.dir.display().to_string());
                            close = true;
                        }
                        if !p.folders_only
                            && outline_button(ui, "adddir", i18n::Key::AddFolder.text(lang), Icon::FolderPlus).clicked()
                        {
                            take.push(p.dir.clone());
                            close = true;
                        }
                        if !p.folders_only
                            && primary_button(ui, "addsel", i18n::Key::AddFiles.text(lang), Icon::Plus, !p.chosen.is_empty())
                                .clicked()
                        {
                            take.extend(p.chosen.clone());
                            close = true;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ghost_button(ui, "close", i18n::Key::Cancel.text(lang), Icon::X, MUTED).clicked() {
                                close = true;
                            }
                        });
                    });
                });
        }

        for p in take {
            self.add(p);
        }
        if let Some(d) = set_dest {
            self.dest = d;
        }
        if close {
            self.picker = None;
        }
    }
}

impl Picker {
    fn refresh(&mut self) {
        self.entries.clear();
        self.error = None;
        match std::fs::read_dir(&self.dir) {
            Ok(rd) => {
                for e in rd.flatten() {
                    let path = e.path();
                    let meta = match std::fs::metadata(&path) {
                        Ok(m) => m,
                        Err(_) => continue,
                    };
                    if meta.is_dir() {
                        let count = std::fs::read_dir(&path).map(|r| r.count()).ok();
                        self.entries.push(Entry { path, is_dir: true, size: 0, count });
                    } else if !self.folders_only {
                        self.entries.push(Entry { path, is_dir: false, size: meta.len(), count: None });
                    }
                }
                self.entries.sort_by(|a, b| {
                    b.is_dir
                        .cmp(&a.is_dir)
                        .then_with(|| file_name(&a.path).to_lowercase().cmp(&file_name(&b.path).to_lowercase()))
                });
            }
            Err(e) => self.error = Some(format!("{}: {e}", self.dir.display())),
        }
    }
}

// ---------------------------------------------------------------- widgets

#[derive(Clone, Copy, PartialEq, Eq)]
enum Icon {
    Copy,
    Move,
    Plus,
    FolderPlus,
    FolderOpen,
    Trash,
    Play,
    Pause,
    X,
    Check,
    Minus,
    Alert,
    ArrowUp,
    Download,
    File,
}

fn text_w(ui: &egui::Ui, s: &str, size: f32) -> f32 {
    ui.fonts(|f| {
        f.layout_no_wrap(s.to_owned(), FontId::proportional(size), Color32::WHITE)
            .size()
            .x
    })
}

fn primary_button(ui: &mut egui::Ui, id: &str, label: &str, icon: Icon, enabled: bool) -> Response {
    let pad = 16.0;
    let w = text_w(ui, label, 15.0) + pad * 2.0 + 26.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w.max(150.0), 44.0), Sense::click());
    let hovered = resp.hovered() && enabled;
    let fill = if !enabled {
        Color32::from_rgb(0x26, 0x2C, 0x38)
    } else if hovered {
        Color32::from_rgb(0xFF, 0x74, 0x52)
    } else {
        ACCENT
    };
    let p = ui.painter();
    if enabled {
        p.rect_filled(rect.translate(Vec2::new(0.0, 2.0)), Rounding::same(12.0), Color32::from_rgb(0x40, 0x14, 0x0A));
    }
    p.rect_filled(rect, Rounding::same(12.0), fill);
    let color = if enabled { Color32::WHITE } else { MUTED };
    let icon_rect = Rect::from_center_size(Pos2::new(rect.min.x + pad + 8.0, rect.center().y), Vec2::splat(16.0));
    draw(p, icon_rect, icon, color, 1.7);
    p.text(
        Pos2::new(icon_rect.max.x + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(15.0),
        color,
    );
    let _ = id;
    resp
}

fn outline_button(ui: &mut egui::Ui, id: &str, label: &str, icon: Icon) -> Response {
    let pad = 13.0;
    let w = if label.is_empty() { 38.0 } else { text_w(ui, label, 13.5) + pad * 2.0 + 24.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 38.0), Sense::click());
    let hovered = resp.hovered();
    let p = ui.painter();
    p.rect_filled(
        rect,
        Rounding::same(10.0),
        if hovered { PANEL_HI } else { Color32::TRANSPARENT },
    );
    p.rect_stroke(rect, Rounding::same(10.0), Stroke::new(1.0_f32, if hovered { MUTED } else { LINE }));
    let color = if hovered { TEXT } else { Color32::from_rgb(0xC2, 0xCA, 0xD8) };
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.min.x + pad + 7.0, rect.center().y),
        Vec2::splat(14.0),
    );
    draw(p, icon_rect, icon, color, 1.5);
    if !label.is_empty() {
        p.text(
            Pos2::new(icon_rect.max.x + 8.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.5),
            color,
        );
    }
    let _ = id;
    resp
}

fn danger_button(ui: &mut egui::Ui, id: &str, label: &str, icon: Icon) -> Response {
    let pad = 13.0;
    let w = text_w(ui, label, 13.5) + pad * 2.0 + 24.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 38.0), Sense::click());
    let hovered = resp.hovered();
    let p = ui.painter();
    p.rect_filled(
        rect,
        Rounding::same(10.0),
        if hovered { Color32::from_rgb(0x3A, 0x18, 0x1B) } else { Color32::TRANSPARENT },
    );
    p.rect_stroke(rect, Rounding::same(10.0), Stroke::new(1.0_f32, Color32::from_rgb(0x5C, 0x22, 0x26)));
    let color = if hovered { ERR } else { Color32::from_rgb(0xD9, 0x7C, 0x80) };
    let icon_rect = Rect::from_center_size(Pos2::new(rect.min.x + pad + 7.0, rect.center().y), Vec2::splat(13.0));
    draw(p, icon_rect, icon, color, 1.5);
    p.text(
        Pos2::new(icon_rect.max.x + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.5),
        color,
    );
    let _ = id;
    resp
}

fn ghost_button(ui: &mut egui::Ui, id: &str, label: &str, icon: Icon, tint: Color32) -> Response {
    let pad = 9.0;
    let tw = if label.is_empty() { 0.0 } else { text_w(ui, label, 12.5) + 6.0 };
    let w = 26.0 + tw + pad * 2.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
    let hovered = resp.hovered();
    let p = ui.painter();
    if hovered {
        p.rect_filled(rect, Rounding::same(8.0), PANEL_HI);
    }
    let color = if hovered { TEXT } else { tint };
    let icon_rect = Rect::from_center_size(Pos2::new(rect.min.x + pad + 6.0, rect.center().y), Vec2::splat(13.0));
    draw(p, icon_rect, icon, color, 1.4);
    if !label.is_empty() {
        p.text(
            Pos2::new(icon_rect.max.x + 7.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(12.5),
            color,
        );
    }
    let _ = id;
    resp
}

fn segment(ui: &mut egui::Ui, label: &str, on: bool) -> Response {
    let w = text_w(ui, label, 12.0) + 24.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(
        rect,
        Rounding::same(8.0),
        if on {
            ACCENT_SOFT
        } else if resp.hovered() {
            PANEL_HI
        } else {
            Color32::from_rgb(0x0E, 0x12, 0x1A)
        },
    );
    p.rect_stroke(
        rect,
        Rounding::same(8.0),
        Stroke::new(1.0_f32, if on { ACCENT } else { LINE }),
    );
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.0),
        if on { TEXT } else { MUTED },
    );
    resp
}

fn chip(ui: &mut egui::Ui, id: &str, label: &str, color: Color32) -> Response {
    let w = text_w(ui, label, 11.5) + 34.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(13.0), Color32::from_rgb(0x12, 0x24, 0x1E));
    p.rect_stroke(rect, Rounding::same(13.0), Stroke::new(1.0_f32, Color32::from_rgb(0x1E, 0x3C, 0x30)));
    p.circle_filled(Pos2::new(rect.min.x + 13.0, rect.center().y), 3.0, color);
    p.text(
        Pos2::new(rect.min.x + 23.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(11.5),
        color,
    );
    let _ = id;
    resp
}

fn badge(ui: &mut egui::Ui, label: &str, color: Color32) {
    let w = text_w(ui, label, 11.0) + 16.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(6.0), color.gamma_multiply(0.18));
    p.text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(11.0), color);
}

fn stat(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.vertical(|ui| {
        ui.label(RichText::new(label).size(10.0).color(Color32::from_rgb(0x6B, 0x76, 0x88)));
        ui.label(RichText::new(value).size(12.5).color(TEXT));
    });
}

fn label_small(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(10.5).color(Color32::from_rgb(0x6B, 0x76, 0x88)));
}

fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::none()
        .fill(PANEL)
        .rounding(Rounding::same(14.0))
        .stroke(Stroke::new(1.0_f32, LINE))
        .inner_margin(Margin::same(14.0))
        .show(ui, add)
        .inner
}

fn drop_zone(ui: &mut egui::Ui, hint: &str, empty: &str) {
    let size = Vec2::new(ui.available_width(), (ui.available_height() - 8.0).max(140.0));
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(12.0), Color32::from_rgb(0x0D, 0x11, 0x19));
    // dashes, drawn by hand: no dashed stroke in egui
    let step = 10.0;
    let stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x2A, 0x34, 0x46));
    dash_rect(p, rect.shrink(1.0), step, stroke);
    let icon_rect = Rect::from_center_size(Pos2::new(rect.center().x, rect.center().y - 16.0), Vec2::splat(30.0));
    draw(p, icon_rect, Icon::Plus, Color32::from_rgb(0x3E, 0x4A, 0x5E), 2.0);
    p.text(
        Pos2::new(rect.center().x, rect.center().y + 18.0),
        Align2::CENTER_CENTER,
        hint,
        FontId::proportional(12.5),
        Color32::from_rgb(0x5E, 0x6A, 0x7E),
    );
    p.text(
        Pos2::new(rect.center().x, rect.center().y + 36.0),
        Align2::CENTER_CENTER,
        empty,
        FontId::proportional(11.0),
        Color32::from_rgb(0x44, 0x4E, 0x60),
    );
}

fn dash_rect(p: &egui::Painter, rect: Rect, step: f32, stroke: Stroke) {
    let draw_dash = |a: Pos2, b: Pos2| {
        let len = (b - a).length();
        let dir = (b - a) / len;
        let mut t = 0.0;
        while t < len {
            let e = (t + step * 0.6).min(len);
            p.line_segment([a + dir * t, a + dir * e], stroke);
            t += step;
        }
    };
    draw_dash(rect.left_top(), rect.right_top());
    draw_dash(rect.right_top(), rect.right_bottom());
    draw_dash(rect.right_bottom(), rect.left_bottom());
    draw_dash(rect.left_bottom(), rect.left_top());
}

fn source_row(ui: &mut egui::Ui, index: usize, path: &Path, lang: Lang) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, Rounding::same(8.0), PANEL_HI);
    }
    let is_dir = path.is_dir();
    let icon_rect = Rect::from_center_size(Pos2::new(rect.min.x + 12.0, rect.center().y), Vec2::splat(15.0));
    draw(p, icon_rect, if is_dir { Icon::FolderOpen } else { Icon::File }, MUTED, 1.4);
    let name = file_name(path);
    p.text(
        Pos2::new(icon_rect.max.x + 9.0, rect.center().y),
        Align2::LEFT_CENTER,
        short(&name, 42),
        FontId::proportional(12.5),
        TEXT,
    );
    let size = std::fs::metadata(path)
        .map(|m| if m.is_dir() { i18n::Key::AddFolder.text(lang).to_string() } else { util::human(m.len()) })
        .unwrap_or_default();
    p.text(
        Pos2::new(rect.max.x - 26.0, rect.center().y),
        Align2::RIGHT_CENTER,
        size,
        FontId::proportional(10.5),
        Color32::from_rgb(0x6B, 0x76, 0x88),
    );
    if resp.hovered() {
        let r = Rect::from_center_size(Pos2::new(rect.max.x - 9.0, rect.center().y), Vec2::splat(12.0));
        draw(p, r, Icon::X, ERR, 1.4);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let _ = index;
    resp
}

// ---------------------------------------------------------------- icons, drawn

fn logo(p: &egui::Painter, rect: Rect) {
    let r = Rounding::same(rect.width() * 0.28);
    p.rect_filled(rect, r, ACCENT);
    let r2 = rect.shrink(rect.width() * 0.22);
    let stroke = Stroke::new(rect.width() * 0.075, Color32::WHITE);
    let y = r2.center().y;
    // two stacked arrows: copy
    p.line_segment([Pos2::new(r2.min.x, y - r2.height() * 0.16), Pos2::new(r2.max.x, y - r2.height() * 0.16)], stroke);
    p.line_segment([Pos2::new(r2.min.x, y + r2.height() * 0.16), Pos2::new(r2.max.x, y + r2.height() * 0.16)], stroke);
    let a = Pos2::new(r2.max.x - r2.width() * 0.06, y + r2.height() * 0.16);
    p.add(egui::Shape::convex_polygon(
        vec![
            a,
            a + Vec2::new(-r2.width() * 0.22, -r2.height() * 0.14),
            a + Vec2::new(-r2.width() * 0.22, r2.height() * 0.14),
        ],
        Color32::WHITE,
        Stroke::NONE,
    ));
}

fn draw(p: &egui::Painter, rect: Rect, icon: Icon, color: Color32, w: f32) {
    let s = Stroke::new(w, color);
    let c = rect.center();
    let h = rect.width() / 2.0;
    match icon {
        Icon::Copy => {
            let a = Rect::from_min_size(
                Pos2::new(rect.min.x + h * 0.05, rect.min.y + h * 0.25),
                Vec2::splat(rect.width() * 0.72),
            );
            let b = Rect::from_min_size(
                Pos2::new(rect.min.x + h * 0.55, rect.min.y + h * 0.62),
                Vec2::splat(rect.width() * 0.55),
            );
            p.rect_stroke(a, Rounding::same(2.0), s);
            p.rect_filled(b, Rounding::same(2.0), color);
        }
        Icon::Move => {
            p.line_segment([Pos2::new(rect.min.x + h * 0.2, c.y), Pos2::new(rect.max.x - h * 0.15, c.y)], s);
            p.line_segment(
                [
                    Pos2::new(rect.max.x - h * 0.6, c.y - h * 0.42),
                    Pos2::new(rect.max.x - h * 0.15, c.y),
                ],
                s,
            );
            p.line_segment(
                [
                    Pos2::new(rect.max.x - h * 0.6, c.y + h * 0.42),
                    Pos2::new(rect.max.x - h * 0.15, c.y),
                ],
                s,
            );
        }
        Icon::Plus => {
            p.line_segment([Pos2::new(c.x, rect.min.y + h * 0.2), Pos2::new(c.x, rect.max.y - h * 0.2)], s);
            p.line_segment([Pos2::new(rect.min.x + h * 0.2, c.y), Pos2::new(rect.max.x - h * 0.2, c.y)], s);
        }
        Icon::Minus => {
            p.line_segment([Pos2::new(rect.min.x + h * 0.2, c.y), Pos2::new(rect.max.x - h * 0.2, c.y)], s);
        }
        Icon::FolderPlus | Icon::FolderOpen => {
            let body = Rect::from_min_size(
                Pos2::new(rect.min.x + h * 0.05, rect.min.y + h * 0.45),
                Vec2::new(rect.width() * 0.9, rect.height() * 0.6),
            );
            p.rect_stroke(body, Rounding::same(2.0), s);
            p.line_segment(
                [
                    Pos2::new(rect.min.x + h * 0.18, rect.min.y + h * 0.45),
                    Pos2::new(rect.min.x + h * 0.18, rect.min.y + h * 0.25),
                ],
                s,
            );
            p.line_segment(
                [
                    Pos2::new(rect.min.x + h * 0.18, rect.min.y + h * 0.25),
                    Pos2::new(rect.min.x + h * 1.0, rect.min.y + h * 0.25),
                ],
                s,
            );
            if icon == Icon::FolderPlus {
                p.line_segment([Pos2::new(body.center().x, body.center().y - h * 0.2), Pos2::new(body.center().x, body.center().y + h * 0.2)], s);
                p.line_segment([Pos2::new(body.center().x - h * 0.2, body.center().y), Pos2::new(body.center().x + h * 0.2, body.center().y)], s);
            }
        }
        Icon::File => {
            let body = rect.shrink(h * 0.25);
            p.rect_stroke(body, Rounding::same(2.0), s);
            p.line_segment([Pos2::new(body.min.x + h * 0.25, body.center().y), Pos2::new(body.max.x - h * 0.25, body.center().y)], Stroke::new(w * 0.8, color));
            p.line_segment([Pos2::new(body.min.x + h * 0.25, body.center().y + h * 0.35), Pos2::new(body.max.x - h * 0.45, body.center().y + h * 0.35)], Stroke::new(w * 0.8, color));
        }
        Icon::Trash => {
            p.line_segment([Pos2::new(rect.min.x + h * 0.25, rect.min.y + h * 0.35), Pos2::new(rect.max.x - h * 0.25, rect.min.y + h * 0.35)], s);
            p.line_segment([Pos2::new(c.x - h * 0.25, rect.min.y + h * 0.2), Pos2::new(c.x + h * 0.25, rect.min.y + h * 0.2)], s);
            p.line_segment([Pos2::new(rect.min.x + h * 0.4, rect.min.y + h * 0.35), Pos2::new(rect.min.x + h * 0.5, rect.max.y - h * 0.15)], s);
            p.line_segment([Pos2::new(rect.max.x - h * 0.4, rect.min.y + h * 0.35), Pos2::new(rect.max.x - h * 0.5, rect.max.y - h * 0.15)], s);
            p.line_segment([Pos2::new(rect.min.x + h * 0.5, rect.max.y - h * 0.15), Pos2::new(rect.max.x - h * 0.5, rect.max.y - h * 0.15)], s);
        }
        Icon::Play => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(rect.min.x + h * 0.35, rect.min.y + h * 0.2),
                    Pos2::new(rect.max.x - h * 0.2, c.y),
                    Pos2::new(rect.min.x + h * 0.35, rect.max.y - h * 0.2),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Pause => {
            p.line_segment([Pos2::new(c.x - h * 0.3, rect.min.y + h * 0.25), Pos2::new(c.x - h * 0.3, rect.max.y - h * 0.25)], Stroke::new(w * 1.7, color));
            p.line_segment([Pos2::new(c.x + h * 0.3, rect.min.y + h * 0.25), Pos2::new(c.x + h * 0.3, rect.max.y - h * 0.25)], Stroke::new(w * 1.7, color));
        }
        Icon::X => {
            p.line_segment([Pos2::new(rect.min.x + h * 0.35, rect.min.y + h * 0.35), Pos2::new(rect.max.x - h * 0.35, rect.max.y - h * 0.35)], s);
            p.line_segment([Pos2::new(rect.max.x - h * 0.35, rect.min.y + h * 0.35), Pos2::new(rect.min.x + h * 0.35, rect.max.y - h * 0.35)], s);
        }
        Icon::Check => {
            p.line_segment([Pos2::new(rect.min.x + h * 0.2, c.y), Pos2::new(c.x - h * 0.05, rect.max.y - h * 0.3)], Stroke::new(w * 1.2, color));
            p.line_segment([Pos2::new(c.x - h * 0.05, rect.max.y - h * 0.3), Pos2::new(rect.max.x - h * 0.15, rect.min.y + h * 0.32)], Stroke::new(w * 1.2, color));
        }
        Icon::Alert => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(c.x, rect.min.y + h * 0.15),
                    Pos2::new(rect.max.x - h * 0.15, rect.max.y - h * 0.2),
                    Pos2::new(rect.min.x + h * 0.15, rect.max.y - h * 0.2),
                ],
                Color32::TRANSPARENT,
                s,
            ));
            p.line_segment([Pos2::new(c.x, c.y - h * 0.1), Pos2::new(c.x, c.y + h * 0.28)], s);
            p.circle_filled(Pos2::new(c.x, rect.max.y - h * 0.42), w * 0.7, color);
        }
        Icon::ArrowUp => {
            p.line_segment([Pos2::new(c.x, rect.max.y - h * 0.2), Pos2::new(c.x, rect.min.y + h * 0.2)], s);
            p.line_segment([Pos2::new(c.x - h * 0.42, c.y - h * 0.22), Pos2::new(c.x, rect.min.y + h * 0.2)], s);
            p.line_segment([Pos2::new(c.x + h * 0.42, c.y - h * 0.22), Pos2::new(c.x, rect.min.y + h * 0.2)], s);
        }
        Icon::Download => {
            p.line_segment([Pos2::new(c.x, rect.min.y + h * 0.15), Pos2::new(c.x, c.y + h * 0.3)], s);
            p.line_segment([Pos2::new(c.x - h * 0.35, c.y), Pos2::new(c.x, c.y + h * 0.3)], s);
            p.line_segment([Pos2::new(c.x + h * 0.35, c.y), Pos2::new(c.x, c.y + h * 0.3)], s);
            p.line_segment([Pos2::new(rect.min.x + h * 0.2, rect.max.y - h * 0.2), Pos2::new(rect.max.x - h * 0.2, rect.max.y - h * 0.2)], s);
        }
    }
}

/// Icono de ventana de 64 x 64, preparado desde el arte oficial de RustCopy.
fn icon() -> egui::IconData {
    egui::IconData {
        width: 64,
        height: 64,
        rgba: include_bytes!("../../assets/rustcopy-app-icon.rgba").to_vec(),
    }
}

// ---------------------------------------------------------------- small helpers

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

fn short(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let keep: String = s.chars().take(max.saturating_sub(1)).collect();
    format!("{keep}...")
}

/// Recorta un texto largo por el final, para que una fila del detalle no se salga del panel.
fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn short_name(p: &Path, max: usize) -> String {
    short(&file_name(p), max)
}

fn policy_name(lang: Lang, p: Policy) -> String {
    let key = match p {
        Policy::Ask => i18n::Key::Understand,
        Policy::Overwrite => i18n::Key::SelectAll,
        Policy::Skip => i18n::Key::SkipAll,
        Policy::KeepBoth => i18n::Key::KeepBoth,
        Policy::Newer => i18n::Key::NewerOnly,
        Policy::Smaller => i18n::Key::SmallerOnly,
    };
    key.text(lang).to_string()
}

fn limits(lang: Lang) -> Vec<(u64, String)> {
    let none = match lang {
        Lang::Es => "Sin limite",
        Lang::En => "No limit",
        Lang::De => "Kein Limit",
        Lang::Fr => "Sans limite",
        Lang::Pt => "Sem limite",
        Lang::It => "Senza limite",
        Lang::Tr => "Sinirsiz",
    };
    vec![
        (0, none.to_string()),
        (5 << 20, "5 MB/s".into()),
        (20 << 20, "20 MB/s".into()),
        (50 << 20, "50 MB/s".into()),
        (100 << 20, "100 MB/s".into()),
    ]
}

fn limit_name(lang: Lang, bps: u64) -> String {
    limits(lang)
        .into_iter()
        .find(|(b, _)| *b == bps)
        .map(|(_, n)| n)
        .unwrap_or_else(|| {
            if bps == 0 {
                "—".into()
            } else {
                format!("{}/s", util::human(bps))
            }
        })
}

fn dir_size(p: &Path, depth: usize) -> u64 {
    if depth > 12 {
        return 0;
    }
    let mut total = 0;
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            if let Ok(m) = e.metadata() {
                total += if m.is_dir() { dir_size(&e.path(), depth + 1) } else { m.len() };
            }
        }
    }
    total
}

fn explorer_preview_panel(ui: &mut egui::Ui, path: &Path, lang: Lang, image: Option<&egui::TextureHandle>) {
    egui::Frame::none()
        .fill(PANEL)
        .rounding(Rounding::same(9.0))
        .stroke(Stroke::new(1.0_f32, LINE))
        .inner_margin(Margin::same(10.0))
        .show(ui, |ui| {
            if let Ok(meta) = std::fs::metadata(path) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(i18n::Key::Preview.text(lang)).size(12.0).strong().color(TEXT));
                    ui.label(RichText::new(format!("{} · {}", file_name(path), util::human(meta.len())))
                        .size(11.5)
                        .color(MUTED));
                });
            }
            if let Some(texture) = image {
                ui.image((texture.id(), Vec2::new(360.0, 180.0)));
            } else if let Some(text) = preview_text(path) {
                egui::ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                    ui.label(RichText::new(text).size(11.0).monospace().color(TEXT));
                });
            } else {
                ui.label(RichText::new(path.display().to_string()).size(11.0).color(MUTED));
            }
        });
}

fn is_image_file(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "bmp"
    )
}

fn load_image_preview(ctx: &egui::Context, path: &Path) -> Option<egui::TextureHandle> {
    if std::fs::metadata(path).ok()?.len() > 32 * 1024 * 1024 {
        return None;
    }
    let rgba = image::open(path).ok()?.thumbnail(640, 360).to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some(ctx.load_texture("rustcopy-file-preview", color, egui::TextureOptions::LINEAR))
}

fn preview_text(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(ext.as_str(), "txt" | "md" | "rs" | "toml" | "json" | "yaml" | "yml" | "ini" | "csv" | "log" | "html" | "css" | "js" | "ts" | "py" | "xml") {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(48 * 1024).read_to_end(&mut bytes).ok()?;
    if bytes.contains(&0) {
        return None;
    }
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if std::fs::metadata(path).ok()?.len() > bytes.len() as u64 {
        text.push_str("\n…");
    }
    Some(text)
}

fn open_default(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(
                hwnd: *mut std::ffi::c_void,
                operation: *const u16,
                file: *const u16,
                parameters: *const u16,
                directory: *const u16,
                show: i32,
            ) -> isize;
        }
        let operation: Vec<u16> = "open".encode_utf16().chain(Some(0)).collect();
        let target: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe {
            ShellExecuteW(std::ptr::null_mut(), operation.as_ptr(), target.as_ptr(), std::ptr::null(), std::ptr::null(), 1);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

fn read_explorer_favorites() -> Vec<PathBuf> {
    let file = util::data_dir().join("favorites.txt");
    std::fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .collect()
}

fn format_age(time: std::time::SystemTime, lang: Lang) -> String {
    let seconds = time.elapsed().map(|d| d.as_secs()).unwrap_or(0);
    if seconds < 60 {
        i18n::Key::Now.text(lang).into()
    } else if seconds < 3_600 {
        format!("{} {}", seconds / 60, i18n::Key::MinutesShort.text(lang))
    } else if seconds < 86_400 {
        format!("{} {}", seconds / 3_600, i18n::Key::HoursShort.text(lang))
    } else {
        format!("{} {}", seconds / 86_400, i18n::Key::DaysShort.text(lang))
    }
}

fn draw_file_badge(p: &egui::Painter, rect: Rect, path: &Path) {
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
    let (tag, color) = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" => ("IMG", Color32::from_rgb(0xD7, 0x73, 0x45)),
        "mp4" | "mkv" | "avi" | "mov" | "webm" => ("VID", Color32::from_rgb(0xA7, 0x72, 0xE8)),
        "mp3" | "wav" | "flac" | "aac" | "ogg" => ("AUD", Color32::from_rgb(0xD7, 0x5D, 0xA5)),
        "pdf" | "doc" | "docx" | "txt" | "md" | "rtf" | "xls" | "xlsx" | "pptx" => {
            ("DOC", Color32::from_rgb(0x5D, 0x9D, 0xE8))
        }
        "zip" | "7z" | "rar" | "tar" | "gz" => ("ZIP", Color32::from_rgb(0xD6, 0xA2, 0x3E)),
        "rs" | "js" | "ts" | "tsx" | "jsx" | "py" | "html" | "css" | "json" | "toml" | "yml" | "yaml" => {
            ("DEV", Color32::from_rgb(0x4B, 0xC0, 0x93))
        }
        "exe" | "msi" | "dll" | "bat" | "sh" => ("APP", Color32::from_rgb(0xE7, 0x63, 0x55)),
        _ => ("FILE", MUTED),
    };
    p.rect_filled(rect, Rounding::same(4.0), color.gamma_multiply(0.22));
    p.rect_stroke(rect, Rounding::same(4.0), Stroke::new(1.0_f32, color));
    p.text(rect.center(), Align2::CENTER_CENTER, tag, FontId::proportional(7.5), color);
}

#[cfg(windows)]
fn disk_space(path: &Path) -> Option<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(
            directory: *const u16,
            available: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let (mut available, mut total, mut free) = (0_u64, 0_u64, 0_u64);
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, &mut total, &mut free) };
    (ok != 0).then_some((available, total))
}

#[cfg(not(windows))]
fn disk_space(_path: &Path) -> Option<(u64, u64)> {
    None
}

fn open_in_explorer(p: &Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(p).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(p).spawn();
    }
}
