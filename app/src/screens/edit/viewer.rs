//! The preview: FFmpeg decodes exactly the pixels shown; titles are drawn with the render's own text code.
//! Paused, one frame is fetched in the background (the newest request wins). Playing, a decoder per clip
//! streams frames at the project rate, the next clip's decoder starts shortly before it is needed, and
//! the sound card's clock (or the wall clock without sound) sets the time.

use super::{Editor, Kind, Sel};
use cr_core::project::{gain_at, layout, Placed, Project, TextLayer};
use cr_core::util::fmt;
use cr_ui::audio::Audio;
use cr_ui::gfx::{self, Frame};
use cr_ui::state::{Event, Studio, Task};
use cr_ui::theme::{self, MARK, MU};
use cr_ui::video::{self, Framing, Stream};
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke, Ui};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

/// What a picture of the video track depends on.
#[derive(Clone, PartialEq, Debug)]
struct Want {
    path: String,
    src_t: i64, // ms
    w: u32,
    h: u32,
    mode: String,
    pan: (i32, i32),
    image: bool,
}

struct Overlay {
    key: String,
    px: Vec<u8>, // premultiplied RGBA, frame size
    b: cr_core::text::Bounds,
}

struct Live {
    clip_id: String,
    key: (u32, u32, String, i32, i32),
    s: Stream,
}

#[derive(Default)]
pub struct Viewer {
    pub audio: Audio,
    clock0: Option<(f64, Instant)>,
    /// The video track picture (no titles) and what it shows.
    base: Option<(Want, Arc<Frame>)>,
    pending: Option<(Want, Task<Result<Frame, String>>)>,
    wanted: Option<Want>,
    cur: Option<Live>,
    next: Option<Live>,
    stills: HashMap<String, Arc<Frame>>, // picture clips while playing
    overlays: HashMap<String, Overlay>,
    /// The final picture (track + fades + titles) and the inputs it was made from.
    shown: Option<Arc<Frame>>,
    shown_key: String,
    stale: bool,
    drag: Option<Drag>,
    grab: Option<Task<Result<(Frame, String), String>>>,
    size: (u32, u32),
}

enum Drag {
    Text { id: String, ox: f64, oy: f64, moved: bool },
    Pan { clip: usize, px0: f64, py0: f64, ex: f64, ey: f64, moved: bool },
}

impl Viewer {
    pub fn dirty(&mut self) {
        self.stale = true;
    }
    pub fn release(&mut self) {
        self.audio.release();
        self.stop_streams();
        self.base = None;
        self.pending = None;
        self.wanted = None;
        self.stills.clear();
        self.overlays.clear();
        self.shown = None;
        self.shown_key.clear();
    }
    pub fn stop_streams(&mut self) {
        self.cur = None;
        self.next = None;
        self.stills.clear();
        self.clock0 = None;
    }
    pub fn start_clock(&mut self, t: f64) {
        self.clock0 = Some((t, Instant::now()));
        self.cur = None;
        self.next = None;
    }
    fn clock(&self) -> Option<f64> {
        self.audio.clock().or_else(|| self.clock0.map(|(t, i)| t + i.elapsed().as_secs_f64()))
    }

    /// Moves the playhead with the clock while playing.
    pub fn advance(&mut self, ed_t: &mut f64, playing: &mut bool, total: f64) {
        if let Some(t) = self.clock() {
            *ed_t = t;
        }
        if *ed_t >= total {
            *ed_t = total;
            *playing = false;
            self.audio.stop();
            self.stop_streams();
            self.stale = true;
        }
    }
}

impl Editor {
    pub(super) fn advance_play(&mut self, st: &mut Studio) {
        let total = st.p().total();
        let (mut t, mut p) = (self.t, self.playing);
        self.view.advance(&mut t, &mut p, total);
        self.t = t;
        self.playing = p;
        self.scroll_to_t = true;
    }
}

fn framing(p: &Project, c: &cr_core::project::Clip) -> Framing {
    Framing { mode: p.frame_of(c).to_string(), pan_x: c.pan_x.unwrap_or(0.5), pan_y: c.pan_y.unwrap_or(0.5) }
}
fn cur_clip(p: &Project, t: f64) -> Option<Placed> {
    let l = layout(&p.edit.clips);
    l.iter().find(|o| t >= o.start && t < o.end).copied().or_else(|| if t >= p.total() { l.last().copied() } else { None })
}

