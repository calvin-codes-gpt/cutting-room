//! The review player: plays a file through an FFmpeg pipe paced by the sound card's clock (or the wall
//! clock), and shows a still decoded on a background thread while paused. Nothing is decoded bigger than
//! it is shown, and everything is released when the tab is left.

use cr_core::ffmpeg::Info;
use cr_ui::audio::{Audio, Source};
use cr_ui::gfx::Frame;
use cr_ui::state::Task;
use cr_ui::video::{self, Framing, Stream};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq)]
pub struct Meta {
    pub w: u32,
    pub h: u32,
    pub dur: f64,
    pub fps: f64,
    pub has_audio: bool,
}
impl Meta {
    pub fn from_probe(j: &serde_json::Value) -> Result<Meta, String> {
        if !j["ok"].as_bool().unwrap_or(false) || j["kind"] != "video" {
            return Err("This file can't be played here. Export it as MP4 (H.264) or WebM and try again.".into());
        }
        let n = |k: &str| j[k].as_f64().unwrap_or(0.0);
        let (w, h, dur) = (n("width") as u32, n("height") as u32, n("duration"));
        if w == 0 || h == 0 || dur <= 0.0 {
            return Err("This file can't be played here. Export it as MP4 (H.264) or WebM and try again.".into());
        }
        Ok(Meta { w, h, dur, fps: n("fps"), has_audio: j["hasAudio"].as_bool().unwrap_or(false) })
    }
    pub fn aspect(&self) -> f32 {
        self.w as f32 / self.h as f32
    }
}

fn even_down(n: u32) -> u32 {
    (n.max(2)) & !1
}

/// The pixel size to decode for a picture of aspect `a` inside `max` px: even sides.
pub fn fit_px(a: f32, max: (u32, u32)) -> (u32, u32) {
    let (mw, mh) = (max.0.max(2) as f32, max.1.max(2) as f32);
    let (w, h) = if mw / mh > a { (mh * a, mh) } else { (mw, mw / a) };
    (even_down(w.round() as u32), even_down(h.round() as u32))
}

/// Where pausing lands: on the picture showing, or at the time heard when the picture is well behind.
fn landing(heard: f64, picture: f64, rate: f64) -> f64 {
    if heard - picture > 0.25 * rate.max(1.0) { heard } else { picture }
}

struct Pending {
    task: Task<Result<Frame, String>>,
    t: f64,
    px: (u32, u32),
}

pub struct Player {
    pub meta: Option<Meta>,
    /// The file as FFmpeg opens it.
    pub file: String,
    /// Where we are, in seconds.
    pub t: f64,
    pub playing: bool,
    pub rate: f64,
    audio: Audio,
    stream: Option<Stream>,
    stream_px: (u32, u32),
    /// Playing, but the first frames are still being decoded.
    preroll: Option<Instant>,
    /// Wall clock base: (when, media time then).
    clock0: Option<(Instant, f64)>,
    with_audio: bool,
    pub frame: Option<Arc<Frame>>,
    frame_t: f64,
    /// A frame has come from the stream since play() started.
    moved: bool,
    /// What `frame` shows: (time, pixel size). Paused decoding aims for (t, wanted size).
    shown: Option<(f64, (u32, u32))>,
    pending: Option<Pending>,
    last_px: (u32, u32),
    px_since: Instant,
    /// The first picture could not be decoded.
    pub failed: Option<String>,
}

impl Player {
    pub fn new() -> Player {
        Player {
            meta: None,
            file: String::new(),
            t: 0.0,
            playing: false,
            rate: 1.0,
            audio: Audio::new(),
            stream: None,
            stream_px: (0, 0),
            preroll: None,
            clock0: None,
            with_audio: false,
            frame: None,
            frame_t: 0.0,
            moved: false,
            shown: None,
            pending: None,
            last_px: (0, 0),
            px_since: Instant::now(),
            failed: None,
        }
    }

    pub fn dur(&self) -> f64 {
        self.meta.as_ref().map(|m| m.dur).unwrap_or(0.0)
    }
    pub fn loaded(&self) -> bool {
        self.meta.is_some()
    }
    /// Frames per second to decode at while playing.
    fn play_fps(&self) -> f64 {
        let f = self.meta.as_ref().map(|m| m.fps).unwrap_or(30.0);
        let f = if f > 1.0 { f.min(60.0) } else { 30.0 };
        // Faster than 1x: skip pictures, so as many are shown per second as at normal speed.
        if self.rate > 1.0 { (f / self.rate).max(12.0) } else { f }
    }

