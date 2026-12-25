//! The Review tab: source picker, player with a note rail, the note list, the drawing sheet and the export dialog.

use crate::export::{export_review_with, saved_size, ExportedReview};
use crate::notes::{base_name, img_path, notes_md, stem, vname, VERDICTS};
use crate::player::{fit_px, Meta, Player};
use crate::raster;
use cr_core::ffmpeg::{self, Info};
use cr_core::review::{Note, NoteFrame, Review, Source, Stroke};
use cr_core::util::{fmt, now_ms, time_stamp, uid};
use cr_ui::gfx::{self, Frame};
use cr_ui::state::{dialog, show_in_folder, Event, Studio, Task};
use cr_ui::theme::{self, verdict_color, AC, DANGER, INK, LN, MARK, MU, OK, P, P3};
use cr_ui::video::{self, Framing};
use cr_ui::widgets;
use egui::{pos2, vec2, Align, Color32, Key, Layout, Margin, Modifiers, Rect, RichText, Sense, Shape, StrokeKind, Ui};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

const COLOURS: [&str; 5] = ["#f2c230", "#ff3b30", "#35e0ff", "#ffffff", "#39e75f"];
const TOOLS: [(&str, &str); 4] = [("pen", "Pen"), ("arrow", "Arrow"), ("box", "Box"), ("circle", "Circle")];
const STEP_FPS: [u32; 4] = [24, 25, 30, 60];
const RATES: [(f64, &str); 5] = [(0.25, "0.25×"), (0.5, "0.5×"), (1.0, "1×"), (1.5, "1.5×"), (2.0, "2×")];
const THUMB: (f32, f32) = (112.0, 63.0);
/// The "Undo" button of the delete toast comes back as a ReviewOpen event with this path.

fn vlabel(v: &str) -> &'static str {
    vname(v)
}
fn dim() -> Color32 {
    Color32::from_rgb(0x12, 0x14, 0x1a)
}
fn mark_ink() -> Color32 {
    Color32::from_rgb(0x17, 0x15, 0x0a)
}

/// What a verdict chip looks like when it is picked (the old .chip.v-fix.on colours).
fn verdict_ink(v: &str) -> Color32 {
    match v {
        "think" => Color32::from_rgb(0x00, 0x11, 0x22),
        "keep" => Color32::from_rgb(0x00, 0x22, 0x11),
        _ => Color32::from_rgb(0x22, 0x00, 0x00),
    }
}
fn vchip(ui: &mut Ui, text: &str, v: &str, on: bool) -> egui::Response {
    let c = verdict_color(v);
    ui.add(
        egui::Button::new(RichText::new(text).size(12.5).color(if on { verdict_ink(v) } else { INK }))
            .fill(if on { c } else { Color32::TRANSPARENT })
            .stroke(stroke(1.0, if on { c } else { LN }))
            .corner_radius(255)
            .min_size(vec2(0.0, 26.0)),
    )
}

/// A rect of the video's shape fitted in `avail`, snapped to whole pixels, and its pixel size.
fn snap_fit(ctx: &egui::Context, avail: Rect, aspect: f32) -> (Rect, (u32, u32)) {
    let ppp = ctx.pixels_per_point();
    let px = fit_px(aspect, gfx::px_size(ctx, avail));
    let size = vec2(px.0 as f32 / ppp, px.1 as f32 / ppp);
    let c = avail.center();
    let min = pos2(((c.x - size.x / 2.0) * ppp).round() / ppp, ((c.y - size.y / 2.0) * ppp).round() / ppp);
    (Rect::from_min_size(min, size), px)
}

/// A panel in the old look: filled behind everything (so pictures can sit on it) with a thin rule round it.
fn panel_bg(ui: &Ui, r: Rect) {
    gfx::fill(ui, r, P, 14.0);
    ui.painter().rect_stroke(r, 14, stroke(1.0, LN), StrokeKind::Inside);
}

fn play_icon(ui: &mut Ui, playing: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(40.0, 30.0), Sense::click());
    let col = if resp.hovered() { Color32::from_rgb(0x4a, 0x50, 0x58) } else { LN };
    ui.painter().rect(r, 8, theme::P2, stroke(1.0, col), StrokeKind::Inside);
    let c = r.center();
    if playing {
        for dx in [-4.0, 4.0] {
            ui.painter().rect_filled(Rect::from_center_size(pos2(c.x + dx, c.y), vec2(4.0, 12.0)), 1, INK);
        }
    } else {
        ui.painter().add(Shape::convex_polygon(vec![pos2(c.x - 4.0, c.y - 7.0), pos2(c.x - 4.0, c.y + 7.0), pos2(c.x + 7.0, c.y)], INK, egui::Stroke::NONE));
    }
    resp.on_hover_text(if playing { "Pause (Space)" } else { "Play (Space)" })
}

/* ---------- state ---------- */

struct Src {
    /// As stored in the review.
    path: String,
    /// Where FFmpeg opens it.
    file: String,
    render_id: Option<String>,
    media_id: Option<String>,
}

#[derive(Clone)]
struct SrcItem {
    key: String,
    label: String,
    path: String,
    render_id: Option<String>,
    media_id: Option<String>,
}

struct Row {
    n: u32,
    k: usize,
    start: f64,
    end: Option<f64>,
    verdict: String,
    text: String,
    tags: Vec<String>,
    drawn: bool,
}

struct DFrame {
    t: f64,
    role: String,
    strokes: Vec<Stroke>,
    img: Option<String>,
    view: Option<Arc<Frame>>,
    view_px: (u32, u32),
    load: Option<(Task<Result<Frame, String>>, (u32, u32))>,
    failed: bool,
}

struct Draft {
    start: f64,
    end: Option<f64>,
    frames: Vec<DFrame>,
    editing: Option<u32>,
    active: usize,
    /// It was playing when the note was started.
    was: bool,
    text: String,
    verdict: String,
    tags: Vec<String>,
    resume: bool,
    cur: Option<Stroke>,
    focus: bool,
    last_px: (u32, u32),
    px_since: Instant,
}

enum Act {
    Open(SrcItem),
    PickFile,
    Toggle,
    Nudge(f64),
    Mark,
    Section,
    Go(u32),
    Step(i32),
    Edit(u32),
    Del(u32),
    Filter(String),
    Rate(f64),
    Grab,
    Export,
    Copy,
    OpenText(u32),
    Save,
    Cancel,
    UndoStroke,
    ClearStrokes,
    Tab(usize),
}

/* ---------- thumbnails of the notes (decoded one at a time, off the UI thread) ---------- */

struct ThumbJob {
    n: u32,
    w: u32,
    h: u32,
    img: Option<PathBuf>,
    src: String,
    t: f64,
    strokes: Vec<Stroke>,
    ffmpeg: String,
}

fn make_thumb(j: &ThumbJob) -> Option<Frame> {
    let (path, t) = match &j.img {
        Some(p) if p.exists() => (p.to_string_lossy().into_owned(), 0.0),
        _ => (j.src.clone(), j.t),
    };
    let fr = video::still(&j.ffmpeg, &path, t, j.w, j.h, &Framing::none()).ok()?;
    let mut pm = fr.to_pixmap()?;
    raster::paint_marks(&mut pm, &j.strokes, None);
    Some(Frame::from_pixmap(&pm, [0, 0, 0]))
}

