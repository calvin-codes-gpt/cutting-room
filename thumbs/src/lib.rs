//! The Thumbnails screen: a layer editor for 1280x720 thumbnails and 1080x1920 vertical covers, YouTube page
//! previews, a gallery of the project's thumbnails, and export. Rendering is tiny-skia; pictures reach the
//! window through `gfx::show`.

mod api;
mod editor;
mod export;
mod icons;
mod inspector;
mod photos;
mod preview_ui;
mod render;
mod templates;
mod ymock;

pub use api::{render_thumb, thumb_preview};

use cr_core::ffmpeg::Info;
use cr_core::settings::Channel;
use cr_core::thumb::{Bg, Layer, ThumbDoc};
use cr_core::util::{now_ms, uid};
use cr_ui::gfx::{self, Frame};
use cr_ui::state::{dialog, Event, Studio, Task};
use cr_ui::theme::{self, AC, INK, LN, MARK, MU, P};
use cr_ui::widgets;
use editor::{Drag, Mode};
use egui::{pos2, vec2, Color32, CursorIcon, Key, Modifiers, Rect, RichText, Sense};
use icons::{icon, stroke};
use inspector::Act;
use photos::Photos;
use render::{size_text, LayerCache};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const STAGE: Color32 = Color32::from_rgb(0x0f, 0x11, 0x13);

#[derive(Clone, Copy, PartialEq)]
enum View {
    Edit,
    Preview,
}
#[derive(Clone, Copy, PartialEq)]
enum Pane {
    Props,
    Layers,
}

/// What the screen needs from the studio, read once per frame.
pub(crate) struct Env {
    pub ctx: egui::Context,
    pub ff: Option<Info>,
    pub dir: PathBuf,
    pub channels: Vec<Channel>,
    pub project_name: String,
    pub vertical_project: bool,
}
impl Env {
    fn new(st: &mut Studio) -> Env {
        let ff = st.ff_info().filter(|i| i.ok).cloned();
        let (project_name, vertical_project) = st.project.as_ref().map(|p| (p.name.clone(), p.edit.settings.h > p.edit.settings.w)).unwrap_or_default();
        Env { ctx: st.ctx.clone(), ff, dir: st.dir().to_path_buf(), channels: st.settings.channels(), project_name, vertical_project }
    }
}

/// Things the screen asks the studio to do once the project is no longer borrowed.
#[derive(Default)]
pub(crate) struct Out {
    toasts: Vec<String>,
    dirty: bool,
}
impl Out {
    pub fn toast(&mut self, s: impl Into<String>) {
        self.toasts.push(s.into());
    }
    fn apply(self, st: &mut Studio) {
        if let Some(t) = self.toasts.into_iter().last() {
            st.toast(t);
        }
        if self.dirty {
            st.mark_dirty();
        }
    }
}

/// The small picture of a thumbnail in the gallery bar, made on another thread.
struct Gal {
    frame: Option<Arc<Frame>>,
    stamp: f64,
    task: Option<(Task<Result<Frame, String>>, f64)>,
}

pub struct Thumbs {
    view: View,
    pane: Pane,
    cur: Option<String>,
    sel: Option<String>,
    hist: Vec<String>,
    hi: usize,
    safe: bool,
    snap: bool,
    drag: Option<Drag>,
    guides: (bool, bool),
    photos: Photos,
    photo_gen: u64,
    cache: LayerCache,
    rev: u64,
    cv_frame: Option<Arc<Frame>>,
    cv_key: (u64, u64, u32, u32),
    gallery: HashMap<String, Gal>,
    last_edit: Instant,
    nudge_at: Option<Instant>,
    export: Option<export::ExportDlg>,
    confirm_delete: bool,
    focus_text: bool,
    replace_id: Option<String>,
    name_buf: String,
    compare: HashSet<String>,
    prev: preview_ui::PrevState,
}

impl Default for Thumbs {
    fn default() -> Self {
        Self::new()
    }
}

fn snapshot(doc: &ThumbDoc) -> String {
    serde_json::to_string(&(&doc.bg, &doc.layers)).unwrap_or_default()
}

impl Thumbs {
    pub fn new() -> Self {
        Thumbs {
            view: View::Edit,
            pane: Pane::Props,
            cur: None,
            sel: None,
            hist: vec![],
            hi: 0,
            safe: false,
            snap: true,
            drag: None,
            guides: (false, false),
            photos: Photos::default(),
            photo_gen: 0,
            cache: LayerCache::default(),
            rev: 0,
            cv_frame: None,
            cv_key: (0, 0, 0, 0),
            gallery: HashMap::new(),
            last_edit: Instant::now(),
            nudge_at: None,
            export: None,
            confirm_delete: false,
            focus_text: false,
            replace_id: None,
            name_buf: String::new(),
            compare: HashSet::new(),
            prev: preview_ui::PrevState::default(),
        }
    }

    /* ---------- the studio's calls ---------- */

    pub fn on_show(&mut self, _st: &mut Studio) {
        self.rev += 1;
    }

    /// Frees decoded photos and cached renders (the gallery's small pictures stay).
    pub fn on_hide(&mut self, _st: &mut Studio) {
        self.photos.clear();
        self.cache.clear();
        self.cv_frame = None;
        self.prev.free();
        self.export = None;
        self.drag = None;
        self.cv_key = (0, 0, 0, 0);
    }

    /// A different project was opened.
    pub fn reset(&mut self, st: &mut Studio) {
        self.on_hide(st);
        self.view = View::Edit;
        self.pane = Pane::Props;
        self.cur = None;
        self.sel = None;
        self.hist.clear();
        self.hi = 0;
        self.gallery.clear();
        self.compare.clear();
        self.confirm_delete = false;
        self.replace_id = None;
        self.prev = preview_ui::PrevState::default();
    }

    pub fn event(&mut self, e: &Event, st: &mut Studio) {
        match e {
            Event::ThumbAddImage { frame, .. } => self.add_frame(frame, st),
            // A new blank thumbnail takes the project's canvas shape when it is made; nothing to redo here.
            Event::CanvasChanged => {}
            _ => {}
        }
    }

    /* ---------- documents ---------- */

    fn idx(&self, docs: &[ThumbDoc]) -> Option<usize> {
        let id = self.cur.as_ref()?;
        docs.iter().position(|d| &d.id == id)
    }