    /// Stops everything and frees the decoders, sound and pictures (the file and the time stay).
    pub fn release(&mut self) {
        self.playing = false;
        self.stream = None;
        self.preroll = None;
        self.clock0 = None;
        self.audio.release();
        self.frame = None;
        self.shown = None;
        self.pending = None;
    }
    /// Forgets the file too.
    pub fn clear(&mut self) {
        self.release();
        self.meta = None;
        self.file.clear();
        self.t = 0.0;
        self.failed = None;
    }
    pub fn set_file(&mut self, file: String) {
        self.clear();
        self.file = file;
    }

    fn stop_stream(&mut self) {
        self.stream = None;
        self.preroll = None;
        self.clock0 = None;
        self.audio.stop();
    }

    pub fn pause(&mut self) {
        if !self.playing {
            return;
        }
        self.playing = false;
        self.stop_stream();
        // Land exactly on the picture that is showing, unless a busy computer let it fall behind
        // the sound: then stay where the sound was, and the right picture is fetched.
        let t = landing(self.t, self.frame_t, self.rate);
        if self.moved && self.frame.is_some() && t == self.frame_t {
            self.t = t.min(self.dur());
            self.shown = self.frame.as_ref().map(|f| (self.t, (f.w, f.h)));
        } else {
            self.shown = None;
        }
    }

    /// Starts playing from the current time.
    pub fn play(&mut self, ctx: &egui::Context, ff: &Info, px: (u32, u32)) {
        let Some(meta) = &self.meta else { return };
        if self.playing {
            return;
        }
        if self.t >= meta.dur - 0.05 {
            self.t = 0.0;
        }
        let Some(ffm) = ff.ffmpeg.as_deref() else { return };
        match Stream::start(ctx, ffm, &self.file, self.t, self.play_fps(), px.0, px.1, &Framing::none()) {
            Ok(s) => {
                self.stream_px = (s.w, s.h);
                self.stream = Some(s);
                self.playing = true;
                self.moved = false;
                self.preroll = Some(Instant::now());
                self.pending = None;
            }
            Err(e) => self.failed = Some(e),
        }
    }

    pub fn toggle(&mut self, ctx: &egui::Context, ff: &Info, px: (u32, u32)) {
        if self.playing {
            self.pause();
        } else {
            self.play(ctx, ff, px);
        }
    }

    /// Changes the speed; the sound follows at its normal pitch.
    pub fn set_rate(&mut self, ctx: &egui::Context, ff: &Info, px: (u32, u32), r: f64) {
        let was = self.playing;
        if was {
            self.pause();
        }
        self.rate = r;
        if was {
            self.play(ctx, ff, px);
        }
    }

    /// Call once per UI frame with the pixel size the picture is shown at. Returns the current picture.
    pub fn tick(&mut self, ctx: &egui::Context, ff: &Info, px: (u32, u32)) -> Option<Arc<Frame>> {
        if self.meta.is_none() {
            return None;
        }
        if px != self.last_px {
            self.last_px = px;
            self.px_since = Instant::now();
        }
        let settled = self.px_since.elapsed() > Duration::from_millis(250);
        if !settled {
            ctx.request_repaint_after(Duration::from_millis(260));
        }
        if self.playing {
            self.tick_playing(ctx, ff, px, settled);
        } else {
            self.tick_paused(ctx, ff, px, settled);
        }
        self.frame.clone()
    }

