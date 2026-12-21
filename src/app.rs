use crate::{
    engine::{Command, Engine},
    platform, startup,
    thumbnails::Thumbnails,
    tray,
};
use eframe::egui::{self, Color32, FontId, RichText, Vec2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::{mpsc, Arc},
    thread,
    time::{Duration, Instant},
};
use ur_wallpaper::{
    library::{self, Entry, Kind, Listing},
    media::Media,
    model::{Fit, MonitorTarget, Playback, Settings},
};

const BASE: Color32 = Color32::from_rgb(17, 19, 25);
const PANEL: Color32 = Color32::from_rgb(24, 27, 35);
const RAISED: Color32 = Color32::from_rgb(35, 39, 50);
const TEXT: Color32 = Color32::from_rgb(225, 232, 241);
const MUTED: Color32 = Color32::from_rgb(148, 162, 184);
const BLUE: Color32 = Color32::from_rgb(167, 184, 255);
const SELECTED: Color32 = Color32::from_rgb(44, 51, 73);
const BORDER: Color32 = Color32::from_rgb(51, 60, 78);
const FOLDER: Color32 = Color32::from_rgb(214, 181, 120);

struct Loaded {
    id: u64,
    result: Result<(Arc<Media>, egui::ColorImage), String>,
}
enum FsTask {
    Shutdown,
    CreateAlbum {
        name: String,
    },
    Scan {
        id: u64,
        directory: Option<PathBuf>,
        files: Vec<PathBuf>,
        roots: Vec<PathBuf>,
    },
    Create {
        parent: PathBuf,
        name: String,
        roots: Vec<PathBuf>,
    },
    Rename {
        source: PathBuf,
        name: String,
        roots: Vec<PathBuf>,
    },
    Move {
        source: PathBuf,
        destination: PathBuf,
        roots: Vec<PathBuf>,
    },
    Copy {
        source: PathBuf,
        destination: PathBuf,
        roots: Vec<PathBuf>,
    },
}
struct Change {
    old: Option<PathBuf>,
    path: PathBuf,
    select_file: bool,
    message: &'static str,
    add_album: bool,
}
enum FsResult {
    Scan(u64, Result<Listing, String>),
    Change(Result<Change, String>),
}
enum Dialog {
    Album {
        name: String,
    },
    Create {
        parent: PathBuf,
        name: String,
    },
    Rename {
        source: PathBuf,
        name: String,
    },
    Move {
        source: PathBuf,
        destination: String,
    },
}

pub struct WallpaperApp {
    logo: Option<egui::TextureHandle>,
    ui_ctx: egui::Context,
    settings: Settings,
    engine: Engine,
    tray: Option<tray::Tray>,
    hidden: bool,
    exit_requested: bool,
    seen_revision: u64,
    thumbnails: Thumbnails,
    home_filter: u8,
    show_controls: bool,
    show_settings: bool,
    monitors: Vec<platform::Monitor>,
    media: Option<Arc<Media>>,
    texture: Option<egui::TextureHandle>,
    load_tx: mpsc::Sender<(u64, PathBuf)>,
    loaded_rx: mpsc::Receiver<Loaded>,
    load_id: u64,
    loading: bool,
    fs_tx: mpsc::Sender<FsTask>,
    fs_thread: Option<thread::JoinHandle<()>>,
    fs_rx: mpsc::Receiver<FsResult>,
    scan_id: u64,
    scanning: bool,
    working: usize,
    entries: Vec<Entry>,
    filtered: Vec<usize>,
    limited: bool,
    selected_row: Option<PathBuf>,
    query: String,
    filter: u8,
    back: Vec<Option<PathBuf>>,
    dialog: Option<Dialog>,
    dialog_focus: bool,
    error: Option<String>,
    notice: Option<String>,
    dirty: Option<Instant>,
    preview_playing: bool,
    preview_started: Instant,
    preview_frame: usize,
    apply_when_loaded: bool,
    search_focus: bool,
    owner: windows_sys::Win32::Foundation::HWND,
}

fn preview_image(media: &Media, index: usize) -> egui::ColorImage {
    let (w, h, rgba) = media.preview_rgba(index, 480, 300);
    egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba)
}

