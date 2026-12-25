//! Edit tab: media bin, preview player, timeline (video, text, music, review notes) and inspector.

mod bin;
mod inspector;
mod timeline;
mod viewer;

use cr_core::ffmpeg::{self, Job, Out};
use cr_core::project::{layout, Clip, MusicItem, Placed, Project, TextLayer};
use cr_core::util::{fmt, uid};
use cr_ui::gfx::{self, Frame};
use cr_ui::state::{Event, Studio, Task};
use cr_ui::theme;
use egui::{Key, Modifiers, Ui};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Clip,
    Text,
    Music,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Sel {
    pub kind: Kind,
    pub id: String,
}

pub struct Stats {
    pub clips: usize,
    pub duration: f64,
    pub texts: usize,
    pub music: usize,
}
pub fn stats(p: &Project) -> Stats {
    Stats { clips: p.edit.clips.len(), duration: p.total(), texts: p.edit.texts.len(), music: p.edit.music.len() }
}

pub fn build_job(st: &Studio, out: Out) -> Result<Job, String> {
    cr_core::job::build(st.p(), st.dir(), out)
}

/// Review notes from the newest review of a render; stale when the edit changed since that render.
pub struct Markers {
    pub notes: Vec<(f64, String, String)>, // start, verdict, text
    pub stale: bool,
}
pub fn markers(p: &Project) -> Markers {
    let r = p.reviews.iter().filter(|r| r.source.render_id.is_some() && !r.notes.is_empty()).max_by(|a, b| a.created.total_cmp(&b.created));
    let Some(r) = r else { return Markers { notes: vec![], stale: false } };
    let rd = p.renders.iter().find(|x| Some(&x.id) == r.source.render_id.as_ref());
    let stale = rd.is_none_or(|rd| rd.edit_hash.as_deref() != Some(p.edit_hash().as_str()));
    Markers { notes: r.notes.iter().map(|n| (n.start, n.verdict.clone(), n.text.clone())).collect(), stale }
}

pub struct Editor {
    pub t: f64,
    pub playing: bool,
    /// Sought while playing: the sound must restart from the new place.
    resound: bool,
    pub pps: f64,
    pub fit: bool,
    pub sel: Option<Sel>,
    hist: Vec<String>,
    hi: usize,
    /// Small pictures of media for the bin and the timeline.
    thumbs: HashMap<String, Option<Arc<Frame>>>,
    thumb_jobs: Vec<(String, Task<Result<Frame, String>>)>,
    probe: Option<Task<Vec<serde_json::Value>>>,
    view: viewer::Viewer,
    tl: timeline::TlState,
    focus_text: bool,
    scroll_to_t: bool,
    bin: bin::BinState,
    lane_pics: HashMap<String, Arc<Frame>>,
}

impl Default for Editor {
    fn default() -> Self {
        Self::new()
    }
}

impl Editor {
    pub fn new() -> Self {
        Editor {
            t: 0.0,
            playing: false,
            resound: false,
            pps: 40.0,
            fit: true,
            sel: None,
            hist: vec![],
            hi: 0,
            thumbs: HashMap::new(),
            thumb_jobs: vec![],
            probe: None,
            view: viewer::Viewer::default(),
            tl: timeline::TlState::default(),
            focus_text: false,
            scroll_to_t: false,
            bin: Default::default(),
            lane_pics: HashMap::new(),
        }
    }

    pub fn reset(&mut self, st: &mut Studio) {
        self.stop();
        self.view.release();
        self.thumbs.clear();
        self.lane_pics.clear();
        self.thumb_jobs.clear();
        self.t = 0.0;
        self.sel = None;
        self.fit = true;
        self.hist.clear();
        self.hi = 0;
        if st.has_project() {
            self.snapshot(st);
            let n = st.p().media.iter().filter(|m| m.missing).count();
            if n > 0 {
                st.toast(format!("{n} media file{} missing. Use Relink in the media list.", if n > 1 { "s are" } else { " is" }));
            }
        }
    }
    pub fn on_show(&mut self, st: &mut Studio) {
        if self.hist.is_empty() && st.has_project() {
            self.snapshot(st);
        }
        self.fit = true;
        self.view.dirty();
    }
    /// Leaving the tab frees every decoder and decoded picture.
    pub fn on_hide(&mut self, _st: &mut Studio) {
        self.stop();
        self.view.release();
        self.thumb_jobs.clear();
        self.lane_pics.clear();
    }