#[derive(Default)]
struct Thumbs {
    tx: Option<Sender<ThumbJob>>,
    rx: Option<Receiver<(u32, Option<Frame>)>>,
    have: HashMap<u32, Arc<Frame>>,
    asked: HashSet<u32>,
    ppp: f32,
}
impl Thumbs {
    fn start(&mut self, ctx: &egui::Context) {
        if self.tx.is_some() {
            return;
        }
        let (jtx, jrx) = channel::<ThumbJob>();
        let (rtx, rrx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            while let Ok(j) = jrx.recv() {
                let f = make_thumb(&j);
                if rtx.send((j.n, f)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        self.tx = Some(jtx);
        self.rx = Some(rrx);
    }
    fn stop(&mut self) {
        self.tx = None;
        self.rx = None;
        self.have.clear();
        self.asked.clear();
    }
    fn poll(&mut self) {
        if let Some(rx) = &self.rx {
            while let Ok((n, f)) = rx.try_recv() {
                if let Some(f) = f {
                    self.have.insert(n, Arc::new(f));
                }
            }
        }
    }
    fn forget(&mut self, n: u32) {
        self.have.remove(&n);
        self.asked.remove(&n);
    }
}

/* ---------- the export dialog ---------- */

enum ExportMsg {
    Step(f32, String),
    Done(Result<ExportedReview, String>),
}
#[derive(Default)]
struct ExportUi {
    open: bool,
    clips: bool,
    zip: bool,
    rx: Option<Receiver<ExportMsg>>,
    progress: f32,
    msg: String,
    err: bool,
    done: Option<ExportedReview>,
}

/* ---------- the screen ---------- */

pub struct ReviewScreen {
    src: Option<Src>,
    /// Chosen before FFmpeg was found.
    waiting: Option<SrcItem>,
    rid: Option<String>,
    player: Player,
    probe: Option<Task<Result<Meta, String>>>,
    ff: Option<Info>,
    vpx: (u32, u32),
    status: Option<(String, bool)>,
    pending_title: String,
    pend: Option<f64>,
    draft: Option<Draft>,
    filter: String,
    last_del: Option<(String, Note)>,
    step_fps: u32,
    tool: &'static str,
    colour: &'static str,
    thumbs: Thumbs,
    saves: Vec<(String, Task<Vec<(String, Result<(), String>)>>)>,
    grab: Option<Task<Result<Frame, String>>>,
    flash: Option<(u32, Instant)>,
    scroll_to: Option<u32>,
    open_notes: HashSet<u32>,
    scrub: Option<bool>,
    export: ExportUi,
    shown: bool,
}

impl Default for ReviewScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl ReviewScreen {
    pub fn new() -> Self {
        ReviewScreen {
            src: None,
            waiting: None,
            rid: None,
            player: Player::new(),
            probe: None,
            ff: None,
            vpx: (640, 360),
            status: None,
            pending_title: String::new(),
            pend: None,
            draft: None,
            filter: "all".into(),
            last_del: None,
            step_fps: 30,
            tool: "pen",
            colour: COLOURS[0],
            thumbs: Thumbs::default(),
            saves: vec![],
            grab: None,
            flash: None,
            scroll_to: None,
            open_notes: HashSet::new(),
            scrub: None,
            export: ExportUi { clips: true, ..Default::default() },
            shown: false,
        }
    }

    /* ----- life cycle ----- */

    pub fn on_show(&mut self, st: &mut Studio) {
        self.shown = true;
        if !st.has_project() {
            return;
        }
        if self.src.is_none() && !st.p().renders.is_empty() {
            if let Some(first) = self.sources(st).into_iter().next() {
                self.open_source(st, &first);
            }
        }
    }

    /// Leaving the tab releases the decoders, the sound and every picture; the file and the time are kept.
    pub fn on_hide(&mut self, _st: &mut Studio) {
        self.shown = false;
        self.player.release();
        self.thumbs.stop();
        self.grab = None;
        if let Some(d) = &mut self.draft {
            for f in &mut d.frames {
                f.view = None;
                f.load = None;
                f.failed = false;
            }
        }
    }

    /// A different project was opened.
    pub fn reset(&mut self, _st: &mut Studio) {
        self.player.clear();
        self.thumbs.stop();
        self.src = None;
        self.waiting = None;
        self.rid = None;
        self.probe = None;
        self.status = None;
        self.pending_title.clear();
        self.pend = None;
        self.draft = None;
        self.filter = "all".into();
        self.last_del = None;
        self.saves.clear();
        self.grab = None;
        self.flash = None;
        self.open_notes.clear();
        self.export = ExportUi { clips: true, ..Default::default() };
    }

    pub fn event(&mut self, e: &Event, st: &mut Studio) {
        if !st.has_project() {
            return;
        }
        if matches!(e, Event::ReviewUndoDelete) {
            self.undo_delete(st);
            return;
        }
        let Event::ReviewOpen { path, media_id, render_id } = e else { return };
        let item = SrcItem { key: String::new(), label: String::new(), path: path.clone(), render_id: render_id.clone(), media_id: media_id.clone() };
        self.open_source(st, &item);
    }

    /* ----- sources ----- */

    fn sources(&self, st: &Studio) -> Vec<SrcItem> {
        let p = st.p();
        let mut out = vec![];
        let mut rs: Vec<&cr_core::project::RenderRec> = p.renders.iter().collect();
        rs.sort_by(|a, b| b.created.partial_cmp(&a.created).unwrap_or(std::cmp::Ordering::Equal));
        for (i, r) in rs.iter().enumerate() {
            out.push(SrcItem { key: format!("r:{}", r.id), label: format!("{} · {} · {}", if i == 0 { "Latest render" } else { "Render" }, time_stamp(r.created), r.name), path: r.path.clone(), render_id: Some(r.id.clone()), media_id: None });
        }
        for m in p.media.iter().filter(|m| m.kind == "video") {
            out.push(SrcItem { key: format!("m:{}", m.id), label: format!("Footage · {}", m.name), path: m.path.clone(), render_id: None, media_id: Some(m.id.clone()) });
        }
        for r in &p.reviews {
            if !out.iter().any(|o| o.path == r.source.path) {
                out.push(SrcItem { key: format!("p:{}", r.source.path), label: format!("File · {}", base_name(&r.source.path)), path: r.source.path.clone(), render_id: None, media_id: None });
            }
        }
        out
    }

    fn open_source(&mut self, st: &mut Studio, o: &SrcItem) {
        if o.path.is_empty() {
            return;
        }
        let file = st.abs(&o.path).to_string_lossy().into_owned();
        if !std::path::Path::new(&file).exists() {
            self.status = Some((format!("That file is missing: {}", o.path), true));
            return;
        }
        self.waiting = None;
        let Ok(ff) = st.ff() else {
            let looking = st.ff_info().is_none();
            if looking {
                self.waiting = Some(o.clone()); // opened as soon as FFmpeg is found
            }
            self.status = Some(if looking { ("Getting ready…".into(), false) } else { ("FFmpeg is needed to play and mark videos. Set it up in Settings.".into(), true) });
            return;
        };
        self.draft = None;
        self.pend = None;
        self.thumbs.stop();
        self.scrub = None;
        let render_id = o.render_id.clone().or_else(|| st.p().renders.iter().find(|r| r.path == o.path).map(|r| r.id.clone()));
        self.rid = st.p().reviews.iter().find(|r| r.source.path == o.path).map(|r| r.id.clone());
        self.pending_title.clear();
        self.src = Some(Src { path: o.path.clone(), file: file.clone(), render_id, media_id: o.media_id.clone() });
        self.player.set_file(file.clone());
        self.status = Some((format!("Loading {}…", base_name(&o.path)), false));
        let fp = ff.ffprobe.clone().unwrap_or_else(|| "ffprobe".into());
        self.probe = Some(Task::spawn(&st.ctx, move || Meta::from_probe(&ffmpeg::probe(&fp, &file))));
        self.ff = Some(ff);
    }

    /* ----- the review being edited ----- */

    fn review<'a>(&self, st: &'a Studio) -> Option<&'a Review> {
        let id = self.rid.as_ref()?;
        st.project.as_ref()?.reviews.iter().find(|r| &r.id == id)
    }
    fn review_mut<'a>(&self, st: &'a mut Studio) -> Option<&'a mut Review> {
        let id = self.rid.as_ref()?;
        st.project.as_mut()?.reviews.iter_mut().find(|r| &r.id == id)
    }
    /// Creates the review when the first note is saved (like the old ensureReview).
    fn ensure_review(&mut self, st: &mut Studio) -> Option<String> {
        if let Some(id) = &self.rid {
            return Some(id.clone());
        }
        let s = self.src.as_ref()?;
        let title = self.pending_title.trim();
        let r = Review {
            id: uid(),
            title: if title.is_empty() { stem(&s.path) } else { title.to_string() },
            source: Source { path: s.path.clone(), media_id: s.media_id.clone(), render_id: s.render_id.clone(), ..Default::default() },
            created: now_ms(),
            seq: 0,
            notes: vec![],
            ..Default::default()
        };
        let id = r.id.clone();
        st.pm().reviews.push(r);
        self.rid = Some(id.clone());
        Some(id)
    }
    fn persist(&mut self, st: &mut Studio) {
        st.mark_dirty();
        st.emit(Event::ReviewChanged);
    }
    fn rows(&self, st: &Studio) -> Vec<Row> {
        match self.review(st) {
            Some(r) => r
                .ordered()
                .iter()
                .enumerate()
                .map(|(i, n)| Row { n: n.n, k: i + 1, start: n.start, end: n.end, verdict: n.verdict.clone(), text: n.text.clone(), tags: n.tags.clone(), drawn: n.frames.iter().any(|f| !f.strokes.is_empty()) })
                .collect(),
            None => vec![],
        }
    }

    /* ----- per frame ----- */

    pub fn ui(&mut self, ui: &mut Ui, st: &mut Studio) {
        if !st.has_project() {
            return;
        }
        let ctx = ui.ctx().clone();
        self.poll(st, &ctx);
        self.ff = st.ff_info().cloned().filter(|i| i.ok);
        if st.ff_info().is_some() {
            if let Some(o) = self.waiting.take() {
                self.open_source(st, &o);
            }
        }
        let mut acts: Vec<Act> = vec![];
        // Keys first, so a focused button never also reacts to the same press.
        self.keys(&ctx, &mut acts);
        if self.draft.is_some() {
            self.sheet_ui(ui, st, &mut acts);
        } else {
            self.main_ui(ui, st, &mut acts);
        }
        self.export_ui(&ctx, st);
        for a in acts {
            self.act(a, st, &ctx);
        }
        if self.flash.map(|(_, t)| t.elapsed() > Duration::from_millis(1600)).unwrap_or(false) {
            self.flash = None;
        } else if self.flash.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    fn poll(&mut self, st: &mut Studio, ctx: &egui::Context) {
        if let Some(t) = &self.probe {
            if let Some(res) = t.poll() {
                self.probe = None;
                match res {
                    Ok(m) => self.meta_ready(st, ctx, m),
                    Err(e) => self.status = Some((e, true)),
                }
            }
        }
        self.thumbs.poll();
        // Frames saved to the project folder in the background.
        let mut i = 0;
        while i < self.saves.len() {
            if let Some(res) = self.saves[i].1.poll() {
                let (rid, _) = self.saves.remove(i);
                for (rel, r) in res {
                    if let Err(e) = r {
                        st.toast(format!("Could not save the frame: {e}"));
                        if let Some(rv) = st.project.as_mut().and_then(|p| p.reviews.iter_mut().find(|r| r.id == rid)) {
                            for f in rv.notes.iter_mut().flat_map(|n| n.frames.iter_mut()) {
                                if f.img.as_deref() == Some(rel.as_str()) {
                                    f.img = None;
                                }
                            }
                        }
                    }
                }
            } else {
                i += 1;
            }
        }
        if let Some(t) = &self.grab {
            if let Some(res) = t.poll() {
                self.grab = None;
                match res {
                    Ok(f) => st.emit(Event::ThumbAddImage { frame: Arc::new(f), name: format!("frame {}", fmt(self.player.t)) }),
                    Err(e) => st.toast(format!("Could not grab the frame: {e}")),
                }
            }
        }
        // Export progress.
        let mut finished = false;
        if let Some(rx) = &self.export.rx {
            while let Ok(m) = rx.try_recv() {
                match m {
                    ExportMsg::Step(p, s) => {
                        self.export.progress = p;
                        if !s.is_empty() {
                            self.export.msg = s;
                        }
                    }
                    ExportMsg::Done(Ok(r)) => {
                        self.export.msg = format!("Saved {} files to {}{}.{}", r.files, r.dir.display(), if r.zip.is_some() { " and a .zip beside it" } else { "" }, if r.missed > 0 { format!(" {} clip(s) could not be cut.", r.missed) } else { String::new() });
                        self.export.err = false;
                        self.export.progress = 1.0;
                        self.export.done = Some(r);
                        finished = true;
                    }
                    ExportMsg::Done(Err(e)) => {
                        self.export.msg = format!("Export failed: {e}");
                        self.export.err = true;
                        finished = true;
                    }
                }
            }
        }
        if finished {
            self.export.rx = None;
        }
    }

    fn meta_ready(&mut self, st: &mut Studio, ctx: &egui::Context, m: Meta) {
        let Some(src) = &self.src else { return };
        let render = src.render_id.as_ref().and_then(|id| st.p().renders.iter().find(|r| &r.id == id));
        let fps = render.map(|r| r.fps).filter(|f| *f > 0.0).unwrap_or(m.fps);
        if fps > 0.0 {
            self.step_fps = *STEP_FPS.iter().min_by(|a, b| (**a as f64 - fps).abs().partial_cmp(&(**b as f64 - fps).abs()).unwrap()).unwrap();
        }
        self.status = Some((format!("{} · {}×{}{}", base_name(&src.path), m.w, m.h, if src.render_id.is_some() { " · a render of your edit" } else { "" }), false));
        self.player.meta = Some(m);
        self.player.t = 0.0;
        self.thumbs.stop();
        ctx.request_repaint();
    }

    fn set_status(&mut self, s: &str, err: bool) {
        self.status = if s.is_empty() { None } else { Some((s.to_string(), err)) };
    }

    /* ----- actions ----- */

    fn act(&mut self, a: Act, st: &mut Studio, ctx: &egui::Context) {
        let ff = self.ff.clone();
        let px = self.vpx;
        let loaded = self.player.loaded();
        match a {
            Act::Open(item) => self.open_source(st, &item),
            Act::PickFile => {
                if let Some(p) = dialog::open_file("Choose a video to review", "Video", &["mp4", "mov", "m4v", "mkv", "webm", "avi"]) {
                    let item = SrcItem { key: String::new(), label: String::new(), path: p.to_string_lossy().into_owned(), render_id: None, media_id: None };
                    self.open_source(st, &item);
                }
            }
            Act::Toggle => {
                if let (true, Some(ff)) = (loaded, &ff) {
                    self.player.toggle(ctx, ff, px);
                }
            }
            Act::Nudge(dt) => {
                if loaded {
                    self.player.pause();
                    self.player.t = (self.player.t + dt).clamp(0.0, self.player.dur());
                }
            }
            Act::Go(n) => self.go_note(st, n),
            Act::Step(dir) => {
                let t = self.player.t;
                let rows = self.rows(st);
                let n = if dir > 0 { rows.iter().find(|r| r.start > t + 0.05) } else { rows.iter().rev().find(|r| r.start < t - 0.05) };
                if let Some(n) = n {
                    let id = n.n;
                    self.go_note(st, id);
                }
            }
            Act::Mark => self.mark_moment(st),
            Act::Section => self.section(st),
            Act::Edit(n) => self.edit_note(st, n),
            Act::Del(n) => self.delete_note(st, n),
            Act::Filter(f) => self.filter = f,
            Act::Rate(r) => {
                if let Some(ff) = &ff {
                    self.player.set_rate(ctx, ff, px, r);
                } else {
                    self.player.rate = r;
                }
            }
            Act::Grab => self.grab_frame(st, ctx),
            Act::Export => self.open_export(st),
            Act::Copy => {
                if let Some(r) = self.review(st) {
                    ctx.copy_text(notes_md(st.p(), r));
                    st.toast("Notes copied as text.");
                }
            }
            Act::OpenText(n) => {
                if !self.open_notes.remove(&n) {
                    self.open_notes.insert(n);
                }
            }
            Act::Save => self.save_draft(st, ctx),
            Act::Cancel => self.draft = None,
            Act::UndoStroke => {
                if let Some(d) = &mut self.draft {
                    d.frames[d.active].strokes.pop();
                }
            }
            Act::ClearStrokes => {
                if let Some(d) = &mut self.draft {
                    d.frames[d.active].strokes.clear();
                }
            }
            Act::Tab(i) => {
                if let Some(d) = &mut self.draft {
                    d.active = i.min(d.frames.len() - 1);
                    d.cur = None;
                }
            }
        }
    }

    fn go_note(&mut self, st: &Studio, n: u32) {
        let Some(t) = self.review(st).and_then(|r| r.notes.iter().find(|x| x.n == n)).map(|x| x.start) else { return };
        self.player.pause();
        self.player.t = t.clamp(0.0, self.player.dur());
        self.scroll_to = Some(n);
    }

    fn grab_frame(&mut self, st: &mut Studio, ctx: &egui::Context) {
        let (Some(ff), Some(m)) = (self.ff.clone(), self.player.meta.clone()) else { return };
        self.player.pause();
        let ffm = ff.ffmpeg.clone().unwrap_or_else(|| "ffmpeg".into());
        let (w, h) = {
            let s = (3840.0 / m.w.max(m.h) as f64).min(1.0);
            (((m.w as f64 * s) as u32).max(2), ((m.h as f64 * s) as u32).max(2))
        };
        let (file, t) = (self.player.file.clone(), (self.player.t - 0.4 / m.fps.max(1.0)).max(0.0));
        self.grab = Some(Task::spawn(ctx, move || video::still(&ffm, &file, t, w, h, &Framing::none())));
        st.toast("Sending the frame to the thumbnail maker…");
    }

    /* ----- marking ----- */

    fn mark_moment(&mut self, st: &mut Studio) {
        if !self.player.loaded() || self.draft.is_some() {
            return;
        }
        let was = self.player.playing;
        self.player.pause();
        let t = self.player.t;
        self.open_draft(st, t, None, vec![new_frame(t, "at", vec![], None)], was, None);
    }
    fn section(&mut self, st: &mut Studio) {
        if !self.player.loaded() || self.draft.is_some() {
            return;
        }
        let Some(a0) = self.pend else {
            self.pend = Some(self.player.t);
            let msg = format!("Section started at {}. Play on, then press End section.", fmt(self.player.t));
            self.set_status(&msg, false);
            return;
        };
        let was = self.player.playing;
        self.player.pause();
        let (mut a, mut b) = (a0, self.player.t);
        if b < a {
            std::mem::swap(&mut a, &mut b);
        }
        self.pend = None;
        self.set_status("", false);
        if b - a < 0.02 {
            self.open_draft(st, b, None, vec![new_frame(b, "at", vec![], None)], was, None);
            return;
        }
        self.open_draft(st, a, Some(b), vec![new_frame(a, "in", vec![], None), new_frame(b, "out", vec![], None)], was, None);
    }

    fn open_draft(&mut self, st: &Studio, start: f64, end: Option<f64>, frames: Vec<DFrame>, was: bool, existing: Option<&Note>) {
        let tags_known: HashSet<String> = st.settings.tags().into_iter().collect();
        let _ = tags_known;
        self.draft = Some(Draft {
            start,
            end,
            frames,
            editing: existing.map(|n| n.n),
            active: 0,
            was,
            text: existing.map(|n| n.text.clone()).unwrap_or_default(),
            verdict: existing.map(|n| n.verdict.clone()).unwrap_or_else(|| "fix".into()),
            tags: existing.map(|n| n.tags.clone()).unwrap_or_default(),
            resume: true,
            cur: None,
            focus: true,
            last_px: (0, 0),
            px_since: Instant::now(),
        });
    }

    fn edit_note(&mut self, st: &mut Studio, n: u32) {
        if self.draft.is_some() {
            return;
        }
        let Some(note) = self.review(st).and_then(|r| r.notes.iter().find(|x| x.n == n)).cloned() else { return };
        self.player.pause();
        let frames = note.frames.iter().map(|f| new_frame(f.t, &f.role, f.strokes.clone(), f.img.clone())).collect();
        self.open_draft(st, note.start, note.end, frames, false, Some(&note));
    }

    fn save_draft(&mut self, st: &mut Studio, ctx: &egui::Context) {
        let Some(d) = self.draft.take() else { return };
        let Some(rid) = self.ensure_review(st) else {
            self.draft = Some(d);
            return;
        };
        let text = d.text.trim().to_string();
        let verdict = if d.verdict.is_empty() { "fix".to_string() } else { d.verdict.clone() };
        let order: Vec<String> = st.settings.tags();
        let mut tags = d.tags.clone();
        tags.sort_by_key(|t| order.iter().position(|o| o == t).unwrap_or(usize::MAX));
        let flash_n;
        if let Some(n) = d.editing {
            let Some(rv) = self.review_mut(st) else { return };
            if let Some(note) = rv.notes.iter_mut().find(|x| x.n == n) {
                note.text = text;
                note.verdict = verdict;
                note.tags = tags;
                for (f, df) in note.frames.iter_mut().zip(&d.frames) {
                    f.strokes = df.strokes.clone();
                }
            }
            rv.updated = Some(now_ms());
            flash_n = n;
        } else {
            let (Some(rv), Some(m)) = (st.project.as_mut().and_then(|p| p.reviews.iter_mut().find(|r| r.id == rid)), self.player.meta.clone()) else { return };
            rv.seq += 1;
            let n = rv.seq;
            let frames: Vec<NoteFrame> = d
                .frames
                .iter()
                .map(|f| {
                    let mut nf = NoteFrame { t: f.t, role: f.role.clone(), strokes: f.strokes.clone(), img: None, ..Default::default() };
                    nf.img = Some(img_path(&rv.id, n, &nf));
                    nf
                })
                .collect();
            let items: Vec<(String, f64)> = frames.iter().map(|f| (f.img.clone().unwrap_or_default(), f.t)).collect();
            rv.notes.push(Note { n, start: d.start, end: d.end, text, verdict, tags, frames, ..Default::default() });
            rv.updated = Some(now_ms());
            flash_n = n;
            // Keep the clean frames on disk so notes survive re-renders.
            if let (Some(ff), Some(src)) = (self.ff.clone(), &self.src) {
                let (dir, file, ffm, (w, h)) = (st.dir().to_path_buf(), src.file.clone(), ff.ffmpeg.clone().unwrap_or_else(|| "ffmpeg".into()), saved_size(m.w, m.h));
                let fps = if m.fps > 1.0 { m.fps } else { 30.0 };
                let task = Task::spawn(ctx, move || save_frames(&dir, &ffm, &file, &items, (w, h), fps));
                self.saves.push((rid.clone(), task));
            }
        }
        self.thumbs.forget(flash_n);
        self.persist(st);
        self.flash = Some((flash_n, Instant::now()));
        self.scroll_to = Some(flash_n);
        if d.was && d.resume {
            if let Some(ff) = &self.ff {
                self.player.play(ctx, ff, self.vpx);
            }
        }
    }

    fn delete_note(&mut self, st: &mut Studio, n: u32) {
        let k = self.rows(st).iter().find(|r| r.n == n).map(|r| r.k).unwrap_or(0);
        let Some(rid) = self.rid.clone() else { return };
        let Some(rv) = self.review_mut(st) else { return };
        let Some(i) = rv.notes.iter().position(|x| x.n == n) else { return };
        let note = rv.notes.remove(i);
        self.last_del = Some((rid, note));
        self.thumbs.forget(n);
        self.persist(st);
        st.toast_action(format!("Deleted note #{k:02}"), "Undo", Event::ReviewUndoDelete);
    }
    fn undo_delete(&mut self, st: &mut Studio) {
        let Some((rid, note)) = self.last_del.take() else { return };
        let n = note.n;
        if let Some(rv) = st.project.as_mut().and_then(|p| p.reviews.iter_mut().find(|r| r.id == rid)) {
            rv.notes.push(note);
            self.persist(st);
            self.flash = Some((n, Instant::now()));
            self.scroll_to = Some(n);
        }
    }

    fn open_export(&mut self, st: &Studio) {
        let Some(r) = self.review(st) else { return };
        let secs = r.notes.iter().filter(|n| n.end.is_some()).count();
        self.export.clips = secs > 0;
        self.export.progress = 0.0;
        self.export.msg.clear();
        self.export.err = false;
        self.export.done = None;
        self.export.open = true;
    }

    fn run_export(&mut self, st: &mut Studio) {
        let Some(r) = self.review(st).cloned() else { return };
        let ff = match st.ff() {
            Ok(f) => f,
            Err(e) => {
                self.export.msg = format!("Export failed: {e}");
                self.export.err = true;
                return;
            }
        };
        let (p, dir, clips, zip, ctx) = (st.p().clone(), st.dir().to_path_buf(), self.export.clips, self.export.zip, st.ctx.clone());
        let (tx, rx) = channel();
        self.export.rx = Some(rx);
        self.export.progress = 0.0;
        self.export.msg = "Starting…".into();
        self.export.err = false;
        self.export.done = None;
        std::thread::spawn(move || {
            let tx2 = tx.clone();
            let ctx2 = ctx.clone();
            let res = export_review_with(&ff, &dir, &p, &r, clips, zip, &mut |f, m| {
                let _ = tx2.send(ExportMsg::Step(f, m.to_string()));
                ctx2.request_repaint();
            });
            let _ = tx.send(ExportMsg::Done(res));
            ctx.request_repaint();
        });
    }

    /* ----- keyboard ----- */

    fn keys(&mut self, ctx: &egui::Context, acts: &mut Vec<Act>) {
        if widgets::dialog_open(ctx) {
            return;
        }
        let typing = ctx.text_edit_focused();
        let k = |ctx: &egui::Context, m: Modifiers, key: Key| ctx.input_mut(|i| i.consume_key(m, key));
        if self.draft.is_some() {
            if k(ctx, Modifiers::COMMAND, Key::Enter) {
                acts.push(Act::Save);
            } else if k(ctx, Modifiers::NONE, Key::Escape) {
                acts.push(Act::Cancel);
            } else if !typing && k(ctx, Modifiers::COMMAND, Key::Z) {
                acts.push(Act::UndoStroke);
            }
            return;
        }
        if typing || !self.player.loaded() || self.export.open || !self.shown {
            return;
        }
        if k(ctx, Modifiers::NONE, Key::Space) {
            acts.push(Act::Toggle);
        } else if k(ctx, Modifiers::NONE, Key::M) {
            acts.push(Act::Mark);
        } else if k(ctx, Modifiers::NONE, Key::I) || k(ctx, Modifiers::NONE, Key::O) {
            acts.push(Act::Section);
        } else if k(ctx, Modifiers::SHIFT, Key::ArrowLeft) {
            acts.push(Act::Nudge(-5.0));
        } else if k(ctx, Modifiers::SHIFT, Key::ArrowRight) {
            acts.push(Act::Nudge(5.0));
        } else if k(ctx, Modifiers::NONE, Key::ArrowLeft) {
            acts.push(Act::Nudge(-1.0));
        } else if k(ctx, Modifiers::NONE, Key::ArrowRight) {
            acts.push(Act::Nudge(1.0));
        } else if k(ctx, Modifiers::NONE, Key::Comma) {
            acts.push(Act::Nudge(-self.frame_dt()));
        } else if k(ctx, Modifiers::NONE, Key::Period) {
            acts.push(Act::Nudge(self.frame_dt()));
        } else if k(ctx, Modifiers::NONE, Key::OpenBracket) {
            acts.push(Act::Step(-1));
        } else if k(ctx, Modifiers::NONE, Key::CloseBracket) {
            acts.push(Act::Step(1));
        }
    }
    fn frame_dt(&self) -> f64 {
        1.0 / self.step_fps.max(1) as f64
    }

    /* ----- the main layout ----- */

    fn main_ui(&mut self, ui: &mut Ui, st: &mut Studio, acts: &mut Vec<Act>) {
        let rows = self.rows(st);
        let items = self.sources(st);
        let w = (ui.available_width() * 0.36).clamp(330.0, 460.0);
        egui::Panel::right("rv_notes").exact_size(w).frame(egui::Frame::new().inner_margin(Margin { left: 14, right: 14, top: 14, bottom: 14 })).show_inside(ui, |ui| self.notes_panel(ui, st, &rows, acts));
        egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(Margin { left: 14, right: 0, top: 14, bottom: 14 })).show_inside(ui, |ui| self.player_panel(ui, st, &items, &rows, acts));
    }

    fn player_panel(&mut self, ui: &mut Ui, st: &mut Studio, items: &[SrcItem], rows: &[Row], acts: &mut Vec<Act>) {
        let outer = ui.available_rect_before_wrap();
        panel_bg(ui, outer);
        let ctx = ui.ctx().clone();
        let inner = outer.shrink(12.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            let loaded = self.player.loaded();
            // Source row.
            ui.horizontal(|ui| {
                ui.label(RichText::new("Reviewing").color(MU));
                let cur = self.src.as_ref().and_then(|s| items.iter().find(|o| o.path == s.path));
                let counts = |o: &SrcItem| st.p().reviews.iter().find(|r| r.source.path == o.path).map(|r| r.notes.len()).filter(|n| *n > 0);
                let text = |o: &SrcItem| match counts(o) {
                    Some(n) => format!("{} ({} note{})", o.label, n, if n == 1 { "" } else { "s" }),
                    None => o.label.clone(),
                };
                let width = (ui.available_width() - 110.0).clamp(160.0, 520.0);
                egui::ComboBox::from_id_salt("rv_src").width(width).selected_text(cur.map(&text).unwrap_or_else(|| "Choose…".into())).show_ui(ui, |ui| {
                    for o in items {
                        if ui.selectable_label(cur.map(|c| c.key == o.key).unwrap_or(false), text(o)).clicked() {
                            acts.push(Act::Open(o.clone()));
                        }
                    }
                });
                if widgets::small(ui, "Open file…").clicked() {
                    acts.push(Act::PickFile);
                }
            });
            // The screen.
            let controls_h = 214.0;
            let mut box_h = (inner.height() - controls_h).max(140.0);
            let wide = inner.width();
            if self.player.meta.as_ref().map(|m| m.aspect() >= 1.0).unwrap_or(true) {
                box_h = box_h.min(wide * 9.0 / 16.0);
            }
            let (screen, _) = ui.allocate_exact_size(vec2(wide, box_h), Sense::hover());
            gfx::fill(ui, screen, if loaded { Color32::BLACK } else { dim() }, 10.0);
            if let Some(m) = self.player.meta.clone() {
                let (vr, px) = snap_fit(&ctx, screen, m.aspect());
                self.vpx = px;
                if let Some(ff) = self.ff.clone() {
                    if let Some(f) = self.player.tick(&ctx, &ff, px) {
                        gfx::show(ui, vr, &f);
                    }
                }
                if let Some(e) = &self.player.failed {
                    ui.scope_builder(egui::UiBuilder::new().max_rect(screen.shrink(20.0)), |ui| {
                        ui.centered_and_justified(|ui| ui.label(RichText::new(e).color(DANGER)));
                    });
                }
            } else {
                ui.scope_builder(egui::UiBuilder::new().max_rect(screen.shrink(20.0)), |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space((screen.height() - 130.0).max(0.0) / 2.0);
                        ui.label(RichText::new("Pick something to review.").font(theme::semi(14.0)));
                        ui.label(RichText::new("Render your edit and it appears in the list above, or review any video file.").color(MU));
                        ui.add_space(4.0);
                        if widgets::mark_button(ui, "Open a video").clicked() {
                            acts.push(Act::PickFile);
                        }
                    });
                });
            }
            // Timecode and settings.
            ui.horizontal(|ui| {
                ui.label(RichText::new(fmt(self.player.t)).font(theme::mono(22.0)).color(MARK).strong());
                if loaded {
                    ui.label(RichText::new(format!(" / {}", fmt(self.player.dur()))).color(MU).size(12.0));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(loaded, |ui| {
                        let cur = RATES.iter().find(|r| r.0 == self.player.rate).map(|r| r.1).unwrap_or("1×");
                        egui::ComboBox::from_id_salt("rv_rate").width(70.0).selected_text(cur).show_ui(ui, |ui| {
                            for (v, l) in RATES {
                                if ui.selectable_label(self.player.rate == v, l).clicked() {
                                    acts.push(Act::Rate(v));
                                }
                            }
                        });
                        ui.label(RichText::new("Speed").color(MU).size(13.0)).on_hover_text("Sound keeps its normal pitch");
                        egui::ComboBox::from_id_salt("rv_fps").width(56.0).selected_text(self.step_fps.to_string()).show_ui(ui, |ui| {
                            for v in STEP_FPS {
                                if ui.selectable_label(self.step_fps == v, v.to_string()).clicked() {
                                    self.step_fps = v;
                                }
                            }
                        });
                        ui.label(RichText::new("Frame step").color(MU).size(13.0));
                    });
                });
            });
            self.rail(ui, rows, acts);
            // Transport and marking.
            ui.add_enabled_ui(loaded, |ui| {
                ui.horizontal(|ui| {
                    if play_icon(ui, self.player.playing).clicked() {
                        acts.push(Act::Toggle);
                    }
                    if widgets::small(ui, "−5s").clicked() {
                        acts.push(Act::Nudge(-5.0));
                    }
                    if widgets::small(ui, "−1 fr  ,").on_hover_text("Back one frame ( , )").clicked() {
                        acts.push(Act::Nudge(-self.frame_dt()));
                    }
                    if widgets::small(ui, "+1 fr  .").on_hover_text("Forward one frame ( . )").clicked() {
                        acts.push(Act::Nudge(self.frame_dt()));
                    }
                    if widgets::small(ui, "+5s").clicked() {
                        acts.push(Act::Nudge(5.0));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let live = self.pend.is_some();
                        let label = if live { "End section  O" } else { "Start section  I" };
                        let b = if live {
                            egui::Button::new(RichText::new(label).color(MARK)).fill(Color32::from_rgb(0x3a, 0x32, 0x16)).stroke(stroke(1.0, MARK))
                        } else {
                            egui::Button::new(label)
                        };
                        if ui.add(b).clicked() {
                            acts.push(Act::Section);
                        }
                        if widgets::mark_button(ui, "Mark moment  M").clicked() {
                            acts.push(Act::Mark);
                        }
                        if widgets::small(ui, "To thumbnail").on_hover_text("Send this frame to the thumbnail maker").clicked() {
                            acts.push(Act::Grab);
                        }
                    });
                });
            });
            if let Some((s, err)) = &self.status {
                ui.label(RichText::new(s).color(if *err { theme::FIX } else { MU }).size(13.0));
            }
        });
    }

    /// The seek rail: notes as coloured marks, the section being marked, the playhead.
    fn rail(&mut self, ui: &mut Ui, rows: &[Row], acts: &mut Vec<Act>) {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click_and_drag());
        let d = self.player.dur();
        let t = self.player.t;
        let x_of = |t: f64| r.left() + r.width() * if d > 0.0 { (t / d).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let p = ui.painter();
        p.rect_filled(r, 8, P3);
        if d > 0.0 {
            p.rect_filled(Rect::from_min_max(r.min, pos2(x_of(t), r.bottom())), egui::CornerRadius { nw: 8, sw: 8, ne: 0, se: 0 }, Color32::from_rgb(0x36, 0x3b, 0x48));
        }
        let mut marks: Vec<(Rect, u32)> = vec![];
        for n in rows {
            let x0 = x_of(n.start);
            let wd = n.end.map(|e| x_of(e) - x0).unwrap_or(0.0).max(4.0);
            let mr = Rect::from_min_max(pos2(x0, r.top() + 6.0), pos2((x0 + wd).min(r.right()), r.bottom() - 6.0));
            p.rect_filled(mr, 3, verdict_color(&n.verdict));
            marks.push((mr, n.n));
        }
        if let (Some(ps), true) = (self.pend, d > 0.0) {
            let (a, b) = (x_of(ps), x_of(t).max(x_of(ps)));
            p.rect_filled(Rect::from_min_max(pos2(a, r.top()), pos2(b, r.bottom())), 0, Color32::from_rgba_unmultiplied(242, 194, 48, 56));
            p.rect_filled(Rect::from_min_max(pos2(a, r.top()), pos2(a + 2.0, r.bottom())), 0, MARK);
        }
        if d > 0.0 {
            let x = x_of(t);
            p.rect_filled(Rect::from_min_max(pos2(x - 1.0, r.top()), pos2(x + 1.0, r.bottom())), 0, INK);
        }
        if !self.player.loaded() {
            return;
        }
        let ptr = ui.input(|i| i.pointer.interact_pos());
        let pressed = resp.hovered() && ui.input(|i| i.pointer.primary_pressed());
        let down = ui.input(|i| i.pointer.primary_down());
        if pressed {
            if let Some(pos) = ptr {
                if let Some((_, n)) = marks.iter().find(|(m, _)| m.expand2(vec2(1.0, 0.0)).contains(pos)) {
                    acts.push(Act::Go(*n));
                } else {
                    // Scrubbing holds playback still and resumes it on release.
                    self.scrub = Some(self.player.playing);
                    if self.player.playing {
                        self.player.pause();
                    }
                }
            }
        }
        if let Some(was) = self.scrub {
            if down {
                if let Some(pos) = ptr {
                    let f = ((pos.x - r.left()) / r.width()).clamp(0.0, 1.0) as f64;
                    self.player.t = f * d;
                }
            } else {
                self.scrub = None;
                if was {
                    acts.push(Act::Toggle);
                }
            }
        }
    }

    fn notes_panel(&mut self, ui: &mut Ui, st: &mut Studio, rows: &[Row], acts: &mut Vec<Act>) {
        let outer = ui.available_rect_before_wrap();
        panel_bg(ui, outer);
        let inner = outer.shrink(12.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(if rows.is_empty() { "Notes".to_string() } else { format!("Notes · {}", rows.len()) }).font(theme::bold(17.0)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::small(ui, "›").on_hover_text("Next note ]").clicked() {
                        acts.push(Act::Step(1));
                    }
                    if widgets::small(ui, "‹").on_hover_text("Previous note [").clicked() {
                        acts.push(Act::Step(-1));
                    }
                });
            });
            // The review's name.
            let mut title = self.review(st).map(|r| r.title.clone()).unwrap_or_else(|| self.pending_title.clone());
            let r = ui.add_enabled(self.src.is_some(), egui::TextEdit::singleline(&mut title).hint_text("Name this review").desired_width(f32::INFINITY));
            if r.changed() {
                if let Some(rv) = self.review_mut(st) {
                    rv.title = title;
                    st.mark_dirty();
                } else {
                    self.pending_title = title;
                }
            }
            // Filters.
            if !rows.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    let cnt = |v: &str| rows.iter().filter(|n| n.verdict == v).count();
                    if widgets::chip(ui, &format!("All  {}", rows.len()), self.filter == "all").clicked() {
                        acts.push(Act::Filter("all".into()));
                    }
                    for (v, l) in VERDICTS {
                        if vchip(ui, &format!("{l}  {}", cnt(v)), v, self.filter == v).clicked() {
                            acts.push(Act::Filter(v.into()));
                        }
                    }
                });
            }
            let list_h = (ui.available_height() - 44.0).max(60.0);
            egui::ScrollArea::vertical().max_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                if self.src.is_none() {
                    empty_note(ui, "Choose a render or a video above to start reviewing.");
                } else if rows.is_empty() {
                    empty_note(ui, "No notes yet. Press Mark moment (M) while it plays, or I and O to mark a section. You draw on the frame and write the note before it's saved.");
                } else {
                    let shown: Vec<&Row> = rows.iter().filter(|r| self.filter == "all" || r.verdict == self.filter).collect();
                    if shown.is_empty() {
                        empty_note(ui, &format!("No {} notes.", vlabel(&self.filter).to_lowercase()));
                    }
                    self.request_thumbs(ui.ctx(), st, rows);
                    for r in shown {
                        self.note_card(ui, r, acts);
                    }
                }
            });
            ui.horizontal(|ui| {
                let en = !rows.is_empty();
                ui.add_enabled_ui(en, |ui| {
                    if ui.add(egui::Button::new(RichText::new("Export notes…").color(Color32::WHITE).font(theme::semi(13.0))).fill(AC).stroke(stroke(1.0, AC)).min_size(vec2(ui.available_width() - 120.0, 0.0))).clicked() {
                        acts.push(Act::Export);
                    }
                    if ui.button("Copy as text").clicked() {
                        acts.push(Act::Copy);
                    }
                });
            });
        });
    }

    fn request_thumbs(&mut self, ctx: &egui::Context, st: &Studio, rows: &[Row]) {
        let (Some(ff), Some(m), Some(src)) = (self.ff.clone(), self.player.meta.clone(), &self.src) else { return };
        let ppp = ctx.pixels_per_point();
        if (self.thumbs.ppp - ppp).abs() > 0.01 {
            self.thumbs.stop();
            self.thumbs.ppp = ppp;
        }
        self.thumbs.start(ctx);
        let (w, h) = fit_px(m.aspect(), ((THUMB.0 * ppp) as u32, (THUMB.1 * ppp) as u32));
        let Some(rv) = self.review(st) else { return };
        for r in rows {
            if self.thumbs.have.contains_key(&r.n) || self.thumbs.asked.contains(&r.n) {
                continue;
            }
            let Some(n) = rv.notes.iter().find(|x| x.n == r.n) else { continue };
            let Some(f) = n.frames.first() else { continue };
            let job = ThumbJob { n: r.n, w, h, img: f.img.as_ref().map(|i| st.abs(i)), src: src.file.clone(), t: f.t, strokes: f.strokes.clone(), ffmpeg: ff.ffmpeg.clone().unwrap_or_else(|| "ffmpeg".into()) };
            self.thumbs.asked.insert(r.n);
            if let Some(tx) = &self.thumbs.tx {
                let _ = tx.send(job);
            }
        }
    }

    fn note_card(&mut self, ui: &mut Ui, r: &Row, acts: &mut Vec<Act>) {
        let vcol = verdict_color(&r.verdict);
        let open = self.open_notes.contains(&r.n);
        let flashing = self.flash.map(|(n, _)| n == r.n).unwrap_or(false);
        let thumb = self.thumbs.have.get(&r.n).cloned();
        let mut thumb_rect = Rect::NOTHING;
        let resp = egui::Frame::new()
            .inner_margin(Margin { left: 12, right: 8, top: 8, bottom: 8 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    let (tr, tresp) = ui.allocate_exact_size(vec2(THUMB.0, THUMB.1), Sense::click());
                    thumb_rect = tr;
                    if let Some(f) = &thumb {
                        gfx::show(ui, gfx::fit(tr, f.w as f32, f.h as f32), f);
                    }
                    if tresp.on_hover_text(format!("Go to note {}", r.k)).clicked() {
                        acts.push(Act::Go(r.n));
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                        // Wrapped: a section's two times and the badges can be wider than the card.
                        ui.horizontal_wrapped(|ui| {
                            let label = format!("#{:02} {}{}", r.k, fmt(r.start), r.end.map(|e| format!(" to {}", fmt(e))).unwrap_or_default());
                            if ui.add(egui::Button::new(RichText::new(label).font(theme::mono(12.0)).color(MARK).strong()).frame(false)).clicked() {
                                acts.push(Act::Go(r.n));
                            }
                            widgets::pill(ui, vlabel(&r.verdict), vcol);
                            if r.drawn {
                                ui.label(RichText::new("drawn on").color(MU).size(12.0));
                            }
                        });
                        let txt = if r.text.is_empty() { RichText::new("No text").italics().color(MU) } else { RichText::new(&r.text) };
                        let mut job = egui::text::LayoutJob::default();
                        let style = ui.style().clone();
                        txt.append_to(&mut job, &style, egui::FontSelection::Default, Align::LEFT);
                        if !open {
                            job.wrap.max_rows = 3;
                        }
                        if ui.add(egui::Label::new(job).sense(Sense::click())).clicked() {
                            acts.push(Act::OpenText(r.n));
                        }
                        if !r.tags.is_empty() {
                            ui.label(RichText::new(r.tags.join(" · ")).color(MU).size(12.0));
                        }
                        ui.horizontal(|ui| {
                            if widgets::small(ui, "Edit and draw").clicked() {
                                acts.push(Act::Edit(r.n));
                            }
                            if ui.add(egui::Button::new(RichText::new("Delete").size(12.0)).frame(false)).clicked() {
                                acts.push(Act::Del(r.n));
                            }
                        });
                    });
                });
            })
            .response;
        let rect = resp.rect;
        gfx::fill(ui, rect, vcol, 10.0);
        gfx::fill(ui, Rect::from_min_max(pos2(rect.left() + 4.0, rect.top()), rect.max), P3, 8.0);
        gfx::fill(ui, thumb_rect, Color32::BLACK, 6.0);
        if flashing {
            ui.painter().rect_stroke(rect, 10, stroke(1.0, Color32::from_rgb(0x59, 0x60, 0x6f)), StrokeKind::Inside);
        }
        if self.scroll_to == Some(r.n) {
            ui.scroll_to_rect(rect, None);
            self.scroll_to = None;
        }
    }

    /* ----- the drawing sheet ----- */

    fn draft_index(&self, st: &Studio, d: &Draft) -> usize {
        let rows = self.rows(st);
        match d.editing {
            Some(n) => rows.iter().find(|r| r.n == n).map(|r| r.k).unwrap_or(1),
            None => rows.iter().filter(|r| r.start <= d.start).count() + 1,
        }
    }

    fn sheet_ui(&mut self, ui: &mut Ui, st: &mut Studio, acts: &mut Vec<Act>) {
        let idx = self.draft.as_ref().map(|d| self.draft_index(st, d)).unwrap_or(1);
        let tags = st.settings.tags();
        let ctx = ui.ctx().clone();
        egui::Panel::right("rv_sheet_side").exact_size(330.0).frame(egui::Frame::new().inner_margin(Margin { left: 14, right: 14, top: 14, bottom: 14 })).show_inside(ui, |ui| {
            let outer = ui.available_rect_before_wrap();
            panel_bg(ui, outer);
            ui.scope_builder(egui::UiBuilder::new().max_rect(outer.shrink(12.0)), |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                let Some(d) = self.draft.as_mut() else { return };
                ui.label(RichText::new("What do you see?").color(MU).font(theme::semi(13.0)));
                let te = ui.add(egui::TextEdit::multiline(&mut d.text).desired_rows(5).desired_width(f32::INFINITY).hint_text("e.g. Lyric lands two frames late. Text too small at this size."));
                if d.focus {
                    te.request_focus();
                    d.focus = false;
                }
                ui.label(RichText::new("Verdict").color(MU).font(theme::semi(13.0)));
                ui.horizontal_wrapped(|ui| {
                    for (v, l) in VERDICTS {
                        if vchip(ui, l, v, d.verdict == v).clicked() {
                            d.verdict = v.into();
                        }
                    }
                });
                ui.label(RichText::new("Tags").color(MU).font(theme::semi(13.0)));
                ui.horizontal_wrapped(|ui| {
                    for t in &tags {
                        let on = d.tags.contains(t);
                        if widgets::chip(ui, t, on).clicked() {
                            if on {
                                d.tags.retain(|x| x != t);
                            } else {
                                d.tags.push(t.clone());
                            }
                        }
                    }
                    // Tags a note already carries stay visible even if the list has changed since.
                    for t in d.tags.clone() {
                        if !tags.contains(&t) && widgets::chip(ui, &t, true).clicked() {
                            d.tags.retain(|x| *x != t);
                        }
                    }
                });
                if d.was {
                    ui.checkbox(&mut d.resume, "Keep playing after saving");
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        acts.push(Act::Cancel);
                    }
                    if let Some(n) = d.editing {
                        if widgets::danger(ui, "Delete").clicked() {
                            acts.push(Act::Cancel);
                            acts.push(Act::Del(n));
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new("Save note  Ctrl ↵").color(mark_ink()).font(theme::semi(13.0))).fill(MARK).stroke(stroke(1.0, MARK)).min_size(vec2(ui.available_width(), 0.0))).clicked() {
                            acts.push(Act::Save);
                        }
                    });
                });
            });
        });
        egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(Margin { left: 14, right: 14, top: 14, bottom: 14 })).show_inside(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
            let Some(d) = self.draft.as_ref() else { return };
            // Top bar.
            ui.horizontal(|ui| {
                let when = match d.end {
                    None => fmt(d.start),
                    Some(e) => format!("{} to {}", fmt(d.start), fmt(e)),
                };
                let head = match d.editing {
                    Some(_) => format!("Note #{idx:02} · {when}"),
                    None => when,
                };
                ui.label(RichText::new(head).font(theme::mono(17.0)).strong().color(MARK));
                ui.label(RichText::new("Draw on the frame, then write the note.").color(MU));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::ghost(ui, "×").on_hover_text("Cancel (Esc)").clicked() {
                        acts.push(Act::Cancel);
                    }
                });
            });
            if d.frames.len() > 1 {
                ui.horizontal(|ui| {
                    for (i, f) in d.frames.iter().enumerate() {
                        if widgets::chip(ui, &format!("{} · {}", if f.role == "in" { "Start" } else { "End" }, fmt(f.t)), d.active == i).clicked() {
                            acts.push(Act::Tab(i));
                        }
                    }
                });
            }
            // The canvas.
            let tools_h = 40.0;
            let avail = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), (ui.available_height() - tools_h).max(100.0)));
            let aspect = self.player.meta.as_ref().map(|m| m.aspect()).unwrap_or(16.0 / 9.0);
            let (cr, px) = snap_fit(&ctx, avail, aspect);
            ui.allocate_rect(avail, Sense::hover());
            gfx::fill(ui, avail, Color32::BLACK, 8.0);
            self.sheet_load(st, &ctx, px);
            let tool = self.tool;
            let colour = self.colour;
            let Some(d) = self.draft.as_mut() else { return };
            let f = &mut d.frames[d.active];
            if let Some(v) = &f.view {
                gfx::show(ui, cr, v);
            } else {
                gfx::fill(ui, cr, Color32::from_rgb(0x11, 0x11, 0x11), 0.0);
            }
            let resp = ui.interact(cr, egui::Id::new("rv_canvas"), Sense::click_and_drag());
            if resp.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
            }
            let to_n = |p: egui::Pos2| [((p.x - cr.left()) / cr.width()).clamp(0.0, 1.0) as f64, ((p.y - cr.top()) / cr.height()).clamp(0.0, 1.0) as f64];
            if resp.drag_started() {
                if let Some(p) = widgets::pressed_at(&resp) {
                    d.cur = Some(Stroke { k: tool.into(), c: colour.into(), p: vec![to_n(p)], ..Default::default() });
                }
            }
            if resp.dragged() {
                if let (Some(c), Some(p)) = (&mut d.cur, resp.interact_pointer_pos()) {
                    let q = to_n(p);
                    if c.k == "pen" {
                        if c.p.last().map(|l| (l[0] - q[0]).abs() * cr.width() as f64 + (l[1] - q[1]).abs() * cr.height() as f64 > 0.5).unwrap_or(true) {
                            c.p.push(q);
                        }
                    } else if c.p.len() > 1 {
                        c.p[1] = q;
                    } else {
                        c.p.push(q);
                    }
                }
            }
            if resp.drag_stopped() {
                if let Some(c) = d.cur.take() {
                    if c.p.len() > 1 {
                        d.frames[d.active].strokes.push(c);
                    }
                }
            }
            let f = &d.frames[d.active];
            let painter = ui.painter().with_clip_rect(cr);
            let lw = (cr.width() * 0.005).max(1.5);
            for s in &f.strokes {
                paint_stroke(&painter, cr, s, lw);
            }
            if let Some(c) = &d.cur {
                paint_stroke(&painter, cr, c, lw);
            }
            paint_label(&painter, cr, &raster::frame_label(idx, &f.role, f.t));
            // Tools.
            let mut tool_pick = None;
            let mut col_pick = None;
            ui.horizontal(|ui| {
                for (k, l) in TOOLS {
                    if widgets::chip(ui, l, tool == k).clicked() {
                        tool_pick = Some(k);
                    }
                }
                ui.add_space(4.0);
                for c in COLOURS {
                    let (r, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                    let on = colour == c;
                    ui.painter().circle_filled(r.center(), 11.0, theme::hex(c));
                    ui.painter().circle_stroke(r.center(), 12.0, stroke(2.0, if on { INK } else { LN }));
                    if resp.clicked() {
                        col_pick = Some(c);
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::ghost(ui, "Clear").clicked() {
                        acts.push(Act::ClearStrokes);
                    }
                    if widgets::small(ui, "Undo").on_hover_text("Undo the last stroke (Ctrl+Z)").clicked() {
                        acts.push(Act::UndoStroke);
                    }
                });
            });
            if let Some(k) = tool_pick {
                self.tool = k;
            }
            if let Some(c) = col_pick {
                self.colour = c;
            }
        });
    }

    /// Keeps the picture behind the active frame decoded at the size it is shown.
    fn sheet_load(&mut self, st: &Studio, ctx: &egui::Context, px: (u32, u32)) {
        let Some(ff) = self.ff.clone() else { return };
        let Some(m) = self.player.meta.clone() else { return };
        let (file, dir) = (self.player.file.clone(), st.dir().to_path_buf());
        let Some(d) = self.draft.as_mut() else { return };
        if px != d.last_px {
            d.last_px = px;
            d.px_since = Instant::now();
        }
        let settled = d.px_since.elapsed() > Duration::from_millis(250);
        if !settled {
            ctx.request_repaint_after(Duration::from_millis(260));
        }
        let f = &mut d.frames[d.active];
        if let Some((task, lpx)) = &f.load {
            if let Some(res) = task.poll() {
                let lpx = *lpx;
                f.load = None;
                match res {
                    Ok(fr) => {
                        f.view = Some(Arc::new(fr));
                        f.view_px = lpx;
                        f.failed = false;
                    }
                    Err(_) => {
                        f.failed = true;
                        f.view_px = lpx;
                    }
                }
            }
        }
        let need = f.load.is_none() && ((f.view.is_none() && !f.failed) || (f.view_px != px && settled && !(f.view.is_none() && f.failed)));
        if need {
            let ffm = ff.ffmpeg.clone().unwrap_or_else(|| "ffmpeg".into());
            let fps = if m.fps > 1.0 { m.fps } else { 30.0 };
            let (img, t) = (f.img.as_ref().map(|i| cr_core::project::abs(&dir, i)).filter(|p| p.exists()), (f.t - 0.4 / fps).max(0.0));
            let at = if f.t <= 0.0 { 0.0 } else { t };
            f.load = Some((
                Task::spawn(ctx, move || match img {
                    Some(p) => video::still(&ffm, &p.to_string_lossy(), 0.0, px.0, px.1, &Framing::none()),
                    None => video::still(&ffm, &file, at, px.0, px.1, &Framing::none()),
                }),
                px,
            ));
        }
    }

    /* ----- the export dialog ----- */

    fn export_ui(&mut self, ctx: &egui::Context, st: &mut Studio) {
        if !self.export.open {
            return;
        }
        let mut open = true;
        let secs = self.review(st).map(|r| r.notes.iter().filter(|n| n.end.is_some()).count()).unwrap_or(0);
        let running = self.export.rx.is_some();
        let mut go = false;
        let mut show: Option<String> = None;
        cr_ui::widgets::dialog(ctx, "Export review notes", 520.0, &mut open, |ui| {
            ui.set_width(520.0);
            widgets::hint(ui, "Writes notes.md, notes.json and every marked-up frame (number and timestamp burnt in) into the project's exports folder.");
            ui.add_enabled_ui(secs > 0 && !running, |ui| {
                let info = if secs > 0 { format!("({} section{})", secs, if secs > 1 { "s" } else { "" }) } else { "(no sections marked)".into() };
                ui.checkbox(&mut self.export.clips, format!("Also cut a video clip of each marked section {info}"));
            });
            ui.add_enabled_ui(!running, |ui| {
                ui.checkbox(&mut self.export.zip, "Also save it as one .zip (handy for attaching to a chat)");
            });
            ui.add_space(4.0);
            widgets::bar(ui, self.export.progress);
            if !self.export.msg.is_empty() {
                ui.label(RichText::new(&self.export.msg).color(if self.export.err { theme::FIX } else if self.export.done.is_some() { OK } else { MU }).size(13.0));
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!running, |ui| {
                    if widgets::primary(ui, "Export").clicked() {
                        go = true;
                    }
                });
                if let Some(r) = &self.export.done {
                    if ui.button("Show in folder").clicked() {
                        show = Some(r.zip.clone().unwrap_or_else(|| r.dir.join("notes.md")).to_string_lossy().into_owned());
                    }
                }
            });
        });
        if !open && !running {
            self.export.open = false;
        }
        if go {
            self.run_export(st);
        }
        if let Some(p) = show {
            show_in_folder(&p);
        }
    }
}

