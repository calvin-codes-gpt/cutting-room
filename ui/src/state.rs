//! What every screen shares: the open project, settings, FFmpeg, toasts, autosave,
//! and a small event queue in place of the old emit()/on() bus.

use crate::gfx::Frame;
use cr_core::ffmpeg::{self, Info};
use cr_core::project::{self, Project};
use cr_core::settings::Settings;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Edit,
    Review,
    Thumbs,
    Export,
}

/// Things one screen asks another (or the shell) to do. Handled after the frame that raised them.
#[derive(Debug, Clone)]
pub enum Event {
    /// Open a file on the Review tab (a source clip or a render).
    ReviewOpen { path: String, media_id: Option<String>, render_id: Option<String> },
    /// Add a picture (a frame from the editor) to the thumbnail maker as a photo layer.
    ThumbAddImage { frame: Arc<Frame>, name: String },
    /// Import files into the project (Edit tab).
    Import(Vec<PathBuf>),
    OpenRender,
    OpenColab,
    Tab(Tab),
    /// A render or a pack was added or removed.
    RendersChanged,
    /// The project's canvas size changed.
    CanvasChanged,
    /// The review notes changed (timeline markers).
    ReviewChanged,
    /// Show a file in Explorer (toast actions).
    ShowFile(String),
    /// Undo the last deleted review note (from the toast).
    ReviewUndoDelete,
}

pub struct Toast {
    pub msg: String,
    pub action: Option<(String, Event)>,
    pub until: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saved {
    Saved,
    Saving,
    Failed,
}

pub struct Studio {
    pub settings: Settings,
    ff: Option<Info>,
    ff_rx: Option<Receiver<Info>>,
    pub dir: Option<PathBuf>,
    pub project: Option<Project>,
    pub tab: Tab,
    pub saved: Saved,
    dirty_at: Option<Instant>,
    pub toast: Option<Toast>,
    pub events: Vec<Event>,
    pub ctx: egui::Context,
    /// Bumped whenever a different project is opened, so screens can reset.
    pub project_gen: u64,
    /// project.json as this window last read or wrote it, and when: what another program's changes are compared with.
    synced: String,
    stamp: project::Stamp,
    /// Set by a background thread when project.json was written (by this window or another program).
    touched: Arc<AtomicBool>,
    /// Another program's change was just taken in (the editor adds an undo step).
    pub external: bool,
}

impl Studio {
    pub fn new(ctx: egui::Context) -> Self {
        let settings = Settings::load();
        let mut s = Studio { settings, ff: None, ff_rx: None, dir: None, project: None, tab: Tab::Edit, saved: Saved::Saved, dirty_at: None, toast: None, events: vec![], ctx, project_gen: 0, synced: String::new(), stamp: None, touched: Default::default(), external: false };
        s.relocate_ffmpeg();
        s
    }

    /* ---------- FFmpeg ---------- */