    /// Makes `id` the open thumbnail: fresh undo history, selection and caches.
    fn open_doc(&mut self, docs: &mut [ThumbDoc], id: &str, env: &Env) {
        let Some(d) = docs.iter_mut().find(|d| d.id == id) else { return };
        for l in d.layers.iter_mut().filter(|l| l.is_text()) {
            size_text(l);
        }
        if d.pv.is_unset() {
            d.pv = templates::default_pv(d.is_vertical(), &env.project_name, &env.channels);
        }
        self.cur = Some(id.to_string());
        self.sel = None;
        self.hist = vec![snapshot(d)];
        self.hi = 0;
        self.cache.clear();
        let keep: Vec<String> = d.layers.iter().filter_map(|l| l.src.clone()).collect();
        self.photos.forget_except(&keep);
        self.name_buf = d.name.clone();
        self.rev += 1;
        self.drag = None;
        self.prev.invalidate();
    }

    fn new_thumb(&mut self, docs: &mut Vec<ThumbDoc>, env: &Env, tpl: usize, copy_of: Option<&ThumbDoc>, out: &mut Out) {
        let now = now_ms();
        let d = match copy_of {
            Some(c) => ThumbDoc {
                id: uid(),
                fmt: Some(if c.is_vertical() { "v" } else { "h" }.into()),
                name: format!("{} B", c.name),
                bg: c.bg.clone(),
                layers: c.layers.iter().cloned().map(|mut l| {
                    l.id = uid();
                    l
                }).collect(),
                pv: c.pv.clone(),
                created: now,
                updated: now,
                extra: Default::default(),
            },
            None => {
                let t = &templates::TPLS[tpl.min(templates::TPLS.len() - 1)];
                let (bg, layers) = templates::make(tpl);
                let n = docs.len();
                let name = if n > 0 { format!("{} {}", if t.vertical { "Vertical" } else { "Thumbnail" }, n + 1) } else if t.vertical { "Vertical cover".into() } else { "Thumbnail".into() };
                ThumbDoc {
                    id: uid(),
                    fmt: Some(if t.vertical { "v" } else { "h" }.into()),
                    name,
                    bg,
                    layers,
                    pv: templates::default_pv(t.vertical, &env.project_name, &env.channels),
                    created: now,
                    updated: now,
                    extra: Default::default(),
                }
            }
        };
        let id = d.id.clone();
        docs.push(d);
        self.open_doc(docs, &id, env);
        out.dirty = true;
        self.last_edit = Instant::now();
    }

    fn blank_thumb(&mut self, docs: &mut Vec<ThumbDoc>, env: &Env, out: &mut Out) {
        self.new_thumb(docs, env, templates::blank_idx(env.vertical_project), None, out);
    }

    /// Saves an undo step if anything changed, and marks the project edited.
    fn commit(&mut self, doc: &mut ThumbDoc, out: &mut Out) {
        let s = snapshot(doc);
        if self.hist.get(self.hi) == Some(&s) {
            return;
        }
        self.hist.truncate(self.hi + 1);
        self.hist.push(s);
        if self.hist.len() > 80 {
            self.hist.remove(0);
        }
        self.hi = self.hist.len() - 1;
        doc.updated = now_ms();
        out.dirty = true;
        self.last_edit = Instant::now();
        self.rev += 1;
    }

    fn restore(&mut self, doc: &mut ThumbDoc, out: &mut Out) {
        if let Ok((bg, layers)) = serde_json::from_str::<(Bg, Vec<Layer>)>(&self.hist[self.hi]) {
            doc.bg = bg;
            doc.layers = layers;
            if !self.sel.as_ref().is_some_and(|s| doc.layers.iter().any(|l| &l.id == s)) {
                self.sel = None;
            }
            doc.updated = now_ms();
            out.dirty = true;
            self.last_edit = Instant::now();
            self.rev += 1;
        }
    }
    fn undo(&mut self, doc: &mut ThumbDoc, out: &mut Out) {
        if self.hi > 0 {
            self.hi -= 1;
            self.restore(doc, out);
        }
    }
    fn redo(&mut self, doc: &mut ThumbDoc, out: &mut Out) {
        if self.hi + 1 < self.hist.len() {
            self.hi += 1;
            self.restore(doc, out);
        }
    }

    /* ---------- pictures ---------- */