fn empty_note(ui: &mut Ui, s: &str) {
    egui::Frame::new().stroke(stroke(1.0, LN)).corner_radius(10).inner_margin(14).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(s).color(MU)).wrap());
    });
}

fn new_frame(t: f64, role: &str, strokes: Vec<Stroke>, img: Option<String>) -> DFrame {
    DFrame { t, role: role.into(), strokes, img, view: None, view_px: (0, 0), load: None, failed: false }
}

/// Writes each clean frame of a new note as a JPEG in the project folder (through a temp name, so a half-written file is never seen).
fn save_frames(dir: &std::path::Path, ffm: &str, file: &str, items: &[(String, f64)], size: (u32, u32), fps: f64) -> Vec<(String, Result<(), String>)> {
    items
        .iter()
        .map(|(rel, t)| {
            let r = (|| -> Result<(), String> {
                let at = if *t <= 0.0 { 0.0 } else { (t - 0.4 / fps).max(0.0) };
                let fr = video::still(ffm, file, at, size.0, size.1, &Framing::none())?;
                let jpg = video::encode_jpeg(ffm, &fr, 3)?;
                let path = cr_core::project::abs(dir, rel);
                if let Some(p) = path.parent() {
                    std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
                }
                let tmp = path.with_extension("jpg.tmp");
                std::fs::write(&tmp, jpg).map_err(|e| e.to_string())?;
                std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
            })();
            (rel.clone(), r)
        })
        .collect()
}