    fn tick_playing(&mut self, ctx: &egui::Context, ff: &Info, px: (u32, u32), settled: bool) {
        let fps = self.play_fps();
        let dur = self.dur();
        // The window changed shape: restart the decoder at the new size.
        if settled && px != self.stream_px && self.preroll.is_none() {
            self.pause();
            self.play(ctx, ff, px);
            return;
        }
        ctx.request_repaint();
        let Some(s) = self.stream.as_mut() else {
            self.playing = false;
            return;
        };
        if let Some(since) = self.preroll {
            if s.primed() || since.elapsed() > Duration::from_secs(3) {
                self.preroll = None;
                let t0 = self.t;
                self.with_audio = self.meta.as_ref().map(|m| m.has_audio).unwrap_or(false);
                if self.with_audio {
                    if let Some(m) = &self.meta {
                        let src = Source { path: self.file.clone(), src_in: 0.0, at: 0.0, dur: m.dur, volume: 1.0, fade_in: 0.0, fade_out: 0.0 };
                        self.audio.play_at(ff.ffmpeg.as_deref().unwrap_or("ffmpeg"), t0, self.rate, vec![src]);
                    }
                }
                self.clock0 = Some((Instant::now(), t0));
            } else {
                return;
            }
        }
        let wall = self.clock0.map(|(i, t0)| t0 + i.elapsed().as_secs_f64() * self.rate).unwrap_or(self.t);
        let now = if self.with_audio { self.audio.clock().unwrap_or(wall) } else { wall };
        self.t = now.min(dur);
        let s = self.stream.as_mut().unwrap();
        if let Some(f) = s.frame_at(self.t, fps) {
            self.frame_t = s.pos;
            self.moved = true;
            self.shown = Some((s.pos, (f.w, f.h)));
            self.frame = Some(f);
        }
        let ended = s.ended;
        if self.t >= dur - 1e-3 || ended {
            self.t = if ended { self.frame_t.min(dur) } else { dur };
            self.playing = false;
            self.stop_stream();
            if self.frame.is_some() {
                self.shown = Some((self.t, self.last_px));
                self.frame_t = self.t;
            }
        }
    }

    fn tick_paused(&mut self, ctx: &egui::Context, ff: &Info, px: (u32, u32), settled: bool) {
        if let Some(p) = &self.pending {
            if let Some(res) = p.task.poll() {
                let (t, ppx) = (p.t, p.px);
                self.pending = None;
                match res {
                    Ok(f) => {
                        self.frame = Some(Arc::new(f));
                        self.frame_t = t;
                        self.shown = Some((t, ppx));
                        self.failed = None;
                    }
                    Err(e) => {
                        self.shown = Some((t, ppx));
                        if self.frame.is_none() {
                            self.failed = Some(e);
                        }
                    }
                }
            }
        }
        if self.pending.is_some() {
            return;
        }
        let same_t = |s: &(f64, (u32, u32))| (s.0 - self.t).abs() < 1e-4;
        let need = match &self.shown {
            None => true,
            Some(s) if !same_t(s) => true,
            // Only the size differs: wait until the window stops changing.
            Some(s) => s.1 != px && settled,
        };
        if !need {
            return;
        }
        let (Some(ffm), Some(meta)) = (ff.ffmpeg.clone(), &self.meta) else { return };
        let fps = if meta.fps > 1.0 { meta.fps } else { 30.0 };
        let (path, t, at) = (self.file.clone(), self.t, (self.t - 0.4 / fps).max(0.0));
        let at = if t <= 0.0 { 0.0 } else { at };
        self.pending = Some(Pending { task: Task::spawn(ctx, move || video::still(&ffm, &path, at, px.0, px.1, &Framing::none())), t, px });
    }
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_pixels() {
        assert_eq!(fit_px(16.0 / 9.0, (1000, 1000)), (1000, 562));
        assert_eq!(fit_px(9.0 / 16.0, (1000, 800)), (450, 800));
        assert_eq!(fit_px(1.0, (3, 3)), (2, 2));
    }

    #[test]
    fn pausing_does_not_jump_back_when_the_picture_lags() {
        assert_eq!(landing(3.02, 3.0, 1.0), 3.0);
        assert_eq!(landing(3.74, 0.94, 2.0), 3.74);
    }

    #[test]
    fn meta_from_probe() {
        let j = serde_json::json!({ "ok": true, "kind": "video", "width": 1920, "height": 1080, "duration": 12.5, "fps": 29.97, "hasAudio": true });
        let m = Meta::from_probe(&j).unwrap();
        assert_eq!((m.w, m.h, m.has_audio), (1920, 1080, true));
        assert!(Meta::from_probe(&serde_json::json!({ "ok": false })).is_err());
        assert!(Meta::from_probe(&serde_json::json!({ "ok": true, "kind": "audio", "duration": 3 })).is_err());
    }
}