pub fn ui(ed: &mut Editor, ui: &mut Ui, st: &mut Studio) {
    let full = ui.max_rect();
    let ctl_h = 44.0;
    let vbox = Rect::from_min_max(full.min + vec2(14.0, 14.0), pos2(full.max.x - 14.0, full.max.y - ctl_h));
    let es = &st.p().edit.settings;
    let (pw, ph) = (es.w.max(2) as f32, es.h.max(2) as f32);
    let rect = gfx::fit(vbox, pw, ph);
    let (w, h) = gfx::px_size(ui.ctx(), rect);
    let (w, h) = (w.max(2) & !1, h.max(2) & !1);
    if (w, h) != ed.view.size {
        ed.view.size = (w, h);
        ed.view.overlays.clear();
        ed.view.cur = None;
        ed.view.next = None;
        ed.view.stills.clear();
        ed.view.stale = true;
    }
    gfx::fill(ui, rect, Color32::BLACK, 0.0);

    if let Some(g) = &ed.view.grab {
        if let Some(r) = g.poll() {
            ed.view.grab = None;
            match r {
                Ok((f, name)) => {
                    st.emit(Event::ThumbAddImage { frame: Arc::new(f), name });
                    st.emit(Event::Tab(cr_ui::state::Tab::Thumbs));
                }
                Err(e) => st.toast(e),
            }
        }
    }

    let ff = st.ff().ok().and_then(|i| i.ffmpeg);
    let fps = if st.p().edit.settings.fps > 0.0 { st.p().edit.settings.fps } else { 30.0 };
    let cur = cur_clip(st.p(), ed.t);
    let mut msg: Option<(&str, Color32)> = None;

    // 1. The video track picture.
    let mut base: Option<Arc<Frame>> = None;
    let mut gain = 1.0f32;
    if let Some(o) = cur {
        let c = st.p().edit.clips[o.index].clone();
        let local = (ed.t - o.start).clamp(0.0, o.dur);
        gain = gain_at(c.fade_in, c.fade_out, local, o.dur) as f32;
        match st.p().media(&c.media_id).cloned() {
            Some(m) if !m.missing => {
                let fr = framing(st.p(), &c);
                let image = m.kind == "image";
                let src_t = if image { 0.0 } else { (c.in_ + local).min((m.duration - 0.01).max(0.0)) };
                if let Some(bin) = ff.as_deref() {
                    if ed.playing && !image {
                        base = play_frame(&mut ed.view, ui.ctx(), bin, st.p(), &o, &c, &m.path, src_t, fps, (w, h), &fr);
                    } else if ed.playing && image {
                        base = ed.view.stills.get(&c.id).cloned();
                        if base.is_none() {
                            if let Ok(f) = video::still(bin, &m.path, 0.0, w, h, &fr) {
                                let f = Arc::new(f);
                                ed.view.stills.insert(c.id.clone(), f.clone());
                                base = Some(f);
                            }
                        }
                    }
                    if base.is_none() {
                        let want = Want { path: m.path.clone(), src_t: (src_t * 1000.0).round() as i64, w, h, mode: fr.mode.clone(), pan: ((fr.pan_x * 1000.0) as i32, (fr.pan_y * 1000.0) as i32), image };
                        base = paused_frame(&mut ed.view, ui.ctx(), bin, want, &fr);
                    }
                    if ed.playing {
                        preroll(&mut ed.view, ui.ctx(), bin, st.p(), &o, ed.t, fps, (w, h));
                    }
                }
            }
            _ => msg = Some(("Missing media: relink it in the media list", Color32::from_rgb(0xc0, 0x50, 0x50))),
        }
    } else if st.p().edit.clips.is_empty() {
        msg = Some(("Import footage to start editing", Color32::from_gray(0x77)));
    }

    // 2. Titles on top, each drawn once per change at the preview size.
    let visible: Vec<TextLayer> = st.p().edit.texts.iter().filter(|t| ed.t >= t.start && ed.t < t.end).cloned().collect();
    for t in &visible {
        let key = serde_json::to_string(t).unwrap_or_default();
        if ed.view.overlays.get(&t.id).is_none_or(|o| o.key != key) {
            if let Some(mut pm) = tiny_skia::Pixmap::new(w, h) {
                let b = cr_core::text::draw_text_layer(&mut pm.as_mut(), t, 1.0);
                ed.view.overlays.insert(t.id.clone(), Overlay { key, px: pm.take(), b });
            }
        }
    }
    ed.view.overlays.retain(|id, _| visible.iter().any(|t| &t.id == id));

    // 3. Put it together when anything changed.
    let mut key = format!("{:p}|{:.3}|", base.as_ref().map(Arc::as_ptr).unwrap_or(std::ptr::null()), gain);
    for t in &visible {
        let a = gain_at(t.fade_in, t.fade_out, ed.t - t.start, t.end - t.start);
        key += &format!("{}:{:.3}:{};", t.id, a, ed.view.overlays.get(&t.id).map(|o| o.key.len()).unwrap_or(0));
    }
    if key != ed.view.shown_key || ed.view.shown.is_none() {
        let mut f = match &base {
            Some(b) if b.w == w && b.h == h => (**b).clone(),
            Some(b) => b.scaled(w, h),
            None => Frame::black(w, h),
        };
        f.darken(gain);
        for t in &visible {
            if let Some(o) = ed.view.overlays.get(&t.id) {
                f.blend_premul_rgba(&o.px, gain_at(t.fade_in, t.fade_out, ed.t - t.start, t.end - t.start) as f32);
            }
        }
        ed.view.shown = Some(Arc::new(f));
        ed.view.shown_key = key;
    }
    if let Some(f) = &ed.view.shown {
        gfx::show(ui, rect, f);
    }
    let painter = ui.painter_at(rect);
    if let Some((m, c)) = msg {
        painter.text(rect.center(), Align2::CENTER_CENTER, m, FontId::proportional((rect.height() / 22.0).clamp(12.0, 24.0)), c);
    }
    let to_pt = |b: &cr_core::text::Bounds| Rect::from_min_size(pos2(rect.min.x + b.x * rect.width() / w as f32, rect.min.y + b.y * rect.height() / h as f32), vec2(b.w * rect.width() / w as f32, b.h * rect.height() / h as f32));
    // Dashed outline round the selected title.
    if let Some(Sel { kind: Kind::Text, id }) = &ed.sel {
        if !ed.playing {
            if let Some(o) = ed.view.overlays.get(id) {
                let r = to_pt(&o.b).expand(6.0);
                let s = Stroke::new(1.5_f32, MARK);
                let dash = |a: egui::Pos2, b: egui::Pos2| painter.extend(egui::Shape::dashed_line(&[a, b], s, 6.0, 4.0));
                dash(r.left_top(), r.right_top());
                dash(r.right_top(), r.right_bottom());
                dash(r.right_bottom(), r.left_bottom());
                dash(r.left_bottom(), r.left_top());
            }
        }
    }

    // 4. Pointer: drag a title into place, drag a filled clip to choose the crop, click to play.
    let resp = ui.interact(rect, ui.id().with("edViewer"), Sense::click_and_drag());
    if resp.drag_started() || (resp.clicked() && ed.view.drag.is_none()) {
        let p = cr_ui::widgets::pressed_at(&resp).unwrap_or(rect.center());
        let pad = 10.0 * rect.height().min(rect.width()) / 720.0 + 4.0;
        let hit = visible.iter().rev().find(|t| ed.view.overlays.get(&t.id).is_some_and(|o| to_pt(&o.b).expand(pad).contains(p))).map(|t| (t.id.clone(), t.x, t.y));
        if resp.clicked() {
            if let Some((id, ..)) = hit {
                ed.stop();
                ed.select(Kind::Text, &id);
            } else {
                ed.toggle(st);
            }
        } else if let Some((id, x, y)) = hit {
            ed.stop();
            ed.select(Kind::Text, &id);
            ed.view.drag = Some(Drag::Text { id, ox: x, oy: y, moved: false });
        } else if let Some(o) = cur {
            let c = &st.p().edit.clips[o.index];
            if let Some(m) = st.p().media(&c.media_id).filter(|m| st.p().frame_of(c) == "fill" && m.width > 0.0) {
                let s = (rect.width() as f64 / m.width).max(rect.height() as f64 / m.height);
                ed.view.drag = Some(Drag::Pan { clip: o.index, px0: c.pan_x.unwrap_or(0.5), py0: c.pan_y.unwrap_or(0.5), ex: m.width * s - rect.width() as f64, ey: m.height * s - rect.height() as f64, moved: false });
            }
        }
    }
    if resp.dragged() {
        let d = resp.drag_delta();
        let total = ui.input(|i| i.pointer.press_origin().zip(i.pointer.latest_pos()).map(|(a, b)| b - a)).unwrap_or(d);
        match &mut ed.view.drag {
            Some(Drag::Text { id, ox, oy, moved }) => {
                *moved = true;
                if let Some(t) = st.pm().edit.texts.iter_mut().find(|t| &t.id == id) {
                    t.x = (*ox + total.x as f64 / rect.width() as f64).clamp(0.0, 1.0);
                    t.y = (*oy + total.y as f64 / rect.height() as f64).clamp(0.0, 1.0);
                    if (t.x - 0.5).abs() < 0.012 {
                        t.x = 0.5;
                    }
                }
            }
            Some(Drag::Pan { clip, px0, py0, ex, ey, moved }) => {
                let (clip, px0, py0, ex, ey) = (*clip, *px0, *py0, *ex, *ey);
                let start = !*moved && total.length() >= 4.0;
                if start {
                    *moved = true;
                }
                let go = *moved;
                if clip >= st.p().edit.clips.len() {
                    ed.view.drag = None; // deleted while being dragged
                    return;
                }
                if start {
                    let id = st.p().edit.clips[clip].id.clone();
                    ed.playing = false;
                    ed.view.audio.stop();
                    ed.view.stop_streams();
                    ed.sel = Some(Sel { kind: Kind::Clip, id });
                }
                if go {
                    let c = &mut st.pm().edit.clips[clip];
                    c.pan_x = Some(if ex > 1.0 { (px0 - total.x as f64 / ex).clamp(0.0, 1.0) } else { 0.5 });
                    c.pan_y = Some(if ey > 1.0 { (py0 - total.y as f64 / ey).clamp(0.0, 1.0) } else { 0.5 });
                }
            }
            None => {}
        }
    }
    if resp.drag_stopped() {
        match ed.view.drag.take() {
            Some(Drag::Text { moved: true, .. }) | Some(Drag::Pan { moved: true, .. }) => ed.commit(st),
            Some(Drag::Pan { moved: false, .. }) => ed.toggle(st),
            _ => {}
        }
    }

    // 5. Controls under the picture.
    let ctl = Rect::from_min_max(pos2(full.min.x + 14.0, full.max.y - ctl_h + 6.0), pos2(full.max.x - 14.0, full.max.y - 4.0));
    let total = st.p().total();
    ui.scope_builder(egui::UiBuilder::new().max_rect(ctl).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
        let play = if ed.playing { "⏸" } else { "▶" };
        if ui.add(egui::Button::new(egui::RichText::new(play).size(15.0)).min_size(vec2(36.0, 30.0)).fill(theme::AC)).on_hover_text(if ed.playing { "Pause (Space)" } else { "Play (Space)" }).clicked() {
            ed.toggle(st);
        }
        if ui.add(egui::Button::new("⏮").frame(false).min_size(vec2(28.0, 30.0))).on_hover_text("Start (Home)").clicked() {
            ed.seek(st, 0.0);
        }
        if ui.add(egui::Button::new("⏭").frame(false).min_size(vec2(28.0, 30.0))).on_hover_text("End (End)").clicked() {
            ed.seek(st, total);
        }
        ui.label(egui::RichText::new(fmt(ed.t)).monospace().size(13.0));
        ui.label(egui::RichText::new(format!("/ {}", fmt(total))).monospace().size(11.0).color(MU));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let busy = ed.view.grab.is_some();
            if ui.add_enabled(!busy, egui::Button::new(if busy { "Grabbing…" } else { "🖼 Frame to thumbnail" })).on_hover_text("Send this frame to the thumbnail maker").clicked() {
                grab(ed, st);
            }
        });
    });

    if ed.playing {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(1.0 / fps.min(60.0)));
    }
    ed.view.stale = false;
}