    /// Looks for FFmpeg again in the background (after the setting changed).
    pub fn relocate_ffmpeg(&mut self) {
        let pref = self.settings.ffmpeg_path();
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(ffmpeg::locate(pref.as_deref()));
            ctx.request_repaint();
        });
        self.ff = None;
        self.ff_rx = Some(rx);
    }
    /// FFmpeg's location, once known (None while still looking).
    pub fn ff_info(&mut self) -> Option<&Info> {
        if let Some(rx) = &self.ff_rx {
            if let Ok(i) = rx.try_recv() {
                self.ff = Some(i);
                self.ff_rx = None;
            }
        }
        self.ff.as_ref()
    }
    /// FFmpeg, or a message saying it is missing.
    pub fn ff(&mut self) -> Result<Info, String> {
        // Never wait here: on a busy computer the search can take many seconds, and it must not
        // freeze the window or be given up on.
        self.ff_info();
        match &self.ff {
            Some(i) if i.ok => Ok(i.clone()),
            Some(_) => Err("FFmpeg not found. Set its location in Settings.".into()),
            None => Err("Still looking for FFmpeg. Try again in a moment.".into()),
        }
    }

    /* ---------- project ---------- */

    pub fn p(&self) -> &Project {
        self.project.as_ref().expect("a project is open")
    }
    pub fn pm(&mut self) -> &mut Project {
        self.project.as_mut().expect("a project is open")
    }
    pub fn has_project(&self) -> bool {
        self.project.is_some()
    }
    pub fn dir(&self) -> &Path {
        self.dir.as_deref().unwrap_or(Path::new("."))
    }
    /// A project-relative path made absolute.
    pub fn abs(&self, rel: &str) -> PathBuf {
        project::abs(self.dir(), rel)
    }
    /// The path relative to the project folder when it is inside it (with / separators), else as is.
    pub fn rel(&self, p: &Path) -> String {
        match p.strip_prefix(self.dir()) {
            Ok(r) => r.to_string_lossy().replace('\\', "/"),
            Err(_) => p.to_string_lossy().into_owned(),
        }
    }

    pub fn open_project(&mut self, dir: &Path) -> Result<(), String> {
        self.save_now();
        if self.saved == Saved::Failed {
            return Err("The open project could not be saved, so it was left open. Check the disk, then try again.".into());
        }
        // Read before the file itself: a change made in between is then noticed, not missed.
        let at = project::stamp(if dir.is_file() { dir.parent().unwrap_or(dir) } else { dir });
        let l = project::load(dir)?;
        self.settings.add_recent(&l.dir.to_string_lossy(), &l.project.name);
        let _ = self.settings.save();
        let recovered = l.recovered;
        self.dir = Some(l.dir);
        self.synced = l.project.to_value().to_string();
        self.stamp = at;
        self.project = Some(l.project);
        self.project_gen += 1;
        self.external = false;
        self.watch();
        self.tab = Tab::Edit;
        self.saved = Saved::Saved;
        let missing = self.p().media.iter().filter(|m| m.missing).count();
        if missing > 0 {
            self.toast(format!("{missing} media file{} missing. Use Relink in the media list.", if missing > 1 { "s are" } else { " is" }));
        }
        if recovered {
            self.toast("This project's file was damaged, so its last good copy was opened. Some recent changes may be missing.");
        }
        Ok(())
    }
    pub fn create_project(&mut self, name: &str, parent: &Path) -> Result<(), String> {
        let dir = project::create(name, parent)?;
        self.open_project(&dir)
    }

    /// Looks at project.json once a second, and wakes the window when it was written.
    fn watch(&mut self) {
        let Some(dir) = self.dir.clone() else { return };
        self.touched = Arc::new(AtomicBool::new(false));
        let flag = Arc::downgrade(&self.touched);
        let (ctx, mut last) = (self.ctx.clone(), self.stamp);
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            let Some(f) = flag.upgrade() else { return }; // another project was opened
            let now = project::stamp(&dir);
            if now != last {
                last = now;
                f.store(true, Ordering::Relaxed);
                ctx.request_repaint();
            }
        });
    }
    /// Takes in what another program saved, keeping changes made here. Returns true when there are
    /// changes here that the file does not have.
    fn take_in(&mut self) -> bool {
        let (Some(dir), Some(p)) = (self.dir.clone(), &self.project) else { return false };
        let now = project::stamp(&dir);
        if now.is_none() || now == self.stamp {
            return false;
        }
        let Some(mut theirs) = std::fs::read_to_string(dir.join("project.json")).ok().and_then(|t| serde_json::from_str::<Project>(&t).ok()) else { return false };
        project::normalise(&mut theirs, &dir);
        self.stamp = now;
        let theirs = theirs.to_value();
        let mine = p.to_value();
        let base = serde_json::from_str(&self.synced).unwrap_or_default();
        self.synced = theirs.to_string();
        let (merged, clash) = project::merge(&base, &mine, &theirs);
        if merged != mine {
            let Ok(mut m) = serde_json::from_value::<Project>(merged.clone()) else { return false };
            project::normalise(&mut m, &dir);
            self.project = Some(m);
            if merged["reviews"] != mine["reviews"] || merged["thumbs"] != mine["thumbs"] {
                self.project_gen += 1; // those screens keep their own copy: start them again
            } else {
                self.external = true;
            }
            let (a, b) = (&merged["edit"], &mine["edit"]);
            if ["clips", "texts", "music"].iter().any(|k| a[*k] != b[*k]) {
                self.toast("Another program changed this edit. Ctrl+Z on the Edit tab takes it back.");
            } else if a != b {
                self.toast("Another program changed the video's size, frame rate or framing.");
            }
        }
        if clash {
            self.toast("Another program changed the same part of the project. Your version was kept.");
        }
        merged != theirs
    }

    /// Something changed: save 700 ms after the last change.
    pub fn mark_dirty(&mut self) {
        if let Some(p) = &mut self.project {
            p.updated = cr_core::util::now_ms();
            self.dirty_at = Some(Instant::now());
            self.saved = Saved::Saving;
            self.ctx.request_repaint_after(Duration::from_millis(750));
        }
    }
    pub fn is_dirty(&self) -> bool {
        self.dirty_at.is_some()
    }
    /// Called every frame by the shell.
    pub fn tick(&mut self) {
        // Never swap the project in the middle of a drag.
        let hold = self.touched.load(Ordering::Relaxed) && self.ctx.input(|i| i.pointer.any_down());
        if !hold && self.touched.swap(false, Ordering::Relaxed) && self.take_in() {
            self.mark_dirty();
        }
        if let Some(t) = self.dirty_at {
            if hold {
                self.ctx.request_repaint_after(Duration::from_millis(200));
            } else if t.elapsed() >= Duration::from_millis(700) {
                self.save_now();
            } else {
                self.ctx.request_repaint_after((t + Duration::from_millis(700)).saturating_duration_since(Instant::now()));
            }
        }
        if let Some(t) = &self.toast {
            if Instant::now() >= t.until {
                self.toast = None;
            } else {
                self.ctx.request_repaint_after(t.until - Instant::now());
            }
        }
    }
    pub fn save_now(&mut self) {
        self.dirty_at = None;
        let Some(dir) = self.dir.clone() else { return };
        let r = project::lock(&dir).and_then(|_lock| {
            self.take_in();
            let Some(p) = &self.project else { return Ok(()) };
            project::save(&dir, p)?;
            self.synced = p.to_value().to_string();
            self.stamp = project::stamp(&dir);
            Ok(())
        });
        match r {
            Ok(()) => self.saved = Saved::Saved,
            Err(e) => {
                self.saved = Saved::Failed;
                // Keep trying: the disk may be full or the file held by a backup program.
                self.dirty_at = Some(Instant::now() + Duration::from_secs(4));
                self.ctx.request_repaint_after(Duration::from_secs(5));
                self.toast(format!("Could not save the project: {e}"));
            }
        }
    }

    /* ---------- toasts and events ---------- */

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some(Toast { msg: msg.into(), action: None, until: Instant::now() + Duration::from_millis(3200) });
        self.ctx.request_repaint();
    }
    pub fn toast_action(&mut self, msg: impl Into<String>, label: &str, ev: Event) {
        self.toast = Some(Toast { msg: msg.into(), action: Some((label.into(), ev)), until: Instant::now() + Duration::from_millis(6000) });
        self.ctx.request_repaint();
    }
    pub fn emit(&mut self, e: Event) {
        self.events.push(e);
        self.ctx.request_repaint();
    }
}

