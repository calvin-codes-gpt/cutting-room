//! Render video: size from the project's shape ladder, frame rate, quality, encode speed, audio,
//! where to save; then progress with an ETA, cancel, and "Review this render".

use crate::screens::edit::{self, Editor};
use crate::screens::settings_dlg::SettingsDialog;
use cr_ui::state::{dialog, Event, Studio};
use cr_ui::theme::{DANGER, MU};
use cr_ui::widgets;
use cr_core::ffmpeg::{self, Out, Progress, RenderCanceller, RenderResult};
use cr_core::project::RenderRec;
use cr_core::util::{fmt, safe_name, shape_of, size_ladder, uid, SHAPES};
use egui::RichText;
use std::sync::mpsc::{channel, Receiver};
use std::time::Instant;

const CRFS: [(u32, &str); 6] = [(12, "Maximum (huge file, for archiving or re-editing)"), (15, "Very high"), (18, "High (recommended for YouTube)"), (21, "Good"), (24, "Smaller file"), (28, "Draft (small, fast to check)")];
const PRESETS: [(&str, &str); 5] = [("veryfast", "Fastest (bigger file)"), ("fast", "Fast"), ("medium", "Balanced"), ("slow", "Slow (smaller file)"), ("slower", "Slowest (smallest file)")];
const ABRS: [&str; 4] = ["128k", "192k", "256k", "320k"];
const FPS: [f64; 5] = [24.0, 25.0, 30.0, 50.0, 60.0];

/// "Heavy" = more pixels to push than about 10 minutes of 1080p30.
pub fn is_heavy(duration: f64, w: f64, h: f64, fps: f64) -> bool {
    duration * w * h * fps > 600.0 * 1920.0 * 1080.0 * 30.0
}

struct Running {
    canceller: RenderCanceller,
    progress: Receiver<Progress>,
    done: Receiver<RenderResult>,
    last: Option<Progress>,
    t0: Instant,
    out: Out,
    hash_at: String,
}

enum Phase {
    Form,
    Running(Box<Running>),
    Done { msg: String, path: String, rec_id: String },
    Failed { msg: String, err: String },
}

pub struct RenderDialog {
    open: bool,
    phase: Phase,
    size: (u32, u32),
    fps: f64,
    crf: u32,
    preset: String,
    abr: String,
    path: String,
    colab: Option<Out>,
}
impl Default for RenderDialog {
    fn default() -> Self {
        RenderDialog { open: false, phase: Phase::Form, size: (1920, 1080), fps: 30.0, crf: 18, preset: "medium".into(), abr: "320k".into(), path: String::new(), colab: None }
    }
}

impl RenderDialog {
    pub fn busy(&self) -> bool {
        matches!(self.phase, Phase::Running(_))
    }
    /// The render settings, when "Render on Colab…" was pressed.
    pub fn take_colab(&mut self) -> Option<Out> {
        self.colab.take()
    }

    pub fn open(&mut self, st: &mut Studio, _ed: &Editor, settings: &mut SettingsDialog) {
        if self.busy() {
            self.open = true;
            return;
        }
        let stats = edit::stats(st.p());
        if stats.clips == 0 {
            st.toast("Add some clips to the timeline first.");
            st.emit(Event::Tab(cr_ui::state::Tab::Edit));
            return;
        }
        if let Err(e) = st.ff() {
            st.toast(e);
            if st.ff_info().is_some() {
                settings.open(st); // looked for and not there, rather than still looking
            }
            return;
        }
        let es = &st.p().edit.settings;
        self.size = (es.w, es.h);
        self.fps = es.fps;
        self.crf = CRFS.iter().map(|c| c.0).min_by_key(|c| (*c as i64 - es.crf as i64).abs()).unwrap_or(18);
        self.preset = if es.preset.is_empty() { "medium".into() } else { es.preset.clone() };
        self.abr = if es.abr.is_empty() { "320k".into() } else { es.abr.clone() };
        let n = st.p().renders.len() + 1;
        self.path = st.abs(&format!("exports/{} v{n}.mp4", safe_name(&st.p().name))).to_string_lossy().into_owned();
        self.phase = Phase::Form;
        self.open = true;
    }

    fn out(&self) -> Out {
        Out { path: self.path.clone(), w: self.size.0 as f64, h: self.size.1 as f64, fps: Some(self.fps), crf: Some(self.crf as f64), preset: Some(self.preset.clone()), abr: Some(self.abr.clone()) }
    }