    pub fn event(&mut self, e: &Event, st: &mut Studio) {
        match e {
            Event::Import(paths) => self.import(st, paths.iter().map(|p| p.to_string_lossy().into_owned()).collect()),
            Event::ReviewChanged | Event::RendersChanged => {}
            _ => {}
        }
    }

    /* ---------- history ---------- */

    fn state_json(p: &Project) -> String {
        serde_json::to_string(&serde_json::json!({ "clips": p.edit.clips, "texts": p.edit.texts, "music": p.edit.music })).unwrap_or_default()
    }
    fn snapshot(&mut self, st: &Studio) {
        self.hist = vec![Self::state_json(st.p())];
        self.hi = 0;
    }
    /// Saves an undo step (if anything changed) and marks the project dirty.
    pub fn commit(&mut self, st: &mut Studio) {
        if self.record(st) {
            st.mark_dirty();
        }
    }
    /// Another program (an agent) changed the project file and it was taken in: one undo step, already saved.
    pub fn external(&mut self, st: &mut Studio) {
        self.record(st);
        if self.sel.as_ref().is_some_and(|s| !self.sel_exists(st.p(), s)) {
            self.sel = None;
        }
        self.t = self.t.min(st.p().total());
        self.view.dirty();
    }
    fn record(&mut self, st: &mut Studio) -> bool {
        let s = Self::state_json(st.p());
        if self.hist.get(self.hi) == Some(&s) {
            return false;
        }
        self.hist.truncate(self.hi + 1);
        self.hist.push(s);
        if self.hist.len() > 120 {
            self.hist.remove(0);
        }
        self.hi = self.hist.len() - 1;
        self.view.dirty();
        if self.playing {
            self.restart_audio(st);
        }
        true
    }
    fn restore(&mut self, st: &mut Studio) {
        let Some(s) = self.hist.get(self.hi).cloned() else { return };
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
            let e = &mut st.pm().edit;
            e.clips = serde_json::from_value(v["clips"].clone()).unwrap_or_default();
            e.texts = serde_json::from_value(v["texts"].clone()).unwrap_or_default();
            e.music = serde_json::from_value(v["music"].clone()).unwrap_or_default();
        }
        if self.sel.as_ref().is_some_and(|s| !self.sel_exists(st.p(), s)) {
            self.sel = None;
        }
        st.mark_dirty();
        self.view.dirty();
    }
    pub fn can_undo(&self) -> bool {
        self.hi > 0
    }
    pub fn can_redo(&self) -> bool {
        self.hi + 1 < self.hist.len()
    }
    pub fn undo(&mut self, st: &mut Studio) {
        if self.can_undo() {
            self.hi -= 1;
            self.restore(st);
        }
    }
    pub fn redo(&mut self, st: &mut Studio) {
        if self.can_redo() {
            self.hi += 1;
            self.restore(st);
        }
    }

    /* ---------- selection and edits ---------- */

    pub(super) fn sel_exists_pub(&self, p: &Project, s: &Sel) -> bool {
        self.sel_exists(p, s)
    }
    fn sel_exists(&self, p: &Project, s: &Sel) -> bool {
        match s.kind {
            Kind::Clip => p.edit.clips.iter().any(|x| x.id == s.id),
            Kind::Text => p.edit.texts.iter().any(|x| x.id == s.id),
            Kind::Music => p.edit.music.iter().any(|x| x.id == s.id),
        }
    }
    pub fn select(&mut self, kind: Kind, id: &str) {
        self.sel = Some(Sel { kind, id: id.to_string() });
        self.view.dirty();
    }

    fn new_clip(m: &cr_core::project::Media) -> Clip {
        Clip { id: uid(), media_id: m.id.clone(), in_: 0.0, out: if m.kind == "image" { 5.0 } else { m.duration }, ..Default::default() }
    }
    pub fn add_clip(&mut self, st: &mut Studio, media_id: &str, index: usize) {
        let Some(m) = st.p().media(media_id).cloned() else { return };
        if m.kind == "audio" {
            return self.add_music(st, media_id, self.t);
        }
        let c = Self::new_clip(&m);
        let id = c.id.clone();
        let clips = &mut st.pm().edit.clips;
        let i = index.min(clips.len());
        clips.insert(i, c);
        self.select(Kind::Clip, &id);
        self.commit(st);
    }
    pub fn insert_at_playhead(&mut self, st: &mut Studio, media_id: &str) {
        let l = layout(&st.p().edit.clips);
        if let Some(o) = l.iter().find(|o| self.t > o.start + 0.05 && self.t < o.end - 0.05).copied() {
            self.split_clip(st, o, self.t - o.start);
        }
        let l = layout(&st.p().edit.clips);
        let idx = l.iter().position(|o| o.start >= self.t - 0.001).unwrap_or(l.len());
        self.add_clip(st, media_id, idx);
    }
    pub fn add_music(&mut self, st: &mut Studio, media_id: &str, at: f64) {
        let Some(m) = st.p().media(media_id).cloned() else { return };
        let x = MusicItem { id: uid(), media_id: m.id.clone(), start: at.max(0.0), in_: 0.0, out: if m.duration > 0.0 { m.duration } else { 5.0 }, volume: 0.35, fade_in: 1.0, fade_out: 2.0, extra: Default::default() };
        let (id, start) = (x.id.clone(), x.start);
        st.pm().edit.music.push(x);
        self.select(Kind::Music, &id);
        self.commit(st);
        st.toast(format!("Music added at {} at 35% volume.", fmt(start)));
    }
    fn split_clip(&mut self, st: &mut Studio, o: Placed, off: f64) -> String {
        let clips = &mut st.pm().edit.clips;
        let c = &mut clips[o.index];
        let mut c2 = c.clone();
        c2.id = uid();
        c2.in_ = c.in_ + off;
        c2.fade_in = 0.0;
        c.out = c.in_ + off;
        c.fade_out = 0.0;
        let id = c2.id.clone();
        clips.insert(o.index + 1, c2);
        id
    }
    pub fn split(&mut self, st: &mut Studio) {
        let l = layout(&st.p().edit.clips);
        if let Some(o) = l.iter().find(|o| self.t > o.start + 0.04 && self.t < o.end - 0.04).copied() {
            let id = self.split_clip(st, o, self.t - o.start);
            self.select(Kind::Clip, &id);
            self.commit(st);
            return;
        }
        if let Some(Sel { kind: Kind::Text, id }) = self.sel.clone() {
            let t = self.t;
            let texts = &mut st.pm().edit.texts;
            if let Some(i) = texts.iter().position(|x| x.id == id && t > x.start + 0.05 && t < x.end - 0.05) {
                let mut t2 = texts[i].clone();
                t2.id = uid();
                t2.start = t;
                texts[i].end = t;
                texts.push(t2);
                self.commit(st);
                return;
            }
        }
        st.toast("Move the playhead over a clip to split it.");
    }
    pub fn delete_sel(&mut self, st: &mut Studio) {
        let Some(s) = self.sel.take() else { return };
        let e = &mut st.pm().edit;
        match s.kind {
            Kind::Clip => e.clips.retain(|x| x.id != s.id),
            Kind::Text => e.texts.retain(|x| x.id != s.id),
            Kind::Music => e.music.retain(|x| x.id != s.id),
        }
        self.commit(st);
    }
    pub fn dup_sel(&mut self, st: &mut Studio) {
        let Some(s) = self.sel.clone() else { return };
        let e = &mut st.pm().edit;
        let nid = uid();
        match s.kind {
            Kind::Clip => {
                let Some(i) = e.clips.iter().position(|x| x.id == s.id) else { return };
                let mut n = e.clips[i].clone();
                n.id = nid.clone();
                e.clips.insert(i + 1, n);
            }
            Kind::Text => {
                let Some(t) = e.texts.iter().find(|x| x.id == s.id).cloned() else { return };
                let len = t.end - t.start;
                e.texts.push(TextLayer { id: nid.clone(), start: t.end, end: t.end + len, ..t });
            }
            Kind::Music => {
                let Some(m) = e.music.iter().find(|x| x.id == s.id).cloned() else { return };
                let len = m.len();
                e.music.push(MusicItem { id: nid.clone(), start: m.start + len, ..m });
            }
        }
        self.select(s.kind, &nid);
        self.commit(st);
    }
    pub fn add_text(&mut self, st: &mut Studio) {
        let t = TextLayer { start: self.t, end: self.t + 3.0, ..Default::default() };
        let id = t.id.clone();
        st.pm().edit.texts.push(t);
        self.select(Kind::Text, &id);
        self.focus_text = true;
        self.commit(st);
    }

    /* ---------- playback ---------- */

    pub fn toggle(&mut self, st: &mut Studio) {
        if self.playing {
            self.stop();
        } else {
            self.play(st);
        }
    }
    pub fn play(&mut self, st: &mut Studio) {
        if st.p().edit.clips.is_empty() {
            return;
        }
        let total = st.p().total();
        if self.t >= total - 0.02 {
            self.t = 0.0;
        }
        self.playing = true;
        self.view.start_clock(self.t);
        self.restart_audio(st);
    }
    fn restart_audio(&mut self, st: &mut Studio) {
        let Ok(ff) = st.ff() else { return };
        let p = st.p();
        let mut srcs = Vec::new();
        for o in layout(&p.edit.clips) {
            let c = &p.edit.clips[o.index];
            if let Some(m) = p.media(&c.media_id) {
                if m.kind == "video" && m.has_audio && !c.mute && !m.missing {
                    srcs.push(cr_ui::audio::Source { path: m.path.clone(), src_in: c.in_, at: o.start, dur: o.dur, volume: c.volume, fade_in: c.fade_in, fade_out: c.fade_out });
                }
            }
        }
        for x in &p.edit.music {
            if let Some(m) = p.media(&x.media_id).filter(|m| !m.missing) {
                srcs.push(cr_ui::audio::Source { path: m.path.clone(), src_in: x.in_, at: x.start, dur: x.len(), volume: x.volume, fade_in: x.fade_in, fade_out: x.fade_out });
            }
        }
        let t = self.t;
        self.view.audio.play(ff.ffmpeg.as_deref().unwrap_or("ffmpeg"), t, srcs);
        self.view.start_clock(t);
    }
    pub fn stop(&mut self) {
        self.playing = false;
        self.view.audio.stop();
        self.view.stop_streams();
        self.view.dirty();
    }
    pub fn seek(&mut self, st: &Studio, t: f64) {
        self.t = t.clamp(0.0, st.p().total().max(0.0));
        if self.playing {
            self.view.start_clock(self.t);
            self.resound = true; // the sound has to jump too: it is the clock
        }
        self.view.dirty();
    }

    /* ---------- import ---------- */

    pub fn import(&mut self, st: &mut Studio, paths: Vec<String>) {
        if !st.has_project() {
            return;
        }
        let fresh: Vec<String> = paths.into_iter().filter(|p| !st.p().media.iter().any(|m| &m.path == p)).collect();
        if fresh.is_empty() {
            st.toast("Already in the project.");
            return;
        }
        let ff = match st.ff() {
            Ok(f) => f,
            Err(e) => {
                st.toast(e);
                return;
            }
        };
        st.toast(format!("Reading {} file{}…", fresh.len(), if fresh.len() > 1 { "s" } else { "" }));
        let probe = ff.ffprobe.clone().unwrap_or_default();
        self.probe = Some(Task::spawn(&st.ctx, move || {
            let hs: Vec<_> = fresh.into_iter().map(|p| { let pr = probe.clone(); std::thread::spawn(move || ffmpeg::probe(&pr, &p)) }).collect();
            hs.into_iter().map(|h| h.join().unwrap_or(serde_json::Value::Null)).collect()
        }));
    }
    fn finish_import(&mut self, st: &mut Studio, info: Vec<serde_json::Value>) {
        let (good, bad): (Vec<_>, Vec<_>) = info.into_iter().partition(|i| i["ok"].as_bool() == Some(true));
        cr_core::job::add_media(st.pm(), &good);
        st.mark_dirty();
        let n = good.len();
        if n > 0 {
            let mut m = format!("Imported {n} file{}.", if n > 1 { "s" } else { "" });
            if !bad.is_empty() {
                m += &format!(" {} could not be read.", bad.len());
            }
            st.toast(m);
        } else {
            st.toast(format!("Those files could not be read: {}", bad.iter().map(|b| b["name"].as_str().unwrap_or("?")).collect::<Vec<_>>().join(", ")));
        }
        self.view.dirty();
    }

    /* ---------- the screen ---------- */

    pub fn ui(&mut self, ui: &mut Ui, st: &mut Studio) {
        if let Some(t) = &self.probe {
            if let Some(info) = t.poll() {
                self.probe = None;
                self.finish_import(st, info);
            }
        }
        self.poll_thumbs(st);
        self.keys(ui, st);
        if std::mem::take(&mut self.resound) && self.playing {
            self.restart_audio(st);
        }
        if self.playing {
            self.advance_play(st);
        }

        let full = ui.max_rect();
        gfx::fill(ui, full, theme::P, 0.0);
        egui::Panel::bottom("edTimeline").exact_size(272.0).frame(egui::Frame::new()).show_separator_line(false).show_inside(ui, |ui| {
            timeline::ui(self, ui, st);
        });
        egui::Panel::left("edBin").exact_size(250.0).frame(egui::Frame::new()).show_separator_line(false).show_inside(ui, |ui| {
            bin::ui(self, ui, st);
        });
        egui::Panel::right("edInsp").exact_size(300.0).frame(egui::Frame::new()).show_separator_line(false).show_inside(ui, |ui| {
            inspector::ui(self, ui, st);
        });
        egui::CentralPanel::default().frame(egui::Frame::new()).show_inside(ui, |ui| {
            viewer::ui(self, ui, st);
        });
        // Panel borders.
        let p = ui.painter();
        let ln = egui::Stroke::new(1.0_f32, theme::LN);
        p.hline(full.x_range(), full.bottom() - 272.0, ln);
        p.vline(full.left() + 250.0, full.top()..=full.bottom() - 272.0, ln);
        p.vline(full.right() - 300.0, full.top()..=full.bottom() - 272.0, ln);
    }

    fn keys(&mut self, ui: &mut Ui, st: &mut Studio) {
        // Typing in a field, or a dialog open: leave the keys alone.
        if cr_ui::widgets::dialog_open(ui.ctx()) || ui.ctx().memory(|m| m.focused().is_some()) || ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let fr = 1.0 / if st.p().edit.settings.fps > 0.0 { st.p().edit.settings.fps } else { 30.0 };
        let total = st.p().total();
        let (space, z, y, d, s, t, del, left, right, home, end, esc, shift) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::Space),
                if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) { 2 } else if i.consume_key(Modifiers::COMMAND, Key::Z) { 1 } else { 0 },
                i.consume_key(Modifiers::COMMAND, Key::Y),
                i.consume_key(Modifiers::COMMAND, Key::D),
                i.consume_key(Modifiers::NONE, Key::S),
                i.consume_key(Modifiers::NONE, Key::T),
                i.consume_key(Modifiers::NONE, Key::Delete) || i.consume_key(Modifiers::NONE, Key::Backspace),
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.consume_key(Modifiers::NONE, Key::Home),
                i.consume_key(Modifiers::NONE, Key::End),
                i.consume_key(Modifiers::NONE, Key::Escape),
                i.modifiers.shift,
            )
        });
        if space {
            self.toggle(st);
        }
        if z == 1 {
            self.undo(st);
        }
        if z == 2 || y {
            self.redo(st);
        }
        if d {
            self.dup_sel(st);
        }
        if s {
            self.split(st);
        }
        if t {
            self.add_text(st);
        }
        if del {
            self.delete_sel(st);
        }
        if left || right {
            self.stop();
            let step = if shift { 1.0 } else { fr };
            let nt = self.t + if right { step } else { -step };
            self.seek(st, nt);
            self.scroll_to_t = true;
        }
        if home {
            self.seek(st, 0.0);
            self.scroll_to_t = true;
        }
        if end {
            self.seek(st, total);
            self.scroll_to_t = true;
        }
        if esc {
            self.sel = None;
            self.view.dirty();
        }
    }

    /* ---------- media thumbnails ---------- */

    pub fn thumb(&mut self, st: &mut Studio, media_id: &str) -> Option<Arc<Frame>> {
        if let Some(t) = self.thumbs.get(media_id) {
            return t.clone();
        }
        let m = st.p().media(media_id)?.clone();
        if m.missing || m.kind == "audio" {
            return None;
        }
        let ff = st.ff().ok()?;
        self.thumbs.insert(media_id.to_string(), None);
        let bin = ff.ffmpeg.unwrap_or_default();
        let (w, h) = if m.width > 0.0 && m.height > 0.0 { (160u32, ((160.0 * m.height / m.width).round() as u32).clamp(40, 284)) } else { (160, 90) };
        let at = if m.kind == "video" { (m.duration / 3.0).min(1.0) } else { 0.0 };
        let fr = cr_ui::video::Framing::none();
        self.thumb_jobs.push((media_id.to_string(), Task::spawn(&st.ctx, move || cr_ui::video::still(&bin, &m.path, at, w, h, &fr))));
        None
    }
    fn poll_thumbs(&mut self, _st: &mut Studio) {
        let mut done = vec![];
        for (i, (id, t)) in self.thumb_jobs.iter().enumerate() {
            if let Some(r) = t.poll() {
                self.thumbs.insert(id.clone(), r.ok().map(Arc::new));
                done.push(i);
            }
        }
        for i in done.into_iter().rev() {
            self.thumb_jobs.remove(i);
        }
    }
    pub fn forget_thumb(&mut self, media_id: &str) {
        self.thumbs.remove(media_id);
        self.lane_pics.retain(|k, _| !k.starts_with(&format!("{media_id}@")));
    }
}