/// While playing: the decoder for this clip (started at the right place), and its newest due frame.
#[allow(clippy::too_many_arguments)]
fn play_frame(v: &mut Viewer, ctx: &egui::Context, bin: &str, p: &Project, o: &Placed, c: &cr_core::project::Clip, path: &str, src_t: f64, fps: f64, (w, h): (u32, u32), fr: &Framing) -> Option<Arc<Frame>> {
    let key = (w, h, fr.mode.clone(), (fr.pan_x * 1000.0) as i32, (fr.pan_y * 1000.0) as i32);
    if v.cur.as_ref().is_some_and(|l| l.clip_id != c.id || l.key != key) {
        // Moved on to the next clip: use its pre-rolled decoder if there is one.
        let nx = v.next.take();
        v.cur = nx.filter(|l| l.clip_id == c.id && l.key == key);
    }
    if v.cur.is_none() {
        let _ = (p, o);
        match Stream::start(ctx, bin, path, src_t, fps, w, h, fr) {
            Ok(s) => v.cur = Some(Live { clip_id: c.id.clone(), key, s }),
            Err(_) => return None,
        }
    }
    let l = v.cur.as_mut()?;
    if let Some(f) = l.s.frame_at(src_t, fps) {
        v.base = Some((Want { path: path.into(), src_t: (src_t * 1000.0) as i64, w, h, mode: fr.mode.clone(), pan: (0, 0), image: false }, f.clone()));
        return Some(f);
    }
    // Not decoded yet: keep showing the last picture of this clip.
    v.base.as_ref().filter(|(wn, _)| wn.path == path).map(|(_, f)| f.clone())
}