impl WallpaperApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        resume: bool,
        background: bool,
        enable_autostart: bool,
    ) -> Self {
        let mut fonts = egui::FontDefinitions::default();
        if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\segoeui.ttf") {
            fonts
                .font_data
                .insert("segoe".into(), egui::FontData::from_owned(bytes).into());
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "segoe".into());
        }
        cc.egui_ctx.set_fonts(fonts);
        let mut style = (*cc.egui_ctx.style()).clone();
        style.visuals = egui::Visuals::dark();
        style.visuals.override_text_color = Some(TEXT);
        style.visuals.panel_fill = BASE;
        style.visuals.window_fill = PANEL;
        style.visuals.extreme_bg_color = BASE;
        style.visuals.faint_bg_color = RAISED;
        style.visuals.selection.bg_fill = SELECTED;
        style.visuals.selection.stroke.color = BLUE;
        style.visuals.widgets.noninteractive.bg_stroke.color = BORDER;
        style.visuals.widgets.inactive.bg_fill = RAISED;
        style.visuals.widgets.inactive.weak_bg_fill = RAISED;
        style.visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER);
        style.visuals.widgets.hovered.bg_fill = SELECTED;
        style.visuals.widgets.hovered.weak_bg_fill = SELECTED;
        style.visuals.widgets.active.bg_fill = SELECTED;
        style.visuals.widgets.active.weak_bg_fill = SELECTED;
        for widget in [
            &mut style.visuals.widgets.inactive,
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
        ] {
            widget.corner_radius = egui::CornerRadius::same(10);
        }
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.button_padding = Vec2::new(11.0, 7.0);
        style.animation_time = 0.0;
        style
            .text_styles
            .insert(egui::TextStyle::Body, FontId::proportional(14.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, FontId::proportional(14.0));
        style
            .text_styles
            .insert(egui::TextStyle::Heading, FontId::proportional(20.0));
        cc.egui_ctx.set_style(style);
        let (mut settings, mut error) = match Settings::load() {
            Ok(value) => (value, None),
            Err(error) => (Settings::default(), Some(error)),
        };
        if resume {
            if let Some(applied) = settings.last_applied.clone() {
                applied.restore(&mut settings);
            }
        }
        if enable_autostart || settings.start_with_windows {
            match startup::set_enabled(true) {
                Ok(()) => {
                    settings.start_with_windows = true;
                    let _ = settings.save();
                }
                Err(e) => error = Some(e),
            }
        }
        let owner = cc
            .window_handle()
            .ok()
            .and_then(|h| match h.as_raw() {
                RawWindowHandle::Win32(w) => Some(w.hwnd.get() as _),
                _ => None,
            })
            .unwrap_or(null_mut());
        let owner_handle = owner as usize;
        let saved = settings.saved_wallpapers();
        let engine = Engine::new(cc.egui_ctx.clone(), owner_handle, saved.clone());
        if resume {
            engine.send(Command::Restore(saved));
        }
        let tray = match tray::Tray::new(
            owner,
            cc.egui_ctx.clone(),
            engine.sender(),
            engine.status.clone(),
        ) {
            Ok(tray) => Some(tray),
            Err(e) => {
                error = Some(e);
                None
            }
        };
        let hidden = background && tray.is_some();
        if hidden {
            tray::cloak(owner, true);
            tray::shell_visible(owner, false);
            // Keep native paint delivery enabled behind the DWM cloak. eframe
            // 0.31 can stay in Poll if an invisible HWND drops a pending redraw.
            cc.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            cc.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::Visible(true));
        } else if background {
            cc.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::Visible(true));
        }
        if settings
            .browse_dir
            .as_ref()
            .is_some_and(|p| !settings.folders.iter().any(|r| p.starts_with(r)))
        {
            settings.browse_dir = None;
        }
        let (load_tx, load_rx) = mpsc::channel::<(u64, PathBuf)>();
        let (loaded_tx, loaded_rx) = mpsc::channel();
        let ctx = cc.egui_ctx.clone();
        thread::spawn(move || {
            while let Ok(mut request) = load_rx.recv() {
                while let Ok(newer) = load_rx.try_recv() {
                    request = newer;
                }
                let result = Media::load(&request.1).map(|media| {
                    let image = preview_image(&media, 0);
                    (Arc::new(media), image)
                });
                if loaded_tx
                    .send(Loaded {
                        id: request.0,
                        result,
                    })
                    .is_err()
                {
                    break;
                }
                tray::repaint(&ctx, owner_handle);
            }
        });
        let (fs_tx, fs_rx) = mpsc::channel();
        let (result_tx, results) = mpsc::channel();
        let ctx = cc.egui_ctx.clone();
        let fs_thread = thread::spawn(move || {
            while let Ok(task) = fs_rx.recv() {
                let result = match task {
                    FsTask::Shutdown => break,
                    FsTask::CreateAlbum { name } => {
                        let parent = Settings::albums_path();
                        let result = std::fs::create_dir_all(&parent)
                            .map_err(|e| e.to_string())
                            .and_then(|_| {
                                library::create_folder(
                                    &parent,
                                    &name,
                                    std::slice::from_ref(&parent),
                                )
                            });
                        FsResult::Change(result.map(|path| Change {
                            old: None,
                            path,
                            select_file: false,
                            message: "Álbum creado",
                            add_album: true,
                        }))
                    }
                    FsTask::Scan {
                        id,
                        directory,
                        files,
                        roots,
                    } => FsResult::Scan(
                        id,
                        match directory {
                            Some(path) => library::scan(&path, &roots),
                            None => {
                                let mut listing = library::loose_files(&files);
                                listing.entries.splice(
                                    0..0,
                                    roots.iter().map(|path| library::album_entry(path.clone())),
                                );
                                Ok(listing)
                            }
                        },
                    ),
                    FsTask::Create {
                        parent,
                        name,
                        roots,
                    } => FsResult::Change(library::create_folder(&parent, &name, &roots).map(
                        |path| Change {
                            old: None,
                            path,
                            select_file: false,
                            message: "Carpeta creada",
                            add_album: false,
                        },
                    )),
                    FsTask::Rename {
                        source,
                        name,
                        roots,
                    } => FsResult::Change(library::rename(&source, &name, &roots).map(|path| {
                        Change {
                            old: Some(source),
                            path,
                            select_file: false,
                            message: "Nombre actualizado",
                            add_album: false,
                        }
                    })),
                    FsTask::Move {
                        source,
                        destination,
                        roots,
                    } => FsResult::Change(library::move_into(&source, &destination, &roots).map(
                        |path| Change {
                            old: Some(source),
                            path,
                            select_file: false,
                            message: "Movido a la carpeta elegida",
                            add_album: false,
                        },
                    )),
                    FsTask::Copy {
                        source,
                        destination,
                        roots,
                    } => FsResult::Change(library::copy_into(&source, &destination, &roots).map(
                        |path| Change {
                            old: None,
                            path,
                            select_file: true,
                            message: "Archivo importado; el original se conserva",
                            add_album: false,
                        },
                    )),
                };
                if result_tx.send(result).is_err() {
                    break;
                }
                tray::repaint(&ctx, owner_handle);
            }
        });
        let mut app = Self {
            logo: None,
            ui_ctx: cc.egui_ctx.clone(),
            settings,
            error,
            engine,
            tray,
            hidden,
            exit_requested: false,
            seen_revision: 0,
            thumbnails: Thumbnails::new(cc.egui_ctx.clone(), !hidden),
            home_filter: 0,
            show_controls: false,
            show_settings: false,
            monitors: platform::monitors(),
            media: None,
            texture: None,
            load_tx,
            loaded_rx,
            load_id: 0,
            loading: false,
            fs_tx,
            fs_thread: Some(fs_thread),
            fs_rx: results,
            scan_id: 0,
            scanning: false,
            working: 0,
            entries: Vec::new(),
            filtered: Vec::new(),
            limited: false,
            selected_row: None,
            query: String::new(),
            filter: 0,
            back: Vec::new(),
            dialog: None,
            dialog_focus: false,
            notice: None,
            dirty: None,
            preview_playing: false,
            preview_started: Instant::now(),
            preview_frame: 0,
            apply_when_loaded: false,
            search_focus: false,
            owner,
        };
        if !hidden {
            app.refresh();
        }
        app
    }

    fn changed(&mut self) {
        self.dirty = Some(Instant::now());
    }

    fn sync_engine(&mut self) {
        let state = self.engine.snapshot();
        if state.revision != self.seen_revision {
            self.seen_revision = state.revision;
            self.settings.wallpapers = state.desired;
            self.settings.layout_saved = true;
            self.settings.last_applied = state.applied;
            if let Err(error) = self.settings.save() {
                self.error = Some(error);
            }
        }
    }

    fn persist(&mut self, ctx: &egui::Context) {
        if let Some(since) = self.dirty {
            let delay = Duration::from_millis(600);
            if self.hidden || since.elapsed() >= delay {
                if let Err(error) = self.settings.save() {
                    self.error = Some(error);
                    ctx.request_repaint();
                }
                self.dirty = None;
            } else {
                ctx.request_repaint_after(delay.saturating_sub(since.elapsed()));
            }
        }
    }

    fn hide(&mut self, ctx: &egui::Context) {
        self.hidden = true;
        self.preview_playing = false;
        self.show_controls = false;
        // An Apply already requested must finish even if the gallery is closed
        // while a large GIF is still decoding. Preview-only loads are discarded.
        if !self.apply_when_loaded {
            self.load_id += 1;
            self.loading = false;
        }
        self.scan_id += 1;
        self.scanning = false;
        self.media = None;
        self.texture = None;
        self.thumbnails.set_visible(false);
        self.logo = None;
        self.entries.clear();
        self.filtered.clear();
        tray::cloak(self.owner, true);
        tray::shell_visible(self.owner, false);
        if let Err(error) = self.settings.save() {
            self.error = Some(error);
        }
        // The DWM cloak hides the gallery without disabling WM_PAINT delivery.
        // SW_HIDE would let eframe's pending redraw leave its loop in Poll.
        // Minimize once to release keyboard focus while keeping WS_VISIBLE.
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    }

    fn show(&mut self, ctx: &egui::Context) {
        self.hidden = false;
        self.thumbnails.set_visible(true);
        tray::shell_visible(self.owner, true);
        tray::cloak(self.owner, false);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        self.refresh();
    }

    fn lifecycle(&mut self, ctx: &egui::Context) -> bool {
        let events = self
            .tray
            .as_ref()
            .map(|t| t.events.try_iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for event in events {
            match event {
                tray::Event::Show => self.show(ctx),
                tray::Event::Hide => self.hide(ctx),
                tray::Event::Exit => self.exit_requested = true,
            }
        }
        if self.exit_requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            // A hidden viewport may not schedule another frame for the egui
            // Close command. Deliver WM_CLOSE so eframe commits the real exit.
            if !ctx.input(|i| i.viewport().close_requested()) {
                tray::close_gui(self.owner);
            }
            return true;
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.tray.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide(ctx);
        }
        false
    }

    fn refresh(&mut self) {
        self.thumbnails.clear();
        self.scan_id += 1;
        self.scanning = true;
        self.error = None;
        self.entries.clear();
        self.filtered.clear();
        if self
            .fs_tx
            .send(FsTask::Scan {
                id: self.scan_id,
                directory: self.settings.browse_dir.clone(),
                files: self.settings.files.clone(),
                roots: self.settings.folders.clone(),
            })
            .is_err()
        {
            self.scanning = false;
            self.error = Some("El explorador se detuvo. Reinicia ur-wallpaper.".into());
        }
    }

    fn refilter(&mut self) {
        let query = self.query.to_lowercase();
        self.filtered = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                e.search.contains(&query)
                    && (self.settings.browse_dir.is_some()
                        || self.home_filter == 0
                        || (self.home_filter == 1 && e.kind == Kind::Folder)
                        || (self.home_filter == 2 && e.kind != Kind::Folder))
                    && (e.kind == Kind::Folder
                        || self.filter == 0
                        || (self.filter == 1 && e.kind == Kind::Image)
                        || (self.filter == 2 && e.kind == Kind::Gif)
                        || (self.filter == 3 && e.kind == Kind::Video))
            })
            .map(|(i, _)| i)
            .collect();
    }

    fn clear_selection(&mut self) {
        self.load_id += 1;
        self.settings.selected = None;
        self.selected_row = None;
        self.media = None;
        self.texture = None;
        self.loading = false;
        self.preview_playing = false;
        self.apply_when_loaded = false;
    }

    fn navigate(&mut self, directory: Option<PathBuf>, remember: bool) {
        if self.settings.browse_dir == directory {
            return;
        }
        if let Some(path) = &directory {
            if !self
                .settings
                .folders
                .iter()
                .any(|root| path.starts_with(root))
            {
                return;
            }
        }
        if remember {
            self.back.push(self.settings.browse_dir.clone());
        }
        self.settings.browse_dir = directory;
        self.query.clear();
        self.clear_selection();
        self.changed();
        self.refresh();
    }

    fn root_for(&self, directory: &Path) -> Option<&PathBuf> {
        self.settings
            .folders
            .iter()
            .filter(|p| directory.starts_with(p))
            .max_by_key(|p| p.components().count())
    }

    fn go_up(&mut self) {
        if let Some(path) = self.settings.browse_dir.clone() {
            let parent = if self.root_for(&path) == Some(&path) {
                None
            } else {
                path.parent().map(Path::to_owned)
            };
            self.navigate(parent, true);
        }
    }

    fn select(&mut self, path: PathBuf, apply: bool) {
        if self.settings.selected.as_ref() == Some(&path) && self.media.is_some() {
            if apply {
                self.apply();
            }
            return;
        }
        self.load_id += 1;
        self.settings.selected = Some(path.clone());
        self.selected_row = Some(path.clone());
        self.media = None;
        self.texture = None;
        self.loading = !library::is_video(&path);
        self.preview_playing = false;
        self.apply_when_loaded = apply;
        self.error = None;
        self.changed();
        if library::is_video(&path) {
            self.apply_when_loaded = false;
            if !path.is_file() {
                self.error = Some("No se encontró el video local. Actualiza el álbum.".into());
            } else if apply {
                self.apply();
            }
            return;
        }
        if let Some(media) = self.engine.cached_media(&path) {
            self.texture = if self.hidden {
                None
            } else {
                Some(self.ui_ctx.load_texture(
                    "preview",
                    preview_image(&media, 0),
                    egui::TextureOptions::LINEAR,
                ))
            };
            self.media = Some(media);
            self.loading = false;
            self.apply_when_loaded = false;
            if apply {
                self.apply();
            }
            if self.hidden {
                self.media = None;
            }
            return;
        }
        if self.load_tx.send((self.load_id, path)).is_err() {
            self.loading = false;
            self.error = Some("El lector de archivos se detuvo. Reinicia ur-wallpaper.".into());
        }
    }

    fn apply(&mut self) {
        let ids: Vec<_> = self.monitors.iter().map(|m| m.id.clone()).collect();
        if self.settings.targets(&ids).is_empty() {
            self.error = Some("Elige al menos una pantalla conectada.".into());
            return;
        }
        if self
            .settings
            .selected
            .as_ref()
            .is_some_and(|p| library::is_video(p))
        {
            self.engine
                .send(Command::ApplyVideo(Box::new(self.settings.clone())));
            self.error = None;
            return;
        }
        if let Some(media) = &self.media {
            let name = self
                .settings
                .selected
                .as_ref()
                .and_then(|p| p.file_name())
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            self.engine.send(Command::Apply(
                media.clone(),
                Box::new(self.settings.clone()),
                name,
            ));
            self.error = None;
        }
    }

    fn link_folder(&mut self, path: PathBuf) {
        if !path.is_dir() {
            self.error = Some("Elige una carpeta disponible en este equipo.".into());
            return;
        }
        if !self.settings.folders.contains(&path) {
            self.settings.folders.push(path.clone());
        }
        self.navigate(Some(path), true);
        self.changed();
    }

    fn choose_folder(&mut self) {
        match platform::open_folder(self.owner) {
            Ok(Some(path)) => self.link_folder(path),
            Ok(None) => (),
            Err(error) => self.error = Some(error),
        }
    }

    fn import(&mut self, path: PathBuf) {
        if path.is_dir() {
            self.link_folder(path);
            return;
        }
        if !library::supported(&path) {
            self.error = Some("Elige una imagen, GIF, MP4 o WebM, o arrastra una carpeta.".into());
            return;
        }
        if let Some(destination) = self.settings.browse_dir.clone() {
            self.submit(FsTask::Copy {
                source: path,
                destination,
                roots: self.settings.folders.clone(),
            });
        } else {
            if !self.settings.files.contains(&path) {
                self.settings.files.push(path.clone());
            }
            self.select(path, false);
            self.changed();
            self.refresh();
        }
    }

    fn choose_file(&mut self) {
        match platform::open_file(self.owner) {
            Ok(Some(path)) => self.import(path),
            Ok(None) => (),
            Err(error) => self.error = Some(error),
        }
    }

    fn submit(&mut self, task: FsTask) {
        self.working += 1;
        self.error = None;
        self.notice = None;
        if self.fs_tx.send(task).is_err() {
            self.working = 0;
            self.error = Some("El explorador se detuvo. Reinicia ur-wallpaper.".into());
        }
    }

    fn open_dialog(&mut self, dialog: Dialog) {
        self.error = None;
        self.dialog = Some(dialog);
        self.dialog_focus = true;
    }

    fn accept_results(&mut self, ctx: &egui::Context) {
        while let Ok(loaded) = self.loaded_rx.try_recv() {
            if loaded.id != self.load_id {
                continue;
            }
            self.loading = false;
            match loaded.result {
                Ok((media, image)) => {
                    self.texture = if self.hidden {
                        None
                    } else {
                        Some(ctx.load_texture("preview", image, egui::TextureOptions::LINEAR))
                    };
                    self.media = Some(media);
                    self.preview_frame = 0;
                    self.preview_started = Instant::now();
                    if self.apply_when_loaded {
                        self.apply_when_loaded = false;
                        self.apply();
                    }
                    if self.hidden {
                        self.media = None;
                    }
                }
                Err(error) => {
                    self.error = Some(error);
                    self.apply_when_loaded = false;
                }
            }
        }
        while let Ok(result) = self.fs_rx.try_recv() {
            match result {
                FsResult::Scan(id, listing) => {
                    if id != self.scan_id {
                        continue;
                    }
                    self.scanning = false;
                    match listing {
                        Ok(list) => {
                            self.entries = list.entries;
                            self.limited = list.limited;
                            self.refilter();
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
                FsResult::Change(result) => {
                    self.working = self.working.saturating_sub(1);
                    match result {
                        Ok(change) => {
                            if change.add_album {
                                if !self.settings.folders.contains(&change.path) {
                                    self.settings.folders.push(change.path.clone());
                                }
                                self.settings.browse_dir = Some(change.path.clone());
                                self.home_filter = 0;
                            }
                            if let Some(old) = &change.old {
                                self.engine
                                    .send(Command::RemapPaths(old.clone(), change.path.clone()));
                                self.settings.remap_paths(old, &change.path);
                                if let Some(path) = &mut self.selected_row {
                                    *path = library::remap(path, old, &change.path);
                                }
                                self.back.clear();
                                if self.loading {
                                    if let Some(path) = self.settings.selected.clone() {
                                        self.select(path, false);
                                    }
                                }
                            }
                            if change.select_file {
                                self.select(change.path, false);
                            }
                            self.notice = Some(change.message.into());
                            self.changed();
                            self.refresh();
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
            }
        }
    }

    fn sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("places")
            .exact_width(198.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(PANEL).inner_margin(18.0))
            .show(ctx, |ui| {
                ui.add_space(12.0);
                let logo_id = self
                    .logo
                    .get_or_insert_with(|| {
                        let icon = crate::app_icon();
                        ctx.load_texture(
                            "app-logo",
                            egui::ColorImage::from_rgba_unmultiplied(
                                [icon.width as usize, icon.height as usize],
                                &icon.rgba,
                            ),
                            egui::TextureOptions::LINEAR,
                        )
                    })
                    .id();
                ui.horizontal(|ui| {
                    ui.image((logo_id, Vec2::splat(30.0)));
                    ui.label(RichText::new("ur-wallpaper").size(18.0).strong());
                });
                ui.add_space(32.0);
                for (filter, label) in [(0, "Mi galería"), (1, "Álbumes"), (2, "Sin álbum")] {
                    let selected = self.settings.browse_dir.is_none() && self.home_filter == filter;
                    if ui
                        .add_sized(
                            [ui.available_width(), 42.0],
                            egui::Button::new(RichText::new(label).size(15.0))
                                .fill(if selected { SELECTED } else { PANEL })
                                .stroke(egui::Stroke::NONE)
                                .corner_radius(12),
                        )
                        .clicked()
                    {
                        self.home_filter = filter;
                        self.query.clear();
                        self.navigate(None, true);
                        self.refilter();
                    }
                }
                ui.add_space(25.0);
                ui.label(RichText::new("Tus álbumes").size(12.0).color(MUTED));
                let mut open = None;
                egui::ScrollArea::vertical()
                    .max_height((ui.available_height() - 230.0).max(90.0))
                    .show(ui, |ui| {
                        if self.settings.folders.is_empty() {
                            ui.label(
                                RichText::new("Agrupa tus fondos en un lugar para cada estilo.")
                                    .color(MUTED)
                                    .size(12.0),
                            );
                        }
                        for root in &self.settings.folders {
                            let name = root
                                .file_name()
                                .unwrap_or(root.as_os_str())
                                .to_string_lossy();
                            let selected = self
                                .settings
                                .browse_dir
                                .as_ref()
                                .is_some_and(|p| p.starts_with(root));
                            if ui
                                .add(
                                    egui::Button::new(RichText::new(name).color(if selected {
                                        TEXT
                                    } else {
                                        MUTED
                                    }))
                                    .frame(false)
                                    .wrap_mode(egui::TextWrapMode::Truncate),
                                )
                                .on_hover_text(root.display().to_string())
                                .clicked()
                            {
                                open = Some(root.clone());
                            }
                        }
                    });
                if let Some(path) = open {
                    self.home_filter = 0;
                    self.navigate(Some(path), true);
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    if ui
                        .add_sized(
                            [ui.available_width(), 36.0],
                            egui::Button::new("Preferencias")
                                .fill(PANEL)
                                .stroke(egui::Stroke::NONE)
                                .corner_radius(10),
                        )
                        .clicked()
                    {
                        self.show_settings = true;
                    }
                    ui.label(
                        RichText::new("Solo tu equipo. Sin nube.")
                            .size(11.0)
                            .color(MUTED),
                    );
                    ui.add_space(14.0);
                    let state = self.engine.snapshot();
                    egui::Frame::new()
                        .fill(RAISED)
                        .inner_margin(12.0)
                        .corner_radius(12)
                        .show(ui, |ui| {
                            ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new("En tu escritorio").size(11.0).color(MUTED));
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(if state.active {
                                            state.name.as_str()
                                        } else {
                                            "Elige tu próximo fondo"
                                        })
                                        .size(13.0),
                                    )
                                    .truncate(),
                                );
                                if state.active && ui.small_button("Ver controles").clicked() {
                                    if let Some(applied) = state.applied {
                                        self.select(applied.path, false);
                                        self.show_controls = true;
                                    }
                                }
                            });
                        });
                });
            });
    }

    fn toolbar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("navigation")
            .frame(
                egui::Frame::new()
                    .fill(BASE)
                    .inner_margin(egui::Margin::symmetric(28, 20)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if self.settings.browse_dir.is_some()
                        && ui.button("‹").on_hover_text("Volver").clicked()
                    {
                        self.go_up();
                    }
                    let title = self
                        .settings
                        .browse_dir
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| match self.home_filter {
                            1 => "Álbumes".into(),
                            2 => "Sin álbum".into(),
                            _ => "Tu galería".into(),
                        });
                    ui.label(RichText::new(title).size(32.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("+ Álbum").color(BASE).strong())
                                    .fill(BLUE)
                                    .corner_radius(16),
                            )
                            .clicked()
                        {
                            if let Some(parent) = self.settings.browse_dir.clone() {
                                self.open_dialog(Dialog::Create {
                                    parent,
                                    name: String::new(),
                                });
                            } else {
                                self.open_dialog(Dialog::Album {
                                    name: String::new(),
                                });
                            }
                        }
                        ui.add_enabled_ui(self.working == 0, |ui| {
                            ui.menu_button("Importar", |ui| {
                                if ui.button("Imágenes, GIF y videos…").clicked() {
                                    ui.close_menu();
                                    self.choose_file();
                                }
                                if ui.button("Carpeta existente…").clicked() {
                                    ui.close_menu();
                                    self.choose_folder();
                                }
                            });
                        });
                    });
                });
                let albums = self
                    .entries
                    .iter()
                    .filter(|e| e.kind == Kind::Folder)
                    .count();
                let photos = self.entries.len() - albums;
                ui.label(
                    RichText::new(if self.scanning {
                        "Preparando tu colección…".into()
                    } else {
                        format!(
                            "{} fondo{} · {} álbum{}",
                            photos,
                            if photos == 1 { "" } else { "s" },
                            albums,
                            if albums == 1 { "" } else { "es" }
                        )
                    })
                    .size(13.0)
                    .color(MUTED),
                );
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    let search = ui.add(
                        egui::TextEdit::singleline(&mut self.query)
                            .id_salt("search")
                            .hint_text("Buscar en esta vista…")
                            .desired_width((ui.available_width() - 220.0).max(100.0))
                            .margin(egui::Margin::symmetric(12, 9)),
                    );
                    if self.search_focus {
                        search.request_focus();
                        self.search_focus = false;
                    }
                    let previous = self.filter;
                    egui::ComboBox::from_id_salt("file-filter")
                        .width(85.0)
                        .selected_text(match self.filter {
                            1 => "Imágenes",
                            2 => "GIF",
                            3 => "Videos",
                            _ => "Todos",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.filter, 0, "Todos");
                            ui.selectable_value(&mut self.filter, 1, "Imágenes");
                            ui.selectable_value(&mut self.filter, 2, "GIF");
                            ui.selectable_value(&mut self.filter, 3, "Videos");
                        });
                    if search.changed() || previous != self.filter {
                        self.refilter();
                    }
                    if ui
                        .button("Actualizar")
                        .on_hover_text("Volver a leer los archivos · F5")
                        .clicked()
                    {
                        self.refresh();
                    }
                });
            });
    }

    fn explorer(&mut self, ui: &mut egui::Ui) {
        if self.scanning {
            ui.add_space(30.0);
            ui.colored_label(MUTED, "Un momento, estamos abriendo este álbum…");
            return;
        }
        if self.filtered.is_empty() {
            ui.add_space(42.0);
            ui.heading(if self.query.is_empty() {
                "Tu próximo fondo empieza aquí"
            } else {
                "No encontramos ese nombre"
            });
            ui.label(
                RichText::new(if self.query.is_empty() {
                    "Crea un álbum o añade una carpeta de tu equipo."
                } else {
                    "Prueba con otra búsqueda o cambia el filtro."
                })
                .color(MUTED),
            );
            if self.query.is_empty() {
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if ui.button("Crear álbum").clicked() {
                        self.open_dialog(Dialog::Album {
                            name: String::new(),
                        });
                    }
                    if ui.button("Añadir carpeta existente").clicked() {
                        self.choose_folder();
                    }
                });
            }
            return;
        }
        let columns = (((ui.available_width() + 20.0) / 210.0).floor() as usize).max(1);
        let tile_width = (ui.available_width() - 20.0 * (columns - 1) as f32) / columns as f32;
        let row_height = tile_width + 64.0;
        let rows = self.filtered.len().div_ceil(columns);
        let mut selected = None;
        let mut rename = None;
        let mut moving = None;
        let mut remove = None;
        let mut unlink = None;
        let active: Vec<_> = self
            .engine
            .snapshot()
            .screens
            .into_iter()
            .map(|s| s.applied.path)
            .collect();
        egui::ScrollArea::vertical()
            .id_salt("gallery-scroll")
            .auto_shrink([false, false])
            .show_rows(ui, row_height, rows, |ui, range| {
                for row in range {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 20.0;
                        for column in 0..columns {
                            let visible = row * columns + column;
                            if visible >= self.filtered.len() {
                                break;
                            }
                            let item = &self.entries[self.filtered[visible]];
                            let is_album = item.kind == Kind::Folder;
                            let (rect, response) = ui.allocate_exact_size(
                                Vec2::new(tile_width, row_height - 8.0),
                                egui::Sense::click(),
                            );
                            response.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::WidgetType::SelectableLabel,
                                    true,
                                    self.selected_row.as_ref() == Some(&item.path),
                                    &item.name,
                                )
                            });
                            let cover =
                                egui::Rect::from_min_size(rect.min, Vec2::splat(tile_width));
                            if is_album {
                                ui.painter().rect_filled(
                                    egui::Rect::from_min_max(
                                        cover.min + Vec2::new(10.0, -5.0),
                                        cover.max - Vec2::new(10.0, 0.0),
                                    ),
                                    14,
                                    RAISED,
                                );
                            }
                            ui.painter().rect_filled(cover, 14, PANEL);
                            if let Some((texture, size)) = self.thumbnails.get(&item.path, is_album)
                            {
                                let uv = cover_uv(size, cover.size());
                                egui::Image::new((texture, size))
                                    .uv(uv)
                                    .maintain_aspect_ratio(false)
                                    .fit_to_exact_size(cover.size())
                                    .corner_radius(14)
                                    .paint_at(ui, cover);
                            } else {
                                let icon =
                                    egui::Rect::from_center_size(cover.center(), Vec2::splat(42.0));
                                item_icon(ui.painter(), icon, item.kind);
                            }
                            if response.hovered() || response.has_focus() {
                                ui.painter().rect_stroke(
                                    cover.shrink(1.0),
                                    14,
                                    egui::Stroke::new(1.0_f32, BLUE),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            if !is_album && active.contains(&item.path) {
                                let badge = egui::Rect::from_min_size(
                                    cover.min + Vec2::splat(10.0),
                                    Vec2::new(62.0, 23.0),
                                );
                                ui.painter().rect_filled(badge, 12, BLUE);
                                ui.painter().text(
                                    badge.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "En uso",
                                    FontId::proportional(11.0),
                                    BASE,
                                );
                            } else if matches!(item.kind, Kind::Gif | Kind::Video) {
                                let badge = egui::Rect::from_min_size(
                                    cover.min + Vec2::splat(10.0),
                                    Vec2::new(37.0, 23.0),
                                );
                                ui.painter().rect_filled(badge, 8, BASE.gamma_multiply(0.9));
                                ui.painter().text(
                                    badge.center(),
                                    egui::Align2::CENTER_CENTER,
                                    if item.kind == Kind::Video {
                                        "▶"
                                    } else {
                                        "GIF"
                                    },
                                    FontId::proportional(11.0),
                                    TEXT,
                                );
                            }
                            let caption = egui::Rect::from_min_size(
                                cover.left_bottom() + Vec2::new(1.0, 10.0),
                                Vec2::new(tile_width - 2.0, 22.0),
                            );
                            ui.put(
                                caption,
                                egui::Label::new(
                                    RichText::new(if is_album {
                                        item.name.clone()
                                    } else {
                                        item.path
                                            .file_stem()
                                            .unwrap_or(item.path.as_os_str())
                                            .to_string_lossy()
                                            .into_owned()
                                    })
                                    .size(15.0)
                                    .strong(),
                                )
                                .halign(egui::Align::Min)
                                .truncate(),
                            );
                            ui.painter().text(
                                caption.left_bottom() + Vec2::new(0.0, 14.0),
                                egui::Align2::LEFT_CENTER,
                                if is_album {
                                    "Álbum local".into()
                                } else {
                                    format_bytes(item.bytes)
                                },
                                FontId::proportional(12.0),
                                MUTED,
                            );
                            let response = response.on_hover_text(item.path.display().to_string());
                            if response.clicked()
                                || (response.has_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                            {
                                selected = Some((item.path.clone(), item.kind, false));
                            }
                            if response.double_clicked() && !is_album {
                                selected = Some((item.path.clone(), item.kind, true));
                            }
                            response.context_menu(|ui| {
                                if ui
                                    .button(if is_album {
                                        "Abrir álbum"
                                    } else {
                                        "Usar como fondo"
                                    })
                                    .clicked()
                                {
                                    selected = Some((item.path.clone(), item.kind, !is_album));
                                    ui.close_menu();
                                }
                                if self.settings.folders.contains(&item.path) {
                                    if ui.button("Quitar álbum de la galería").clicked() {
                                        unlink = Some(item.path.clone());
                                        ui.close_menu();
                                    }
                                } else if self.settings.browse_dir.is_some() {
                                    if ui
                                        .add_enabled(
                                            self.working == 0,
                                            egui::Button::new("Renombrar…"),
                                        )
                                        .clicked()
                                    {
                                        rename = Some(item.path.clone());
                                        ui.close_menu();
                                    }
                                    if ui
                                        .add_enabled(
                                            self.working == 0,
                                            egui::Button::new("Mover a otro álbum…"),
                                        )
                                        .clicked()
                                    {
                                        moving = Some(item.path.clone());
                                        ui.close_menu();
                                    }
                                } else if ui.button("Quitar de la galería").clicked() {
                                    remove = Some(item.path.clone());
                                    ui.close_menu();
                                }
                            });
                        }
                    });
                }
            });
        if let Some((path, kind, apply)) = selected {
            if kind == Kind::Folder {
                self.home_filter = 0;
                self.navigate(Some(path), true);
            } else {
                self.select(path, apply);
                self.show_controls = true;
            }
        }
        if let Some(source) = rename {
            let name = source
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            self.open_dialog(Dialog::Rename { source, name });
        }
        if let Some(source) = moving {
            self.open_dialog(Dialog::Move {
                source,
                destination: self
                    .settings
                    .browse_dir
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            });
        }
        if let Some(path) = remove {
            self.settings.files.retain(|p| p != &path);
            if self.selected_row.as_ref() == Some(&path) {
                self.clear_selection();
            }
            self.changed();
            self.refresh();
        }
        if let Some(root) = unlink {
            self.settings.folders.retain(|p| p != &root);
            self.changed();
            self.refresh();
        }
    }

    fn preview(&mut self, ui: &mut egui::Ui) {
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 182.0), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 6.0, BASE);
        if let Some(texture) = &self.texture {
            let aspect = self
                .monitors
                .get(self.settings.monitor)
                .map(|m| {
                    (m.rect.right - m.rect.left).max(1) as f32
                        / (m.rect.bottom - m.rect.top).max(1) as f32
                })
                .unwrap_or(16.0 / 9.0);
            let size = if rect.width() / rect.height() > aspect {
                Vec2::new(rect.height() * aspect, rect.height())
            } else {
                Vec2::new(rect.width(), rect.width() / aspect)
            };
            let screen = egui::Rect::from_center_size(rect.center(), size);
            painter.rect_filled(screen, 0.0, Color32::from_rgb(15, 21, 32));
            let size = texture.size_vec2();
            let (source, dest) = ur_wallpaper::model::placement(
                size.x as i32,
                size.y as i32,
                screen.width() as i32,
                screen.height() as i32,
                self.settings.fit,
            );
            let dest = egui::Rect::from_min_size(
                screen.min + Vec2::new(dest[0] as f32, dest[1] as f32),
                Vec2::new(dest[2] as f32, dest[3] as f32),
            );
            let uv = egui::Rect::from_min_max(
                egui::pos2(source[0] as f32 / size.x, source[1] as f32 / size.y),
                egui::pos2(
                    (source[0] + source[2]) as f32 / size.x,
                    (source[1] + source[3]) as f32 / size.y,
                ),
            );
            painter.image(texture.id(), dest, uv, Color32::WHITE);
        } else {
            let icon = egui::Rect::from_center_size(
                rect.center() - Vec2::new(0.0, 18.0),
                Vec2::splat(37.0),
            );
            item_icon(
                &painter,
                icon,
                if self
                    .selected_row
                    .as_ref()
                    .is_some_and(|p| self.settings.selected.as_ref() != Some(p))
                {
                    Kind::Folder
                } else {
                    if self
                        .settings
                        .selected
                        .as_ref()
                        .is_some_and(|p| library::is_video(p))
                    {
                        Kind::Video
                    } else {
                        Kind::Image
                    }
                },
            );
            painter.text(
                rect.center() + Vec2::new(0.0, 35.0),
                egui::Align2::CENTER_CENTER,
                if self.loading {
                    "Preparando vista previa…"
                } else {
                    if self
                        .settings
                        .selected
                        .as_ref()
                        .is_some_and(|p| library::is_video(p))
                    {
                        "Video local · reproducción en el escritorio"
                    } else {
                        "Selecciona un fondo"
                    }
                },
                FontId::proportional(13.0),
                MUTED,
            );
        }
    }

    fn inspector(&mut self, ctx: &egui::Context) {
        if !self.show_controls {
            return;
        }
        let mut close = false;
        egui::SidePanel::right("inspector")
            .default_width(330.0)
            .min_width(300.0)
            .max_width(400.0)
            .resizable(true)
            .frame(egui::Frame::new().fill(PANEL).inner_margin(22.0))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Tu próximo fondo").size(18.0).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("×").clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(12.0);
                    self.preview(ui);
                    ui.add_space(8.0);
                    if let Some(path) = &self.selected_row {
                        ui.label(
                            RichText::new(
                                path.file_stem()
                                    .unwrap_or(path.as_os_str())
                                    .to_string_lossy(),
                            )
                            .size(19.0)
                            .strong(),
                        );
                    }
                    if let Some(media) = &self.media {
                        ui.label(
                            RichText::new(format!(
                                "{} × {} · {}",
                                media.original_size[0],
                                media.original_size[1],
                                if media.animated() {
                                    "GIF animado"
                                } else {
                                    "Imagen"
                                }
                            ))
                            .size(12.0)
                            .color(MUTED),
                        );
                        if media.animated()
                            && ui
                                .button(if self.preview_playing {
                                    "Detener vista previa"
                                } else {
                                    "Animar vista previa"
                                })
                                .clicked()
                        {
                            self.preview_playing = !self.preview_playing;
                            self.preview_started = Instant::now();
                        }
                    }
                    ui.add_space(15.0);
                    if ui
                        .add_enabled(
                            self.media.is_some()
                                || self
                                    .settings
                                    .selected
                                    .as_ref()
                                    .is_some_and(|p| library::is_video(p) && p.is_file()),
                            egui::Button::new(
                                RichText::new("Usar como fondo").color(BASE).strong(),
                            )
                            .fill(BLUE)
                            .corner_radius(18)
                            .min_size(Vec2::new(ui.available_width(), 43.0)),
                        )
                        .clicked()
                    {
                        self.apply();
                    }
                    ui.add_space(12.0);
                    let before = (
                        self.settings.monitor,
                        self.settings.fit,
                        self.settings.monitor_target,
                        self.settings.selected_monitors.clone(),
                    );
                    egui::CollapsingHeader::new("Pantallas y encuadre")
                        .default_open(true)
                        .show(ui, |ui| {
                            ui.radio_value(
                                &mut self.settings.monitor_target,
                                MonitorTarget::One,
                                "Una pantalla",
                            );
                            ui.radio_value(
                                &mut self.settings.monitor_target,
                                MonitorTarget::All,
                                "Todas las pantallas",
                            );
                            ui.radio_value(
                                &mut self.settings.monitor_target,
                                MonitorTarget::Selected,
                                "Elegir varias",
                            );
                            if self.settings.monitor_target == MonitorTarget::One {
                                egui::ComboBox::from_id_salt("monitor")
                                    .width(ui.available_width() - 8.0)
                                    .selected_text(
                                        self.monitors
                                            .get(self.settings.monitor)
                                            .map(|m| m.label.as_str())
                                            .unwrap_or("Elige pantalla"),
                                    )
                                    .show_ui(ui, |ui| {
                                        for (i, monitor) in self.monitors.iter().enumerate() {
                                            ui.selectable_value(
                                                &mut self.settings.monitor,
                                                i,
                                                &monitor.label,
                                            );
                                        }
                                    });
                            } else if self.settings.monitor_target == MonitorTarget::Selected {
                                for monitor in &self.monitors {
                                    let mut checked =
                                        self.settings.selected_monitors.contains(&monitor.id);
                                    if ui.checkbox(&mut checked, &monitor.label).changed() {
                                        self.settings
                                            .selected_monitors
                                            .retain(|id| id != &monitor.id);
                                        if checked {
                                            self.settings
                                                .selected_monitors
                                                .push(monitor.id.clone());
                                        }
                                    }
                                }
                            }
                            ui.label(
                                RichText::new(
                                    "Solo se reemplaza el fondo de las pantallas elegidas.",
                                )
                                .size(12.0)
                                .color(MUTED),
                            );
                            egui::ComboBox::from_id_salt("fit")
                                .selected_text(self.settings.fit.label())
                                .show_ui(ui, |ui| {
                                    for fit in [Fit::Fill, Fit::Fit, Fit::Stretch] {
                                        ui.selectable_value(
                                            &mut self.settings.fit,
                                            fit,
                                            fit.label(),
                                        );
                                    }
                                });
                            if ui.small_button("Actualizar pantallas").clicked() {
                                self.monitors = platform::monitors();
                            }
                        });
                    if before
                        != (
                            self.settings.monitor,
                            self.settings.fit,
                            self.settings.monitor_target,
                            self.settings.selected_monitors.clone(),
                        )
                    {
                        self.changed();
                    }
                    let state = self.engine.snapshot();
                    if state.active {
                        ui.add_space(20.0);
                        ui.separator();
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("Ahora en tu escritorio")
                                .color(MUTED)
                                .size(12.0),
                        );
                        for screen in state.screens {
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(format!(
                                    "Pantalla {} · {}",
                                    screen.applied.monitor + 1,
                                    screen.name
                                ))
                                .strong(),
                            );
                            ui.label(
                                RichText::new(screen.playback.label())
                                    .size(12.0)
                                    .color(MUTED),
                            );
                            if let Some(decoder) = &screen.decoder {
                                ui.label(
                                    RichText::new(if decoder == "no" || decoder.is_empty() {
                                        "Video · decodificación por CPU".to_owned()
                                    } else {
                                        format!("Video · GPU ({decoder})")
                                    })
                                    .size(11.0)
                                    .color(MUTED),
                                );
                            }
                            ui.horizontal(|ui| {
                                let paused = screen.playback == Playback::Manual;
                                if ui
                                    .button(if paused { "Reanudar" } else { "Pausar" })
                                    .clicked()
                                {
                                    self.engine.send(Command::PauseMonitor(
                                        screen.applied.device.clone().unwrap_or_default(),
                                        !paused,
                                    ));
                                }
                                if ui.button("Quitar fondo").clicked() {
                                    self.engine.send(Command::StopMonitor(
                                        screen.applied.device.clone().unwrap_or_default(),
                                    ));
                                }
                            });
                        }
                    }
                });
            });
        if close {
            self.show_controls = false;
            self.preview_playing = false;
            self.clear_selection();
        }
    }

    fn settings_dialog(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = true;
        egui::Window::new("Preferencias").open(&mut open).collapsible(false).resizable(false).default_width(420.0)
            .anchor(egui::Align2::CENTER_CENTER,Vec2::ZERO).show(ctx,|ui|{
            ui.label(RichText::new("ur-wallpaper, sin interrumpirte").size(22.0).strong());
            ui.add_space(12.0);
            if ui.checkbox(&mut self.settings.start_with_windows,"Iniciar con Windows").changed(){
                match startup::set_enabled(self.settings.start_with_windows){Ok(())=>self.changed(),Err(error)=>{self.settings.start_with_windows = !self.settings.start_with_windows;self.error=Some(error);}}
            }
            ui.label(RichText::new("Restaura tus fondos por pantalla y se queda en la bandeja, sin abrir la galería.").color(MUTED).size(12.0));
            ui.add_space(12.0);ui.separator();ui.add_space(8.0);
            ui.label(RichText::new("Consumo de recursos").strong());
            ui.label(RichText::new("Límite de animación para GIF").size(12.0).color(MUTED));
            let before=(self.settings.fps,self.settings.pause_fullscreen,self.settings.pause_battery);
            ui.add(egui::Slider::new(&mut self.settings.fps,1..=60).suffix(" FPS"));
            if ui.small_button("Modo tranquilo · 12 FPS").clicked(){self.settings.fps=12;}
            ui.checkbox(&mut self.settings.pause_fullscreen,"Pausar en pantalla completa");
            ui.checkbox(&mut self.settings.pause_battery,"Pausar con batería");
            if before!=(self.settings.fps,self.settings.pause_fullscreen,self.settings.pause_battery){self.changed();}
            ui.label(RichText::new("Los cambios se usan al aplicar un fondo. Los videos mantienen sus FPS originales, sin audio y con GPU cuando está disponible. Para menor consumo, usa 1080p a 24–30 FPS.").size(12.0).color(MUTED));
            ui.add_space(15.0);ui.separator();ui.add_space(8.0);
            ui.label("Cerrar la ventana mantiene tu fondo en la bandeja.");
            if ui.button("Salir de ur-wallpaper").clicked(){self.exit_requested=true;ctx.request_repaint();}
            if let Some(error)=&self.error{ui.colored_label(Color32::from_rgb(249,181,174),error);}
        });
        self.show_settings = open;
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let mut open = true;
        let mut submit = false;
        let mut cancel = false;
        let title = match dialog {
            Dialog::Album { .. } => "Nuevo álbum",
            Dialog::Create { .. } => "Nueva carpeta",
            Dialog::Rename { .. } => "Renombrar",
            Dialog::Move { .. } => "Mover a una carpeta",
        };
        egui::Window::new(title)
            .id(egui::Id::new("file-operation"))
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .open(&mut open)
            .show(ctx, |ui| {
                let edit = match &mut dialog {
                    Dialog::Album { name } => {
                        ui.label("Dale un nombre a tu álbum. Podrás añadir tus fondos después.");
                        ui.add(
                            egui::TextEdit::singleline(name)
                                .desired_width(400.0)
                                .hint_text("Por ejemplo, Paisajes"),
                        )
                    }
                    Dialog::Create { parent, name } => {
                        ui.label(
                            RichText::new(parent.display().to_string())
                                .size(12.0)
                                .color(MUTED),
                        );
                        ui.add(
                            egui::TextEdit::singleline(name)
                                .desired_width(400.0)
                                .hint_text("Nombre de carpeta"),
                        )
                    }
                    Dialog::Rename { source, name } => {
                        ui.label(
                            RichText::new(source.display().to_string())
                                .size(12.0)
                                .color(MUTED),
                        );
                        ui.add(egui::TextEdit::singleline(name).desired_width(400.0))
                    }
                    Dialog::Move {
                        source,
                        destination,
                    } => {
                        ui.label(format!(
                            "Mover {}",
                            source.file_name().unwrap_or_default().to_string_lossy()
                        ));
                        ui.label(
                            RichText::new(
                                "Elige un destino dentro de las carpetas de tu biblioteca.",
                            )
                            .color(MUTED),
                        );
                        let edit =
                            ui.add(egui::TextEdit::singleline(destination).desired_width(400.0));
                        if ui.button("Elegir carpeta…").clicked() {
                            match platform::open_folder(self.owner) {
                                Ok(Some(path)) => *destination = path.display().to_string(),
                                Ok(None) => (),
                                Err(error) => self.error = Some(error),
                            }
                        }
                        edit
                    }
                };
                if self.dialog_focus {
                    edit.request_focus();
                    self.dialog_focus = false;
                }
                if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    submit = true;
                }
                if let Some(error) = &self.error {
                    ui.colored_label(Color32::from_rgb(249, 181, 174), error);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Guardar").clicked() {
                        submit = true;
                    }
                    if ui.button("Cancelar").clicked() {
                        cancel = true;
                    }
                });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        if submit {
            let roots = self.settings.folders.clone();
            let invalid = match &dialog {
                Dialog::Album { name }
                | Dialog::Create { name, .. }
                | Dialog::Rename { name, .. } => library::valid_name(name).err(),
                Dialog::Move { destination, .. } if destination.trim().is_empty() => {
                    Some("Elige una carpeta de destino.".into())
                }
                _ => None,
            };
            if let Some(error) = invalid {
                self.error = Some(error);
                self.dialog = Some(dialog);
                return;
            }
            let task = match dialog {
                Dialog::Album { name } => FsTask::CreateAlbum { name },
                Dialog::Create { parent, name } => FsTask::Create {
                    parent,
                    name,
                    roots,
                },
                Dialog::Rename { source, name } => FsTask::Rename {
                    source,
                    name,
                    roots,
                },
                Dialog::Move {
                    source,
                    destination,
                } => FsTask::Move {
                    source,
                    destination: PathBuf::from(destination),
                    roots,
                },
            };
            self.submit(task);
        } else if open && !cancel {
            self.dialog = Some(dialog);
        }
    }
}