    fn start(&mut self, st: &mut Studio) {
        {
            let es = &mut st.pm().edit.settings;
            es.crf = self.crf as f64;
            es.preset = self.preset.clone();
            es.abr = self.abr.clone();
        }
        st.mark_dirty();
        let out = self.out();
        let r = (|| -> Result<Running, String> {
            let ff = st.ff()?;
            let same = |a: &str, b: &str| a.replace('/', "\\").eq_ignore_ascii_case(&b.replace('/', "\\"));
            if st.p().media.iter().any(|m| same(&m.path, &out.path)) {
                return Err("That name is one of this project's own media files. Choose another name, so the footage is not overwritten.".into());
            }
            let job = edit::build_job(st, out.clone())?;
            let (ptx, prx) = channel();
            let (dtx, drx) = channel();
            let ctx = st.ctx.clone();
            let ctx2 = st.ctx.clone();
            let h = ffmpeg::render(&ff, &job, move |p| {
                let _ = ptx.send(p);
                ctx.request_repaint();
            })?;
            let canceller = h.on_done(move |r| {
                let _ = dtx.send(r);
                ctx2.request_repaint();
            });
            Ok(Running { canceller, progress: prx, done: drx, last: None, t0: Instant::now(), out, hash_at: st.p().edit_hash() })
        })();
        self.phase = match r {
            Ok(r) => Phase::Running(Box::new(r)),
            Err(e) => Phase::Failed { msg: "The render failed.".into(), err: e },
        };
    }