/// Starts the next clip's decoder about 1.5 s before it is needed.
#[allow(clippy::too_many_arguments)]
fn preroll(v: &mut Viewer, ctx: &egui::Context, bin: &str, p: &Project, o: &Placed, t: f64, fps: f64, (w, h): (u32, u32)) {
    if o.end - t > 1.5 || v.next.is_some() {
        return;
    }
    let Some(c) = p.edit.clips.get(o.index + 1) else { return };
    let Some(m) = p.media(&c.media_id).filter(|m| !m.missing && m.kind == "video") else { return };
    let fr = framing(p, c);
    let key = (w, h, fr.mode.clone(), (fr.pan_x * 1000.0) as i32, (fr.pan_y * 1000.0) as i32);
    if let Ok(s) = Stream::start(ctx, bin, &m.path, c.in_, fps, w, h, &fr) {
        v.next = Some(Live { clip_id: c.id.clone(), key, s });
    }
}

/// While paused: the picture for `want`, fetched in the background; the old picture stays up meanwhile.
fn paused_frame(v: &mut Viewer, ctx: &egui::Context, bin: &str, want: Want, fr: &Framing) -> Option<Arc<Frame>> {
    if let Some((wn, t)) = &v.pending {
        if let Some(r) = t.poll() {
            let wn = wn.clone();
            v.pending = None;
            if let Ok(f) = r {
                v.base = Some((wn, Arc::new(f)));
            }
        }
    }
    let have = v.base.as_ref().is_some_and(|(wn, _)| *wn == want);
    if !have && v.pending.is_none() {
        let (b, wn, fr) = (bin.to_string(), want.clone(), fr.clone());
        let task = Task::spawn(ctx, move || video::still(&b, &wn.path, wn.src_t as f64 / 1000.0, wn.w, wn.h, &fr));
        v.pending = Some((want.clone(), task));
    }
    v.wanted = Some(want);
    v.base.as_ref().map(|(_, f)| f.clone())
}