    /// Copies a picture file into the project's assets folder (shrunk to 2400 px if bigger).
    /// Returns its project-relative path and size.
    fn import_picture(&mut self, env: &Env, path: &Path) -> Result<(String, (u32, u32)), String> {
        let ff = env.ff.as_ref().ok_or("FFmpeg isn't ready. Try again in a moment, or set it up in Settings.")?;
        let nat = photos::probe_dims(ff, path).ok_or("That picture could not be opened.")?;
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let long = nat.0.max(nat.1);
        let max = 2400u32;
        let uid = uid();
        let assets = env.dir.join("assets");
        std::fs::create_dir_all(&assets).map_err(|e| e.to_string())?;
        if long <= max && matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
            let rel = format!("assets/thumb_{uid}.{}", if ext == "jpeg" { "jpg" } else { &ext });
            std::fs::copy(path, env.dir.join(&rel)).map_err(|e| e.to_string())?;
            return Ok((rel, nat));
        }
        let k = (max as f64 / long as f64).min(1.0);
        let size = (((nat.0 as f64 * k).round() as u32).max(1), ((nat.1 as f64 * k).round() as u32).max(1));
        let pm = photos::decode(ff, path, size.0, size.1)?;
        let png = matches!(ext.as_str(), "png" | "gif" | "webp" | "bmp" | "tif" | "tiff");
        let (rel, bytes) = if png {
            (format!("assets/thumb_{uid}.png"), pm.encode_png().map_err(|e| e.to_string())?)
        } else {
            let bin = ff.ffmpeg.as_deref().ok_or("FFmpeg not found.")?;
            (format!("assets/thumb_{uid}.jpg"), cr_ui::video::encode_jpeg(bin, &Frame::from_pixmap(&pm, [0, 0, 0]), 3)?)
        };
        std::fs::write(env.dir.join(&rel), bytes).map_err(|e| e.to_string())?;
        Ok((rel, size))
    }

    /// Puts a new photo layer on the canvas: the first one fills it as the background.
    fn place_photo(&mut self, doc: &mut ThumbDoc, rel: &str, nat: (u32, u32), out: &mut Out) -> bool {
        let (cw, ch) = doc.sizef();
        let (iw, ih) = (nat.0 as f64, nat.1 as f64);
        let first = !doc.layers.iter().any(|l| l.is_image());
        let s = if first { (cw / iw).max(ch / ih) } else { (cw * 0.6 / iw).min(ch * 0.75 / ih) };
        let mut l = Layer::new("image", cw, ch);
        l.src = Some(rel.to_string());
        l.w = (iw * s).round();
        l.h = (ih * s).round();
        self.photos.note_nat(rel, nat);
        self.sel = Some(l.id.clone());
        if first {
            doc.layers.insert(0, l);
            out.toast("Photo added as the background. Lock it in Layers to stop it moving.");
        } else {
            doc.layers.push(l);
        }
        first
    }

    fn add_files(&mut self, docs: &mut Vec<ThumbDoc>, env: &Env, files: Vec<PathBuf>, out: &mut Out) {
        if files.is_empty() {
            return;
        }
        if self.idx(docs).is_none() {
            self.blank_thumb(docs, env, out);
        }
        let Some(i) = self.idx(docs) else { return };
        for f in files {
            match self.import_picture(env, &f) {
                Ok((rel, nat)) => {
                    let mut doc = std::mem::take(&mut docs[i]);
                    self.place_photo(&mut doc, &rel, nat, out);
                    docs[i] = doc;
                }
                Err(e) => out.toast(if e.is_empty() { "That picture could not be opened.".to_string() } else { e }),
            }
        }
        let mut doc = std::mem::take(&mut docs[i]);
        self.commit(&mut doc, out);
        docs[i] = doc;
        self.pane = Pane::Props;
    }

    fn pick_pictures(title: &str, multiple: bool) -> Vec<PathBuf> {
        if cfg!(feature = "drive") {
            return vec![];
        }
        let d = rfd::FileDialog::new().set_title(title).add_filter("Pictures", &["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff"]);
        if multiple {
            d.pick_files().unwrap_or_default()
        } else {
            d.pick_file().into_iter().collect()
        }
    }

    /// Pictures dropped on the window while this tab is open become photo layers.
    /// Returns the files that are not pictures, for the caller to import as media.
    pub fn drop_files(&mut self, files: Vec<PathBuf>, st: &mut Studio) -> Vec<PathBuf> {
        let (pics, rest): (Vec<PathBuf>, Vec<PathBuf>) = files.into_iter().partition(|f| {
            let e = f.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            matches!(e.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "tif" | "tiff")
        });
        if pics.is_empty() {
            return rest;
        }
        let env = Env::new(st);
        let mut out = Out::default();
        self.view = View::Edit;
        self.replace_id = None;
        if let Some(p) = st.project.as_mut() {
            self.add_files(&mut p.thumbs, &env, pics, &mut out);
        }
        out.apply(st);
        rest
    }

    /// Whether Ctrl+V should add a picture now (the design view, with no dialog open).
    pub fn can_paste(&self) -> bool {
        self.view == View::Edit && self.export.is_none() && !self.confirm_delete
    }

    /// A picture from the clipboard (straight-alpha RGBA) becomes a photo layer.
    pub fn paste_image(&mut self, w: u32, h: u32, rgba: Vec<u8>, st: &mut Studio) {
        let file = std::env::temp_dir().join(format!("cutting-room-paste-{}.png", uid()));
        let ok = photos::rgba_to_pixmap(w, h, rgba).and_then(|pm| pm.encode_png().ok()).is_some_and(|png| std::fs::write(&file, png).is_ok());
        if ok {
            self.drop_files(vec![file.clone()], st); // copied into the project's assets
        } else {
            st.toast("That picture could not be pasted.");
        }
        let _ = std::fs::remove_file(&file);
    }

    /// A frame sent from the editor or review tab becomes a photo layer.
    fn add_frame(&mut self, frame: &Arc<Frame>, st: &mut Studio) {
        let env = Env::new(st);
        let mut out = Out::default();
        self.view = View::Edit;
        if let Some(p) = st.project.as_mut() {
            let docs = &mut p.thumbs;
            if self.idx(docs).is_none() {
                if docs.is_empty() {
                    self.blank_thumb(docs, &env, &mut out);
                } else {
                    let id = docs[docs.len() - 1].id.clone();
                    self.open_doc(docs, &id, &env);
                }
            }
            if let Some(i) = self.idx(docs) {
                let before = docs[i].layers.iter().any(|l| l.is_image());
                match self.save_frame(&env, frame) {
                    Ok((rel, size, pm)) => {
                        let mut doc = std::mem::take(&mut docs[i]);
                        let mut quiet = Out::default();
                        self.place_photo(&mut doc, &rel, size, &mut quiet);
                        self.photos.put(&rel, pm, size);
                        self.commit(&mut doc, &mut out);
                        docs[i] = doc;
                        out.toast(if before { "Frame added as a photo layer." } else { "Frame added as the background." });
                        self.pane = Pane::Props;
                    }
                    Err(e) => out.toast(e),
                }
            }
        }
        out.apply(st);
    }

    fn save_frame(&mut self, env: &Env, frame: &Frame) -> Result<(String, (u32, u32), tiny_skia::Pixmap), String> {
        let ff = env.ff.as_ref().ok_or("FFmpeg isn't ready. Try again in a moment, or set it up in Settings.")?;
        let bin = ff.ffmpeg.as_deref().ok_or("FFmpeg not found.")?;
        let max = 2400u32;
        let long = frame.w.max(frame.h);
        let f = if long > max {
            let k = max as f64 / long as f64;
            frame.scaled(((frame.w as f64 * k).round() as u32).max(2), ((frame.h as f64 * k).round() as u32).max(2))
        } else {
            frame.clone()
        };
        let bytes = cr_ui::video::encode_jpeg(bin, &f, 2)?;
        let rel = format!("assets/thumb_{}.jpg", uid());
        std::fs::create_dir_all(env.dir.join("assets")).map_err(|e| e.to_string())?;
        std::fs::write(env.dir.join(&rel), bytes).map_err(|e| e.to_string())?;
        let pm = f.to_pixmap().ok_or("empty picture")?;
        // The frame was BGRA; to_pixmap already produced RGBA order for tiny-skia.
        Ok((rel, (f.w, f.h), pm))
    }

    /* ---------- the gallery ---------- */

    fn tick_gallery(&mut self, env: &Env, docs: &[ThumbDoc]) {
        self.gallery.retain(|k, _| docs.iter().any(|d| &d.id == k));
        let mut running = self.gallery.values().filter(|g| g.task.is_some()).count();
        let quiet = self.last_edit.elapsed() > Duration::from_millis(600) && self.drag.is_none();
        for d in docs {
            let g = self.gallery.entry(d.id.clone()).or_insert(Gal { frame: None, stamp: -1.0, task: None });
            if let Some((t, stamp)) = &g.task {
                if let Some(r) = t.poll() {
                    let stamp = *stamp;
                    g.task = None;
                    running -= 1;
                    if let Ok(f) = r {
                        g.frame = Some(Arc::new(f));
                    }
                    g.stamp = stamp;
                }
            }
            if g.task.is_none() && g.stamp != d.updated {
                let is_cur = self.cur.as_deref() == Some(d.id.as_str());
                if g.frame.is_some() && is_cur && !quiet {
                    env.ctx.request_repaint_after(Duration::from_millis(650));
                    continue;
                }
                if running >= 2 {
                    continue;
                }
                let Some(ff) = env.ff.clone() else { continue };
                let (dir, doc, stamp) = (env.dir.clone(), d.clone(), d.updated);
                g.task = Some((Task::spawn(&env.ctx, move || api::thumb_preview(&ff, &dir, &doc, 320)), stamp));
                running += 1;
            }
        }
    }

    /* ---------- the screen ---------- */

    pub fn ui(&mut self, ui: &mut egui::Ui, st: &mut Studio) {
        let env = Env::new(st);
        let mut out = Out::default();
        if let Some(p) = st.project.as_mut() {
            self.frame(ui, &env, &mut p.thumbs, &mut out);
        }
        out.apply(st);
    }

    fn frame(&mut self, ui: &mut egui::Ui, env: &Env, docs: &mut Vec<ThumbDoc>, out: &mut Out) {
        if self.idx(docs).is_none() {
            self.cur = None;
            if let Some(last) = docs.last().map(|d| d.id.clone()) {
                self.open_doc(docs, &last, env);
            }
        }
        if self.photos.arrived {
            self.photos.arrived = false;
            self.photo_gen += 1;
        }
        self.tick_gallery(env, docs);
        self.top_bar(ui, env, docs, out);
        match self.view {
            View::Edit => self.edit_view(ui, env, docs, out),
            View::Preview => self.preview_view(ui, env, docs, out),
        }
        self.export_ui(ui.ctx(), env, docs, out);
        self.delete_ui(ui.ctx(), env, docs, out);
        self.keys(ui, env, docs, out);
        if let Some(t) = self.nudge_at {
            if t.elapsed() >= Duration::from_millis(400) {
                self.nudge_at = None;
                if let Some(i) = self.idx(docs) {
                    let mut doc = std::mem::take(&mut docs[i]);
                    self.commit(&mut doc, out);
                    docs[i] = doc;
                }
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
        }
    }

    fn delete_ui(&mut self, ctx: &egui::Context, env: &Env, docs: &mut Vec<ThumbDoc>, out: &mut Out) {
        if !self.confirm_delete {
            return;
        }
        let Some(i) = self.idx(docs) else {
            self.confirm_delete = false;
            return;
        };
        let name = docs[i].name.clone();
        let mut close = false;
        let mut del = false;
        let mut keep = true;
        cr_ui::widgets::dialog(ctx, "Delete thumbnail", 360.0, &mut keep, |ui| {
            ui.label(format!("Delete “{name}”?"));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if widgets::danger(ui, "Delete").clicked() {
                    del = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            });
        });
        if !keep {
            close = true;
        }
        if del {
            docs.remove(i);
            self.cur = None;
            self.sel = None;
            out.dirty = true;
            if let Some(last) = docs.last().map(|d| d.id.clone()) {
                self.open_doc(docs, &last, env);
            }
            close = true;
        }
        if close {
            self.confirm_delete = false;
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui, env: &Env, docs: &mut Vec<ThumbDoc>, out: &mut Out) {
        #[derive(Default)]
        struct Bar {
            new: Option<usize>,
            open: Option<String>,
            dup: bool,
            delete: bool,
            export: bool,
            undo: bool,
            redo: bool,
            view: Option<View>,
            rename: Option<String>,
        }
        let mut bar = Bar::default();
        let ci = self.idx(docs);
        let (can_undo, can_redo) = (self.hi > 0, self.hi + 1 < self.hist.len());
        egui::Panel::top("tm_bar").exact_size(82.0).frame(egui::Frame::new()).show_inside(ui, |ui| {
            gfx::fill(ui, ui.max_rect(), P, 0.0);
            ui.horizontal_centered(|ui| {
                ui.add_space(10.0);
                if widgets::chip(ui, "Design", self.view == View::Edit).clicked() {
                    bar.view = Some(View::Edit);
                }
                if widgets::chip(ui, "Preview on YouTube", self.view == View::Preview).clicked() {
                    bar.view = Some(View::Preview);
                }
                ui.add_space(6.0);
                let gal_w = (ui.available_width() - 520.0).max(120.0);
                // Placed by hand: centring happens before the pictures' height is known.
                let at = Rect::from_min_size(pos2(ui.cursor().left(), ui.max_rect().center().y - 32.0), vec2(gal_w, 72.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(at).layout(egui::Layout::top_down(egui::Align::Min)), |ui| {
                egui::ScrollArea::horizontal().id_salt("tm_gal").max_width(gal_w).max_height(72.0).auto_shrink([true, true]).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for d in docs.iter() {
                            let vertical = d.is_vertical();
                            let size = if vertical { vec2(36.0, 64.0) } else { vec2(112.0, 63.0) };
                            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
                            let on = self.cur.as_deref() == Some(d.id.as_str());
                            match self.gallery.get(&d.id).and_then(|g| g.frame.clone()) {
                                Some(f) => gfx::show(ui, rect, &f),
                                None => gfx::fill(ui, rect, Color32::BLACK, 0.0),
                            }
                            let p = ui.painter();
                            p.rect_stroke(rect, 3, stroke(2.0, if on { MARK } else if resp.hovered() { theme::LN2 } else { LN }), egui::StrokeKind::Inside);
                            if !vertical {
                                let t = p.layout_no_wrap(d.name.clone(), egui::FontId::proportional(10.0), INK);
                                let w = t.size().x.min(rect.width() - 6.0);
                                let r = Rect::from_min_size(pos2(rect.left() + 3.0, rect.bottom() - 16.0), vec2(w + 8.0, 13.0));
                                p.rect_filled(r, 3, Color32::from_black_alpha(170));
                                p.with_clip_rect(r).galley(pos2(r.left() + 4.0, r.top() + 0.5), t, INK);
                            }
                            if resp.on_hover_text(&d.name).clicked() && !on {
                                bar.open = Some(d.id.clone());
                            }
                        }
                    });
                });
                });
                ui.menu_button("+ New", |ui| {
                    for (i, t) in templates::TPLS.iter().enumerate() {
                        if ui.button(format!("New: {}", t.name)).clicked() {
                            bar.new = Some(i);
                            ui.close();
                        }
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(10.0);
                    ui.add_enabled_ui(ci.is_some(), |ui| {
                        if widgets::primary(ui, "Export").clicked() {
                            bar.export = true;
                        }
                        ui.menu_button("…", |ui| {
                            if ui.button("Duplicate (A/B variant)").clicked() {
                                bar.dup = true;
                                ui.close();
                            }
                            if ui.button("Delete this thumbnail").clicked() {
                                bar.delete = true;
                                ui.close();
                            }
                        });
                        ui.add_enabled_ui(can_redo, |ui| {
                            if widgets::small(ui, "Redo").on_hover_text("Redo (Ctrl+Shift+Z)").clicked() {
                                bar.redo = true;
                            }
                        });
                        ui.add_enabled_ui(can_undo, |ui| {
                            if widgets::small(ui, "Undo").on_hover_text("Undo (Ctrl+Z)").clicked() {
                                bar.undo = true;
                            }
                        });
                        let r = ui.add(egui::TextEdit::singleline(&mut self.name_buf).hint_text("Thumbnail name").desired_width(180.0));
                        if r.changed() {
                            bar.rename = Some(self.name_buf.clone());
                        }
                    });
                });
            });
        });
        if let Some(v) = bar.view {
            self.view = v;
            self.rev += 1;
            self.prev.invalidate();
        }
        if let Some(id) = bar.open {
            self.open_doc(docs, &id, env);
        }
        if let Some(i) = bar.new {
            self.view = View::Edit;
            self.new_thumb(docs, env, i, None, out);
        }
        if let Some(i) = self.idx(docs) {
            if let Some(n) = bar.rename {
                docs[i].name = if n.is_empty() { "Thumbnail".into() } else { n };
                docs[i].updated = now_ms();
                out.dirty = true;
            }
            if bar.dup {
                let src = docs[i].clone();
                self.new_thumb(docs, env, 0, Some(&src), out);
            }
            if bar.delete {
                self.confirm_delete = true;
            }
            if bar.export {
                let doc = docs[i].clone();
                self.open_export(ui.ctx(), env, &doc);
            }
            let mut doc = std::mem::take(&mut docs[i]);
            if bar.undo {
                self.undo(&mut doc, out);
            }
            if bar.redo {
                self.redo(&mut doc, out);
            }
            docs[i] = doc;
        }
    }

    fn keys(&mut self, ui: &mut egui::Ui, env: &Env, docs: &mut Vec<ThumbDoc>, out: &mut Out) {
        if self.view != View::Edit || self.export.is_some() || self.confirm_delete || widgets::dialog_open(ui.ctx()) || ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let Some(i) = self.idx(docs) else { return };
        let mut doc = std::mem::take(&mut docs[i]);
        let ctx = ui.ctx().clone();
        let (redo, undo, redo2, dup, del, esc, shift) = ctx.input_mut(|inp| {
            (
                inp.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z),
                inp.consume_key(Modifiers::COMMAND, Key::Z),
                inp.consume_key(Modifiers::COMMAND, Key::Y),
                inp.consume_key(Modifiers::COMMAND, Key::D),
                inp.consume_key(Modifiers::NONE, Key::Delete) || inp.consume_key(Modifiers::NONE, Key::Backspace),
                inp.consume_key(Modifiers::NONE, Key::Escape),
                inp.modifiers.shift,
            )
        });
        if redo || redo2 {
            self.redo(&mut doc, out);
        } else if undo {
            self.undo(&mut doc, out);
        }
        let sel = self.sel.clone();
        if let Some(li) = sel.and_then(|s| doc.layers.iter().position(|l| l.id == s)) {
            if dup {
                self.do_act(&mut doc, li, Act::Duplicate, env, out);
            } else if del {
                self.do_act(&mut doc, li, Act::Delete, env, out);
            } else if esc {
                self.sel = None;
            } else {
                let step = if shift { 10.0 } else { 1.0 };
                let d = ctx.input_mut(|inp| {
                    let mut d = (0.0, 0.0);
                    for (k, v) in [(Key::ArrowLeft, (-1.0, 0.0)), (Key::ArrowRight, (1.0, 0.0)), (Key::ArrowUp, (0.0, -1.0)), (Key::ArrowDown, (0.0, 1.0))] {
                        if inp.consume_key(Modifiers::NONE, k) {
                            d = (d.0 + v.0, d.1 + v.1);
                        }
                    }
                    d
                });
                if d != (0.0, 0.0) && !doc.layers[li].locked {
                    doc.layers[li].x += d.0 * step;
                    doc.layers[li].y += d.1 * step;
                    self.rev += 1;
                    self.nudge_at = Some(Instant::now());
                }
            }
        }
        docs[i] = doc;
    }

    /* ---------- the design view ---------- */

    fn edit_view(&mut self, ui: &mut egui::Ui, env: &Env, docs: &mut Vec<ThumbDoc>, out: &mut Out) {
        let ci = self.idx(docs);
        let mut add: Option<&'static str> = None;
        egui::Panel::left("tm_tools").exact_size(76.0).frame(egui::Frame::new().fill(P).inner_margin(egui::Margin::same(6))).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (kind, name) in [("image", "Photo"), ("text", "Text"), ("block", "Colour block"), ("rect", "Box"), ("ellipse", "Circle"), ("tri", "Triangle"), ("star", "Star"), ("arrow", "Arrow"), ("line", "Line")] {
                    let (rect, resp) = ui.allocate_exact_size(vec2(62.0, 54.0), Sense::click());
                    let col = if resp.hovered() { INK } else { MU };
                    if resp.hovered() {
                        ui.painter().rect_filled(rect, 8, theme::P2);
                    }
                    icon(ui.painter(), Rect::from_center_size(pos2(rect.center().x, rect.top() + 18.0), vec2(20.0, 20.0)), kind, col);
                    ui.painter().text(pos2(rect.center().x, rect.bottom() - 10.0), egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(10.5), col);
                    if resp.clicked() {
                        add = Some(kind);
                    }
                }
            });
        });
        egui::Panel::right("tm_side").exact_size(340.0).frame(egui::Frame::new().fill(P).inner_margin(egui::Margin { left: 12, right: 4, top: 10, bottom: 0 })).show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                if widgets::chip(ui, "Edit", self.pane == Pane::Props).clicked() {
                    self.pane = Pane::Props;
                }
                if widgets::chip(ui, "Layers", self.pane == Pane::Layers).clicked() {
                    self.pane = Pane::Layers;
                }
            });
            ui.add_space(2.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.set_width(ui.available_width() - 12.0);
                let Some(i) = ci else {
                    widgets::hint(ui, "Make a thumbnail with New, or send a frame here from the Edit or Review tab with “Frame to thumbnail”.");
                    return;
                };
                let mut doc = std::mem::take(&mut docs[i]);
                match self.pane {
                    Pane::Props => {
                        let li = self.sel.as_ref().and_then(|s| doc.layers.iter().position(|l| &l.id == s));
                        let r = match li {
                            Some(li) => (Some(li), inspector::layer(ui, &mut doc.layers[li], &mut self.focus_text)),
                            None => (None, inspector::background(ui, &mut doc)),
                        };
                        let (li, insp) = r;
                        if insp.ch.live {
                            if let Some(li) = li {
                                if doc.layers[li].is_text() {
                                    size_text(&mut doc.layers[li]);
                                }
                            }
                            self.rev += 1;
                        }
                        if insp.ch.commit {
                            self.commit(&mut doc, out);
                        }
                        match (insp.act, li) {
                            (Some(Act::AddBlock), _) => add = Some("block"),
                            (Some(Act::AddPhoto), _) => add = Some("image"),
                            (Some(a), Some(li)) => self.do_act(&mut doc, li, a, env, out),
                            _ => {}
                        }
                    }
                    Pane::Layers => self.layers_pane(ui, &mut doc, out),
                }
                docs[i] = doc;
            });
        });
        egui::CentralPanel::default().frame(egui::Frame::new()).show_inside(ui, |ui| {
            let i = self.idx(docs);
            let mut doc = i.map(|i| std::mem::take(&mut docs[i]));
            self.stage(ui, env, doc.as_mut(), out);
            if let (Some(i), Some(d)) = (i, doc) {
                docs[i] = d;
            }
        });
        if let Some(kind) = add {
            self.add_layer(ui.ctx(), docs, env, kind, out);
        }
    }

    fn first_above_photo(doc: &ThumbDoc) -> usize {
        let cw = doc.sizef().0;
        let mut i = 0;
        while i < doc.layers.len() && doc.layers[i].is_image() && doc.layers[i].w >= cw * 0.95 {
            i += 1;
        }
        i
    }

    fn add_layer(&mut self, _ctx: &egui::Context, docs: &mut Vec<ThumbDoc>, env: &Env, kind: &str, out: &mut Out) {
        if self.idx(docs).is_none() {
            self.blank_thumb(docs, env, out);
        }
        if kind == "image" {
            self.replace_id = None;
            let files = Self::pick_pictures("Add photos", true);
            self.add_files(docs, env, files, out);
            return;
        }
        let Some(i) = self.idx(docs) else { return };
        let mut doc = std::mem::take(&mut docs[i]);
        let (cw, ch) = doc.sizef();
        let mut l = Layer::new(kind, cw, ch);
        if kind == "text" {
            size_text(&mut l);
        }
        if kind == "line" {
            l.rot = -20.0;
        }
        self.sel = Some(l.id.clone());
        if kind == "block" {
            let at = Self::first_above_photo(&doc);
            doc.layers.insert(at, l);
            out.toast("Colour block added behind your other layers. Change its colour in Edit.");
        } else {
            doc.layers.push(l);
        }
        self.commit(&mut doc, out);
        self.pane = Pane::Props;
        docs[i] = doc;
    }

    fn do_act(&mut self, doc: &mut ThumbDoc, li: usize, act: Act, env: &Env, out: &mut Out) {
        let (cw, ch) = doc.sizef();
        let src = doc.layers[li].src.clone();
        let mut nat = src.as_deref().and_then(|s| self.photos.nat(s));
        if nat.is_none() && matches!(act, Act::Cover | Act::Fit | Act::Ratio) && doc.layers[li].is_image() {
            if let (Some(s), Some(ff)) = (&src, &env.ff) {
                nat = photos::probe_dims(ff, &cr_core::project::abs(&env.dir, s));
                if let Some(n) = nat {
                    self.photos.note_nat(s, n);
                }
            }
        }
        let mut replace: Option<Vec<PathBuf>> = None;
        {
            let l = &mut doc.layers[li];
            match act {
                Act::Cover => {
                    match (l.is_image(), nat) {
                        (true, Some((nw, nh))) => {
                            let s = (cw / nw as f64).max(ch / nh as f64);
                            l.w = (nw as f64 * s).round();
                            l.h = (nh as f64 * s).round();
                        }
                        _ => {
                            l.w = cw;
                            l.h = ch;
                        }
                    }
                    l.x = cw / 2.0;
                    l.y = ch / 2.0;
                    l.rot = 0.0;
                }
                Act::Fit => {
                    if let Some((nw, nh)) = nat {
                        let s = (cw / nw as f64).min(ch / nh as f64);
                        l.w = (nw as f64 * s).round();
                        l.h = (nh as f64 * s).round();
                        l.x = cw / 2.0;
                        l.y = ch / 2.0;
                    }
                }
                Act::Ratio => {
                    if let Some((nw, nh)) = nat {
                        l.h = (l.w * nh as f64 / nw as f64).round();
                    }
                }
                Act::Flip => l.flip = !l.flip,
                Act::Replace => {
                    self.replace_id = Some(l.id.clone());
                    replace = Some(Self::pick_pictures("Replace photo", false));
                }
                Act::Shadow(kind) => {
                    let glow = if l.is_text() {
                        l.color.clone()
                    } else if l.is_shape() {
                        l.fill.c.clone()
                    } else {
                        "#ffffff".into()
                    };
                    l.sh = match kind {
                        "drop" => cr_core::thumb::Shadow::new(true, "#000000", 0.75, 28.0, 10.0, 12.0),
                        "hard" => cr_core::thumb::Shadow::new(true, "#000000", 1.0, 0.0, 12.0, 12.0),
                        _ => cr_core::thumb::Shadow::new(true, &glow, 0.95, 45.0, 0.0, 0.0),
                    };
                }
                Act::CentreAcross => l.x = cw / 2.0,
                Act::CentreDown => l.y = ch / 2.0,
                Act::Lock => l.locked = !l.locked,
                _ => {}
            }
        }
        match act {
            Act::Front => {
                let l = doc.layers.remove(li);
                doc.layers.push(l);
            }
            Act::Back => {
                let l = doc.layers.remove(li);
                doc.layers.insert(0, l);
            }
            Act::Duplicate => {
                let mut n = doc.layers[li].clone();
                n.id = uid();
                n.x += 30.0;
                n.y += 30.0;
                self.sel = Some(n.id.clone());
                doc.layers.insert(li + 1, n);
            }
            Act::Delete => {
                doc.layers.remove(li);
                self.sel = None;
            }
            _ => {}
        }
        if let Some(files) = replace {
            let id = self.replace_id.take();
            if let (Some(f), Some(id)) = (files.first(), id) {
                match self.import_picture(env, f) {
                    Ok((rel, nat)) => {
                        if let Some(l) = doc.layers.iter_mut().find(|l| l.id == id) {
                            l.src = Some(rel.clone());
                            l.h = (l.w * nat.1 as f64 / nat.0 as f64).round();
                            self.photos.note_nat(&rel, nat);
                        }
                    }
                    Err(e) => out.toast(e),
                }
            } else {
                return;
            }
        }
        self.commit(doc, out);
        self.rev += 1;
    }

    fn layers_pane(&mut self, ui: &mut egui::Ui, doc: &mut ThumbDoc, out: &mut Out) {
        #[derive(Clone, Copy, PartialEq)]
        enum A {
            Pick,
            Hide,
            Lock,
            Up,
            Down,
        }
        let (cw, ch) = doc.sizef();
        let n = doc.layers.len();
        let mut action: Option<(usize, A)> = None;
        let mut bg = false;
        ui.add_space(6.0);
        for i in (0..n).rev() {
            let l = &doc.layers[i];
            let on = self.sel.as_deref() == Some(l.id.as_str());
            let name = lname(l, cw, ch);
            egui::Frame::new().fill(theme::P2).stroke(stroke(1.0, if on { MARK } else { LN })).corner_radius(9).inner_margin(egui::Margin::same(2)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let w = ui.available_width() - 4.0 * 30.0 - 12.0;
                    let t = RichText::new(name).color(if l.hidden { MU.linear_multiply(0.5) } else { INK });
                    if ui.add_sized([w.max(40.0), 26.0], egui::Button::new(t).frame(false).truncate()).clicked() {
                        action = Some((i, A::Pick));
                    }
                    for (a, ic, tip, act_on) in [(A::Hide, if l.hidden { "eyeoff" } else { "eye" }, if l.hidden { "Show" } else { "Hide" }, l.hidden), (A::Lock, if l.locked { "lock" } else { "unlock" }, if l.locked { "Unlock" } else { "Lock" }, l.locked), (A::Up, "up", "Move up", false), (A::Down, "down", "Move down", false)] {
                        let (rect, resp) = ui.allocate_exact_size(vec2(30.0, 26.0), Sense::click());
                        icon(ui.painter(), Rect::from_center_size(rect.center(), vec2(17.0, 17.0)), ic, if act_on { MARK } else if resp.hovered() { INK } else { MU });
                        if resp.on_hover_text(tip).clicked() {
                            action = Some((i, a));
                        }
                    }
                });
            });
        }
        let on = self.sel.is_none();
        let r = ui.add_sized([ui.available_width(), 30.0], egui::Button::new(RichText::new("Background (fill colour)").color(MU)).stroke(stroke(1.0, if on { MARK } else { LN })));
        if r.clicked() {
            bg = true;
        }
        widgets::hint(ui, "Top of the list is the front. Locked layers can't be moved on the canvas.");
        if bg {
            self.sel = None;
            self.pane = Pane::Props;
        }
        if let Some((i, a)) = action {
            let id = doc.layers[i].id.clone();
            match a {
                A::Pick => self.sel = Some(id),
                A::Hide => doc.layers[i].hidden = !doc.layers[i].hidden,
                A::Lock => doc.layers[i].locked = !doc.layers[i].locked,
                A::Up if i + 1 < n => doc.layers.swap(i, i + 1),
                A::Down if i > 0 => doc.layers.swap(i, i - 1),
                _ => {}
            }
            if a != A::Pick {
                self.commit(doc, out);
            }
            self.rev += 1;
        }
    }

    /// The canvas and what sits around it.
    fn stage(&mut self, ui: &mut egui::Ui, env: &Env, doc: Option<&mut ThumbDoc>, out: &mut Out) {
        let full = ui.max_rect();
        gfx::fill(ui, full, STAGE, 0.0);
        let Some(doc) = doc else {
            ui.painter().text(full.center(), egui::Align2::CENTER_CENTER, "Press New to start a thumbnail", egui::FontId::proportional(18.0), theme::DIM);
            return;
        };
        let (cw, ch) = doc.sizef();
        let bar_h = 38.0;
        let avail = Rect::from_min_max(full.min + vec2(16.0, 16.0), pos2(full.max.x - 16.0, full.max.y - 12.0 - bar_h));
        let ppp = ui.ctx().pixels_per_point();
        let fit = gfx::fit(avail, cw as f32, ch as f32);
        let pxw = (fit.width() * ppp).floor().max(16.0);
        let pxh = (pxw * ch as f32 / cw as f32).round();
        let size = vec2(pxw / ppp, pxh / ppp);
        let c = fit.center();
        let rect = Rect::from_min_size(pos2(((c.x - size.x / 2.0) * ppp).round() / ppp, ((c.y - size.y / 2.0) * ppp).round() / ppp), size);
        let s = pxw / cw as f32;

        // Pictures the canvas needs, decoded at the size it shows them.
        if let Some(ff) = &env.ff {
            for (src, need) in render::photo_needs(doc, s) {
                self.photos.want(&env.ctx, ff, &env.dir, &src, need, self.drag.is_none());
            }
        }
        if self.photos.busy() {
            env.ctx.request_repaint_after(Duration::from_millis(120));
        }
        if self.photos.arrived {
            self.photos.arrived = false;
            self.photo_gen += 1;
        }
        let key = (self.rev, self.photo_gen, pxw as u32, pxh as u32);
        if self.cv_key != key || self.cv_frame.is_none() {
            let photos = &self.photos;
            if let Some(pm) = render::render_doc(doc, s, &|k| photos.get(k), Some(&mut self.cache)) {
                self.cv_frame = Some(Arc::new(Frame::from_pixmap(&pm, [0, 0, 0])));
            }
            self.cv_key = key;
        }
        if let Some(f) = &self.cv_frame {
            gfx::show(ui, rect, f);
        }
        ui.painter().rect_stroke(rect.expand(1.0), 0, stroke(1.0, LN), egui::StrokeKind::Outside);

        // Pointer.
        let resp = ui.interact(rect, ui.id().with("tm_canvas"), Sense::click_and_drag());
        let kk = cw / rect.width() as f64;
        let to_doc = |p: egui::Pos2| ((p.x - rect.min.x) as f64 * kk, (p.y - rect.min.y) as f64 * kk);
        let to_screen = |x: f64, y: f64| pos2(rect.min.x + (x / kk) as f32, rect.min.y + (y / kk) as f32);
        let (pressed, down, shift, latest) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.modifiers.shift, i.pointer.latest_pos()));
        if pressed && resp.hovered() {
            if let Some(pp) = latest {
                let p = to_doc(pp);
                self.drag = None;
                if let Some(l) = self.sel.as_ref().and_then(|s| doc.layers.iter().find(|l| &l.id == s)) {
                    if !l.locked {
                        for (m, hx, hy) in editor::handles(l, kk) {
                            if ((p.0 - hx).powi(2) + (p.1 - hy).powi(2)).sqrt() <= 8.0 * kk * 1.9 {
                                self.drag = Some(Drag::new(m, l, p));
                                break;
                            }
                        }
                    }
                }
                if self.drag.is_none() {
                    match editor::hit_test(&doc.layers, p) {
                        Some(i) => {
                            self.sel = Some(doc.layers[i].id.clone());
                            self.drag = Some(Drag::new(Mode::Move, &doc.layers[i], p));
                        }
                        None => self.sel = None,
                    }
                }
            }
        }
        if let Some(d) = self.drag.clone() {
            if down {
                if let (Some(pp), Some(l)) = (latest, doc.layers.iter_mut().find(|l| l.id == d.id)) {
                    self.guides = editor::drag_to(l, &d, to_doc(pp), shift, self.snap, kk, cw, ch);
                    self.rev += 1;
                }
                ui.ctx().set_cursor_icon(if d.mode == Mode::Move { CursorIcon::Move } else { CursorIcon::Grabbing });
            } else {
                self.drag = None;
                self.guides = (false, false);
                self.commit(doc, out);
            }
        } else if let Some(pp) = resp.hover_pos() {
            let p = to_doc(pp);
            let sel = self.sel.as_ref().and_then(|s| doc.layers.iter().find(|l| &l.id == s));
            let on_handle = sel.is_some_and(|l| !l.locked && editor::handles(l, kk).iter().any(|(_, hx, hy)| ((p.0 - hx).powi(2) + (p.1 - hy).powi(2)).sqrt() <= 8.0 * kk * 1.9));
            ui.ctx().set_cursor_icon(if on_handle {
                CursorIcon::Grab
            } else if editor::hit_test(&doc.layers, p).is_some() {
                CursorIcon::Move
            } else {
                CursorIcon::Default
            });
        }
        if resp.double_clicked() {
            if let Some(l) = self.sel.as_ref().and_then(|s| doc.layers.iter().find(|l| &l.id == s)) {
                if l.is_text() {
                    self.pane = Pane::Props;
                    self.focus_text = true;
                }
            }
        }

        // What is drawn over the picture.
        let painter = ui.painter().with_clip_rect(full);
        let k = rect.width() / cw as f32;
        if self.safe {
            let (bw, bh, m) = (150.0 * k, 62.0 * k, 18.0 * k);
            let r = Rect::from_min_size(pos2(rect.right() - bw - m, rect.bottom() - bh - m), vec2(bw, bh));
            painter.rect_filled(r, 0, Color32::from_black_alpha(115));
            let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
            painter.extend(egui::Shape::dashed_line(&pts, stroke(1.5, Color32::from_white_alpha(204)), 8.0, 6.0));
            painter.text(r.center(), egui::Align2::CENTER_CENTER, "Time stamp", theme::semi(13.0), Color32::WHITE);
        }
        let pink = Color32::from_rgb(0xff, 0x4f, 0xa3);
        if self.guides.0 {
            painter.line_segment([pos2(rect.center().x, rect.top()), pos2(rect.center().x, rect.bottom())], stroke(1.5, pink));
        }
        if self.guides.1 {
            painter.line_segment([pos2(rect.left(), rect.center().y), pos2(rect.right(), rect.center().y)], stroke(1.5, pink));
        }
        if let Some(l) = self.sel.as_ref().and_then(|s| doc.layers.iter().find(|l| &l.id == s)) {
            let a = l.rot.to_radians();
            let (co, si) = (a.cos(), a.sin());
            let pt = |lx: f64, ly: f64| to_screen(l.x + lx * co - ly * si, l.y + lx * si + ly * co);
            let (hw, hh) = (l.w / 2.0, l.h / 2.0);
            let corners = [pt(-hw, -hh), pt(hw, -hh), pt(hw, hh), pt(-hw, hh), pt(-hw, -hh)];
            let st = stroke(2.0, MARK);
            if l.locked {
                painter.extend(egui::Shape::dashed_line(&corners, st, 6.0, 5.0));
            } else {
                painter.add(egui::Shape::line(corners.to_vec(), st));
                painter.line_segment([pt(0.0, -hh), pt(0.0, -hh - 34.0 * kk)], st);
                for (m, hx, hy) in editor::handles(l, kk) {
                    let (fill, _) = if m == Mode::Rot { (MARK, 0) } else { (Color32::WHITE, 0) };
                    painter.circle(to_screen(hx, hy), 8.0, fill, stroke(2.0, Color32::from_rgb(0x11, 0x11, 0x11)));
                }
            }
        }

        // The bar under the canvas.
        let bar = Rect::from_min_max(pos2(full.left() + 16.0, full.bottom() - bar_h), pos2(full.right() - 16.0, full.bottom() - 6.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            ui.checkbox(&mut self.safe, "Time-stamp zone");
            ui.checkbox(&mut self.snap, "Snap to centre");
            ui.label(RichText::new("Paste or drop pictures onto the canvas, or send a frame from the Edit tab.").color(MU).size(12.0));
        });
        let _ = AC;
    }
}

/// A layer's name in the list.
fn lname(l: &Layer, cw: f64, ch: f64) -> String {
    match l.kind.as_str() {
        "text" => format!("“{}”", l.text.replace('\n', " ").chars().take(22).collect::<String>()),
        "rect" if l.w >= cw && l.h >= ch => "Colour block".into(),
        "image" => "Photo".into(),
        "rect" => "Box".into(),
        "ellipse" => "Circle".into(),
        "tri" => "Triangle".into(),
        "star" => "Star".into(),
        "arrow" => "Arrow".into(),
        "line" => "Line".into(),
        k => k.into(),
    }
}

#[allow(dead_code)]
fn pick_open(title: &str) -> Option<PathBuf> {
    dialog::open_file(title, "Pictures", &["png", "jpg", "jpeg", "webp"])
}