/// A stroke on screen, in the rect the picture is shown in.
fn paint_stroke(p: &egui::Painter, r: Rect, s: &Stroke, lw: f32) {
    let col = theme::hex(&s.c);
    let pts: Vec<egui::Pos2> = s.p.iter().map(|q| pos2(r.left() + q[0] as f32 * r.width(), r.top() + q[1] as f32 * r.height())).collect();
    let (Some(&a), Some(&b)) = (pts.first(), pts.last()) else { return };
    let st = stroke(lw, col);
    match s.k.as_str() {
        "pen" => {
            if pts.len() > 1 {
                p.add(Shape::line(pts.clone(), st));
            }
            p.circle_filled(a, lw / 2.0, col);
            p.circle_filled(b, lw / 2.0, col);
        }
        "box" => {
            p.rect_stroke(Rect::from_two_pos(a, b), 0, st, StrokeKind::Middle);
        }
        "circle" => {
            let rr = Rect::from_two_pos(a, b);
            p.add(Shape::ellipse_stroke(rr.center(), rr.size() / 2.0, st));
        }
        _ => {
            p.line_segment([a, b], st);
            let h = raster::arrow_head([a.x, a.y], [b.x, b.y], lw);
            p.add(Shape::convex_polygon(h.iter().map(|q| pos2(q[0], q[1])).collect(), col, egui::Stroke::NONE));
        }
    }
}

/// The number-and-timestamp label in the picture's corner.
fn paint_label(p: &egui::Painter, r: Rect, text: &str) {
    let fs = (r.width() * 0.022).max(11.0);
    let pad = (fs * 0.55).round();
    let font = egui::FontId::monospace(fs);
    let galley = p.layout_no_wrap(text.to_string(), font, MARK);
    let bg = Rect::from_min_size(r.min + vec2(pad, pad), vec2(galley.size().x + pad * 2.0, fs + pad * 1.6));
    p.rect_filled(bg, 0, Color32::from_black_alpha(199));
    p.galley(bg.min + vec2(pad, (bg.height() - galley.size().y) / 2.0), galley, MARK);
}

fn stroke(w: f32, c: Color32) -> egui::Stroke {
    egui::Stroke { width: w, color: c }
}