impl eframe::App for WallpaperApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.owner = frame
            .window_handle()
            .ok()
            .and_then(|handle| match handle.as_raw() {
                RawWindowHandle::Win32(win) => Some(win.hwnd.get() as _),
                _ => None,
            })
            .unwrap_or(null_mut());
        if self.lifecycle(ctx) {
            return;
        }
        self.accept_results(ctx);
        self.sync_engine();
        if self.hidden {
            // Viewport commands request a repaint, so issue them only when
            // changing visibility, never on every hidden frame.
            self.persist(ctx);
            return;
        }
        if ctx.input(|i| i.viewport().minimized == Some(true)) {
            self.preview_playing = false;
            self.thumbnails.set_visible(false);
            self.persist(ctx);
            return;
        }
        self.thumbnails.set_visible(true);
        self.thumbnails.poll(ctx);
        let drops = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect::<Vec<_>>()
        });
        for path in drops {
            self.import(path);
        }
        if self.dialog.is_none() {
            if ctx.input(|i| i.key_pressed(egui::Key::F5)) {
                self.refresh();
            }
            if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::F)) {
                self.search_focus = true;
            }
            if !ctx.wants_keyboard_input() {
                if ctx.input(|i| i.key_pressed(egui::Key::Backspace)) {
                    self.go_up();
                }
                if ctx.input(|i| i.key_pressed(egui::Key::F2)) && self.settings.browse_dir.is_some()
                {
                    if let Some(source) = self.selected_row.clone() {
                        let name = source
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        self.open_dialog(Dialog::Rename { source, name });
                    }
                }
            }
        }
        self.sidebar(ctx);
        let state = self.engine.snapshot();
        egui::TopBottomPanel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(18, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        if state.active {
                            Color32::from_rgb(126, 190, 165)
                        } else {
                            MUTED
                        },
                        "●",
                    );
                    ui.label(state.playback.map(|p| p.label()).unwrap_or("Listo"));
                    if state.active {
                        ui.label(RichText::new(&state.name).size(12.0).color(MUTED));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(if self.working > 0 {
                                "Organizando archivos…".into()
                            } else if self.scanning {
                                "Leyendo carpeta…".into()
                            } else {
                                format!("{} elementos  ·  Solo fondos", self.filtered.len())
                            })
                            .size(12.0)
                            .color(MUTED),
                        );
                    });
                });
            });
        self.toolbar(ctx);
        self.inspector(ctx);
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BASE).inner_margin(egui::Margin::symmetric(28,16))).show(ctx,|ui|{
            if let Some(error)=self.error.as_ref().or(state.error.as_ref()){
                egui::Frame::new().fill(Color32::from_rgb(63,35,39)).inner_margin(10.0).corner_radius(4.0).show(ui,|ui|{ui.colored_label(Color32::from_rgb(249,181,174),error);});
            }else if let Some(notice)=&self.notice{ui.label(RichText::new(notice).color(BLUE).size(12.0));}
            if self.limited{ui.label(RichText::new("Se muestran hasta 50 000 elementos. Divide esta carpeta en subcarpetas.").color(FOLDER).size(12.0));}
            self.explorer(ui);
        });
        self.dialogs(ctx);
        self.settings_dialog(ctx);
        if self.preview_playing {
            if let Some(media) = &self.media {
                let index = media.frame_at(self.preview_started.elapsed());
                if self.preview_frame != index {
                    let image = preview_image(media, index);
                    if let Some(texture) = &mut self.texture {
                        texture.set(image, egui::TextureOptions::LINEAR);
                    }
                    self.preview_frame = index;
                }
            }
            ctx.request_repaint_after(Duration::from_millis(84));
        }
        self.persist(ctx);
    }
}
impl Drop for WallpaperApp {
    fn drop(&mut self) {
        // Finish queued mutations before the process exits, and persist any
        // remapped references whose result arrived after the window closed.
        let _ = self.fs_tx.send(FsTask::Shutdown);
        if let Some(worker) = self.fs_thread.take() {
            let _ = worker.join();
        }
        self.sync_engine();
        for result in self.fs_rx.try_iter() {
            if let FsResult::Change(Ok(change)) = result {
                if change.add_album && !self.settings.folders.contains(&change.path) {
                    self.settings.folders.push(change.path.clone());
                }
                if let Some(old) = change.old {
                    self.settings.remap_paths(&old, &change.path);
                }
            }
        }
        let _ = self.settings.save();
    }
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / 1048576.0)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