    pub fn ui(&mut self, ctx: &egui::Context, st: &mut Studio, _ed: &mut Editor) {
        // A running render keeps going (and is finished off) even while the dialog is hidden.
        self.poll(st);
        if !self.open {
            return;
        }
        let mut open = true;
        let mut close = false;
        let busy = self.busy();
        cr_ui::widgets::dialog(ctx, "Render video", 600.0, &mut open, |ui| {
            ui.set_width(600.0);
            match &mut self.phase {
                Phase::Form => {
                    let shp = shape_of(st.p().edit.settings.w as f64, st.p().edit.settings.h as f64);
                    let lad = size_ladder(shp);
                    let (pw, ph) = (st.p().edit.settings.w, st.p().edit.settings.h);
                    widgets::row(ui, "Size", |ui| {
                        let cur = lad.iter().find(|r| (r.w, r.h) == self.size).map(|r| r.label.clone()).unwrap_or_else(|| format!("Project · {} × {}", self.size.0, self.size.1));
                        egui::ComboBox::from_id_salt("rSize").selected_text(cur).width(330.0).show_ui(ui, |ui| {
                            ui.label(RichText::new(SHAPES.iter().find(|s| s.0 == shp).map(|s| s.1).unwrap_or("")).color(MU).size(11.5));
                            if !lad.iter().any(|r| (r.w, r.h) == (pw, ph)) {
                                ui.selectable_value(&mut self.size, (pw, ph), format!("Project · {pw} × {ph}"));
                            }
                            for r in &lad {
                                let l = if (r.w, r.h) == (pw, ph) { format!("{} (project)", r.label) } else { r.label.clone() };
                                ui.selectable_value(&mut self.size, (r.w, r.h), l);
                            }
                        });
                    });
                    widgets::row(ui, "Frame rate", |ui| {
                        egui::ComboBox::from_id_salt("rFps").selected_text(cr_core::util::js_num(self.fps)).show_ui(ui, |ui| {
                            for f in FPS {
                                ui.selectable_value(&mut self.fps, f, cr_core::util::js_num(f));
                            }
                        });
                    });
                    widgets::row(ui, "Quality", |ui| {
                        egui::ComboBox::from_id_salt("rCrf").selected_text(CRFS.iter().find(|c| c.0 == self.crf).map(|c| c.1).unwrap_or("")).width(330.0).show_ui(ui, |ui| {
                            for (v, l) in CRFS {
                                ui.selectable_value(&mut self.crf, v, l);
                            }
                        });
                    });
                    widgets::row(ui, "Encode speed", |ui| {
                        egui::ComboBox::from_id_salt("rPreset").selected_text(PRESETS.iter().find(|c| c.0 == self.preset).map(|c| c.1).unwrap_or("Balanced")).width(330.0).show_ui(ui, |ui| {
                            for (v, l) in PRESETS {
                                ui.selectable_value(&mut self.preset, v.to_string(), l);
                            }
                        });
                    });
                    widgets::row(ui, "Audio", |ui| {
                        egui::ComboBox::from_id_salt("rAbr").selected_text(self.abr.clone()).show_ui(ui, |ui| {
                            for a in ABRS {
                                ui.selectable_value(&mut self.abr, a.to_string(), a);
                            }
                        });
                    });
                    widgets::row(ui, "Save as", |ui| {
                        ui.add(egui::Label::new(RichText::new(&self.path).monospace().size(11.0)).truncate()).on_hover_text(&self.path);
                    });
                    ui.horizontal(|ui| {
                        ui.add_space(94.0);
                        if ui.button("Change…").clicked() {
                            if let Some(p) = dialog::save_file("Save the video as", std::path::Path::new(&self.path), "MP4 video", &["mp4"]) {
                                let mut s = p.to_string_lossy().into_owned();
                                if !s.to_lowercase().ends_with(".mp4") {
                                    s.push_str(".mp4");
                                }
                                self.path = s;
                            }
                        }
                    });
                    let s = edit::stats(st.p());
                    widgets::hint(
                        ui,
                        &format!(
                            "{} clip{}, {} text title{}, {} music track{} · {} long. H.264 + AAC MP4, ready for YouTube.",
                            s.clips,
                            if s.clips == 1 { "" } else { "s" },
                            s.texts,
                            if s.texts == 1 { "" } else { "s" },
                            s.music,
                            if s.music == 1 { "" } else { "s" },
                            fmt(s.duration)
                        ),
                    );
                    if is_heavy(s.duration, self.size.0 as f64, self.size.1 as f64, self.fps) {
                        ui.label(RichText::new(format!("This is a big render ({} at {} × {}, {} fps). You can send it to Google Colab instead and keep this PC free.", fmt(s.duration), self.size.0, self.size.1, self.fps)).color(cr_ui::theme::MARK));
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if widgets::primary(ui, "Render").clicked() {
                            self.start(st);
                        }
                        if ui.button("Render on Colab…").on_hover_text("Package everything for Google Colab and render it there").clicked() {
                            let es = &mut st.pm().edit.settings;
                            es.crf = self.crf as f64;
                            es.preset = self.preset.clone();
                            es.abr = self.abr.clone();
                            st.mark_dirty();
                            self.colab = Some(self.out());
                            close = true;
                        }
                    });
                }
                Phase::Running(r) => {
                    let name = std::path::Path::new(&r.out.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    ui.label(format!("Rendering {name}…"));
                    ui.add_space(6.0);
                    let pct = r.last.as_ref().map(|p| p.pct).unwrap_or(0.0);
                    widgets::bar(ui, pct as f32);
                    if let Some(p) = &r.last {
                        let el = r.t0.elapsed().as_secs_f64();
                        let eta = if p.pct > 0.02 { Some(el / p.pct - el) } else { None };
                        let mut s = format!("{}% · {} of {}", (p.pct * 100.0).round(), fmt(p.time), fmt(p.total));
                        if !p.speed.is_empty() {
                            s += &format!(" · {}", p.speed);
                        }
                        if let Some(e) = eta {
                            s += &format!(" · about {} s left", e.ceil());
                        }
                        ui.label(RichText::new(s).monospace().size(11.5).color(MU));
                    } else {
                        ui.label(RichText::new("Starting FFmpeg…").color(MU));
                    }
                    ui.add_space(8.0);
                    if widgets::danger(ui, "Cancel").clicked() {
                        r.canceller.cancel();
                    }
                }
                Phase::Done { msg, path, rec_id } => {
                    ui.label(msg.as_str());
                    widgets::bar(ui, 1.0);
                    ui.label(RichText::new(path.as_str()).monospace().size(11.0).color(MU));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if widgets::mark_button(ui, "Review this render").clicked() {
                            st.emit(Event::ReviewOpen { path: path.clone(), media_id: None, render_id: Some(rec_id.clone()) });
                            close = true;
                        }
                        if ui.button("Show in folder").clicked() {
                            cr_ui::state::show_in_folder(path);
                        }
                        if widgets::ghost(ui, "Close").clicked() {
                            close = true;
                        }
                    });
                }
                Phase::Failed { msg, err } => {
                    ui.label(msg.as_str());
                    if !err.is_empty() {
                        egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                            ui.label(RichText::new(err.as_str()).monospace().size(11.0).color(DANGER));
                        });
                    }
                    if ui.button("Back").clicked() {
                        self.phase = Phase::Form;
                    }
                }
            }
        });
        if close || (!open && !busy) {
            self.open = false;
            if !matches!(self.phase, Phase::Running(_)) {
                self.phase = Phase::Form;
            }
        } else if !open {
            // Hiding a running render keeps it going.
            self.open = false;
        }
    }

    fn poll(&mut self, st: &mut Studio) {
        let Phase::Running(r) = &mut self.phase else { return };
        while let Ok(p) = r.progress.try_recv() {
            r.last = Some(p);
        }
        let Ok(res) = r.done.try_recv() else { return };
        if res.cancelled {
            self.phase = Phase::Failed { msg: "Cancelled. The partial file was removed.".into(), err: String::new() };
            return;
        }
        if !res.ok {
            self.phase = Phase::Failed { msg: "The render failed.".into(), err: res.error.unwrap_or_else(|| "FFmpeg failed.".into()) };
            self.open = true;
            return;
        }
        let name = std::path::Path::new(&res.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let rec = RenderRec {
            id: format!("r{}", uid()),
            path: res.path.clone(),
            name: name.clone(),
            created: cr_core::util::now_ms(),
            duration: res.total,
            w: r.out.w,
            h: r.out.h,
            fps: r.out.fps.unwrap_or(30.0),
            crf: r.out.crf,
            edit_hash: Some(r.hash_at.clone()),
            source: None,
            extra: Default::default(),
        };
        let secs = r.t0.elapsed().as_secs();
        let rec_id = rec.id.clone();
        let p = st.pm();
        p.renders.retain(|x| x.path != rec.path);
        p.renders.push(rec);
        st.mark_dirty();
        st.emit(Event::RendersChanged);
        if !self.open {
            st.toast_action(format!("Render finished: {name}"), "Review it", Event::ReviewOpen { path: res.path.clone(), media_id: None, render_id: Some(rec_id.clone()) });
        }
        self.phase = Phase::Done { msg: format!("Done in {secs} s: {name}"), path: res.path, rec_id };
    }
}