/* ---------- background work ---------- */

/// Work running on another thread; poll it each frame.
pub struct Task<T> {
    rx: Receiver<T>,
}
impl<T: Send + 'static> Task<T> {
    pub fn spawn(ctx: &egui::Context, f: impl FnOnce() -> T + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f());
            ctx.request_repaint();
        });
        Task { rx }
    }
    /// The result, once (None while running).
    pub fn poll(&self) -> Option<T> {
        self.rx.try_recv().ok()
    }
}

/* ---------- the shell around files ---------- */

/// Shows a file selected in Explorer.
pub fn show_in_folder(p: &str) {
    if cfg!(feature = "drive") {
        return; // a scripted test must not open windows on the desktop
    }
    #[cfg(windows)]
    {
        let _ = ffmpeg::command("explorer").arg(format!("/select,{}", p)).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(Path::new(p).parent().unwrap_or(Path::new("."))).spawn();
    }
}
/// Opens a file or folder in its usual app.
pub fn open_path(p: &str) {
    if cfg!(feature = "drive") {
        return; // a scripted test must not open windows on the desktop
    }
    #[cfg(windows)]
    {
        let _ = ffmpeg::command("explorer").arg(p).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(p).spawn();
    }
}
/// Opens Google Drive or Colab in the browser (nothing else is allowed).
pub fn open_url(url: &str) {
    if cfg!(feature = "drive") {
        return;
    }
    if ["https://colab.research.google.com/", "https://drive.google.com/"].iter().any(|p| url.starts_with(p)) {
        #[cfg(windows)]
        {
            let _ = ffmpeg::command("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
        }
    }
}

/// File dialogs (native Windows ones, through rfd).
pub mod dialog {
    use std::path::PathBuf;
    pub const MEDIA_EXT: &[&str] = &["mp4", "mov", "m4v", "mkv", "webm", "avi", "mts", "mp3", "wav", "m4a", "aac", "flac", "ogg", "opus", "png", "jpg", "jpeg", "webp", "bmp", "gif"];
    pub fn open_media(title: &str) -> Vec<PathBuf> {
        if cfg!(feature = "drive") {
            return vec![];
        }
        rfd::FileDialog::new().set_title(title).add_filter("Media", MEDIA_EXT).pick_files().unwrap_or_default()
    }
    pub fn open_file(title: &str, name: &str, ext: &[&str]) -> Option<PathBuf> {
        if cfg!(feature = "drive") {
            return None;
        }
        rfd::FileDialog::new().set_title(title).add_filter(name, ext).pick_file()
    }
    pub fn pick_folder(title: &str, start: Option<&std::path::Path>) -> Option<PathBuf> {
        if cfg!(feature = "drive") {
            return None;
        }
        let mut d = rfd::FileDialog::new().set_title(title);
        if let Some(s) = start.filter(|s| s.is_dir()) {
            d = d.set_directory(s);
        }
        d.pick_folder()
    }
    pub fn save_file(title: &str, start: &std::path::Path, name: &str, ext: &[&str]) -> Option<PathBuf> {
        if cfg!(feature = "drive") {
            return None;
        }
        let mut d = rfd::FileDialog::new().set_title(title).add_filter(name, ext);
        if let Some(par) = start.parent().filter(|p| p.is_dir()) {
            d = d.set_directory(par);
        }
        if let Some(f) = start.file_name() {
            d = d.set_file_name(f.to_string_lossy());
        }
        d.save_file()
    }
}