fn item_icon(painter: &egui::Painter, rect: egui::Rect, kind: Kind) {
    if kind == Kind::Video {
        painter.circle_stroke(
            rect.center(),
            rect.width() * 0.48,
            egui::Stroke::new(1.4_f32, BLUE),
        );
        painter.add(egui::Shape::convex_polygon(
            vec![
                rect.center() + Vec2::new(-5.0, -9.0),
                rect.center() + Vec2::new(10.0, 0.0),
                rect.center() + Vec2::new(-5.0, 9.0),
            ],
            BLUE,
            egui::Stroke::NONE,
        ));
    } else if kind == Kind::Folder {
        painter.rect_stroke(
            rect.translate(Vec2::new(4.0, -4.0)).shrink(2.0),
            5.0,
            egui::Stroke::new(1.4_f32, MUTED),
            egui::StrokeKind::Inside,
        );
        let front = rect.translate(Vec2::new(-2.0, 3.0)).shrink(2.0);
        painter.rect_filled(front, 5.0, PANEL);
        item_icon(painter, front, Kind::Image);
    } else {
        painter.rect_stroke(
            rect,
            2.0,
            egui::Stroke::new(1.4_f32, BLUE),
            egui::StrokeKind::Inside,
        );
        painter.circle_filled(
            rect.min + Vec2::new(rect.width() * 0.72, rect.height() * 0.29),
            rect.width() * 0.1,
            BLUE,
        );
        painter.add(egui::Shape::line(
            vec![
                rect.left_bottom() + Vec2::new(3.0, -3.0),
                rect.center() + Vec2::new(-2.0, 0.0),
                rect.right_bottom() + Vec2::new(-3.0, -3.0),
            ],
            egui::Stroke::new(1.4_f32, BLUE),
        ));
    }
}

fn cover_uv(source: Vec2, target: Vec2) -> egui::Rect {
    let source_aspect = source.x / source.y.max(1.0);
    let target_aspect = target.x / target.y.max(1.0);
    if source_aspect > target_aspect {
        let fraction = target_aspect / source_aspect;
        egui::Rect::from_min_max(
            egui::pos2((1.0 - fraction) * 0.5, 0.0),
            egui::pos2((1.0 + fraction) * 0.5, 1.0),
        )
    } else {
        let fraction = source_aspect / target_aspect;
        egui::Rect::from_min_max(
            egui::pos2(0.0, (1.0 - fraction) * 0.5),
            egui::pos2(1.0, (1.0 + fraction) * 0.5),
        )
    }
}