/// Frame to thumbnail: the frame under the playhead at the footage's own size.
fn grab(ed: &mut Editor, st: &mut Studio) {
    ed.stop();
    let Some(o) = cur_clip(st.p(), ed.t).filter(|o| ed.t >= o.start && ed.t < o.end) else {
        st.toast("Put the playhead over a clip first.");
        return;
    };
    let c = st.p().edit.clips[o.index].clone();
    let Some(m) = st.p().media(&c.media_id).filter(|m| !m.missing).cloned() else {
        st.toast("Put the playhead over a clip first.");
        return;
    };
    let ff = match st.ff() {
        Ok(f) => f.ffmpeg.unwrap_or_default(),
        Err(e) => {
            st.toast(e);
            return;
        }
    };
    let t = if m.kind == "image" { 0.0 } else { c.in_ + (ed.t - o.start) };
    let (w, h) = ((m.width as u32).max(2) & !1, (m.height as u32).max(2) & !1);
    let name = format!("frame {}", fmt(ed.t));
    ed.view.grab = Some(Task::spawn(&st.ctx, move || {
        if m.kind == "image" {
            video::picture(&ff, &m.path, w, h, 4096).map(|f| (f, name))
        } else {
            video::still(&ff, &m.path, t, w, h, &Framing::none()).map(|f| (f, name))
        }
    }));
}
