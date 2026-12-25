//! Render on Colab: package the edit (footage, filter graph, render.py, notebook) into a folder for
//! Google Drive, then bring the finished video back into the project.

use crate::screens::edit::{self, Editor};
use cr_core::colab::{self, DriveRoot, PackOpts, PackProgress, PackResult};
use cr_core::ffmpeg::{self, Job, Out};
use cr_core::project::{ColabPack, RenderRec};
use cr_core::util::{fmt, fmt_bytes, now_ms, uid};
use cr_ui::state::{dialog, open_url, show_in_folder, Event, Studio, Tab, Task};
use cr_ui::theme::{DANGER, MU};
use cr_ui::widgets;
use egui::RichText;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

#[derive(Clone, Copy, PartialEq)]
enum Dest {
    Drive,
    Exports,
    Custom,
}

enum Phase {
    Form,
    Running { rx: Receiver<PackProgress>, task: Task<Result<PackResult, String>>, last: Option<PackProgress> },
    Done(PackResult),
    Failed(String),
}

pub struct ColabDialog {
    open: bool,
    phase: Phase,
    out: Option<Out>,
    job: Option<Job>,
    info: String,
    roots: Vec<DriveRoot>,
    drive: Option<String>,
    custom: Option<String>,
    choice: Dest,
    hash_at: String,
}
impl Default for ColabDialog {
    fn default() -> Self {
        ColabDialog { open: false, phase: Phase::Form, out: None, job: None, info: String::new(), roots: vec![], drive: None, custom: None, choice: Dest::Exports, hash_at: String::new() }
    }
}

impl ColabDialog {
    pub fn busy(&self) -> bool {
        matches!(self.phase, Phase::Running { .. })
    }

    pub fn open(&mut self, st: &mut Studio, _ed: &mut Editor, o: Option<Out>) {
        if !st.has_project() {
            return;
        }
        if self.busy() {
            self.open = true;
            return;
        }
        let s = edit::stats(st.p());
        if s.clips == 0 {
            st.toast("Add some clips to the timeline first.");
            st.emit(Event::Tab(Tab::Edit));
            return;
        }
        let es = &st.p().edit.settings;
        let out = o.unwrap_or_else(|| Out {
            path: String::new(),
            w: es.w as f64,
            h: es.h as f64,
            fps: Some(es.fps),
            crf: Some(es.crf),
            preset: Some(if es.preset.is_empty() { "medium".into() } else { es.preset.clone() }),
            abr: Some(if es.abr.is_empty() { "320k".into() } else { es.abr.clone() }),
        });
        self.roots = colab::drive_roots();
        self.drive = self.roots.iter().find(|x| x.colab == "/content/drive/MyDrive").map(|m| Path::new(&m.root).join("Cutting Room Colab").to_string_lossy().into_owned());
        self.custom = st.p().colab_dest.clone();
        self.choice = if self.custom.is_some() { Dest::Custom } else if self.drive.is_some() { Dest::Drive } else { Dest::Exports };
        self.phase = Phase::Form;
        self.job = None;
        match edit::build_job(st, Out { path: "colab.mp4".into(), ..out.clone() }).and_then(|j| colab::plan(&j).map(|p| (j, p))) {
            Ok((j, p)) => {
                self.info = format!(
                    "{} at {} × {}, {} fps · {} file{} to copy, {}",
                    fmt(s.duration),
                    out.w,
                    out.h,
                    cr_core::util::js_num(out.fps.unwrap_or(30.0)),
                    p.files.len(),
                    if p.files.len() == 1 { "" } else { "s" },
                    fmt_bytes(p.bytes as f64)
                );
                self.job = Some(j);
            }
            Err(e) => self.info = format!("Can't make a pack: {e}"),
        }
        self.out = Some(out);
        self.open = true;
    }

    fn parent(&self, st: &Studio) -> PathBuf {
        match self.choice {
            Dest::Drive => PathBuf::from(self.drive.clone().unwrap_or_default()),
            Dest::Custom => PathBuf::from(self.custom.clone().unwrap_or_default()),
            Dest::Exports => st.abs("exports/colab"),
        }
    }

    fn make(&mut self, st: &mut Studio) {
        let Some(job) = self.job.clone() else { return };
        st.save_now();
        let parent = self.parent(st);
        let name = st.p().name.clone();
        let hash = st.p().edit_hash();
        self.hash_at = hash.clone();
        let roots = self.roots.clone();
        let (tx, rx) = channel();
        let ctx = st.ctx.clone();
        let task = Task::spawn(&st.ctx, move || {
            colab::make_pack(&PackOpts { job: &job, parent: &parent, name: &name, project: Some(&name), edit_hash: Some(&hash), roots: &roots }, |p| {
                let _ = tx.send(p);
                ctx.request_repaint();
            })
        });
        self.phase = Phase::Running { rx, task, last: None };
    }

    pub fn ui(&mut self, ctx: &egui::Context, st: &mut Studio, _ed: &mut Editor) {
        // Finish a running pack even while the dialog is hidden.
        if let Phase::Running { rx, task, last } = &mut self.phase {
            while let Ok(p) = rx.try_recv() {
                *last = Some(p);
            }
            if let Some(r) = task.poll() {
                self.phase = match r {
                    Ok(r) => {
                        let out = self.out.clone().unwrap_or(Out { path: String::new(), w: 0.0, h: 0.0, fps: None, crf: None, preset: None, abr: None });
                        let rec = ColabPack {
                            id: format!("c{}", uid()),
                            dir: r.dir.clone(),
                            name: st.p().name.clone(),
                            created: now_ms(),
                            edit_hash: Some(self.hash_at.clone()),
                            w: out.w,
                            h: out.h,
                            fps: out.fps.unwrap_or(30.0),
                            duration: r.duration,
                            colab_dir: r.colab_dir.clone(),
                            extra: Default::default(),
                        };
                        let p = st.pm();
                        p.colab_packs.retain(|x| x.dir != rec.dir);
                        p.colab_packs.push(rec);
                        st.mark_dirty();
                        st.emit(Event::RendersChanged);
                        if !self.open {
                            st.toast("Colab pack ready.");
                        }
                        Phase::Done(r)
                    }
                    Err(e) => Phase::Failed(e),
                };
            }
        }
        if !self.open {
            return;
        }
        let mut open = true;
        let mut close = false;
        cr_ui::widgets::dialog(ctx, "Render on Google Colab", 600.0, &mut open, |ui| {
            ui.set_width(620.0);
            match &self.phase {
                Phase::Form => {
                    widgets::hint(ui, "Makes a folder with your footage, a render script and a notebook. Open the notebook in Colab, run it, and the finished video lands in the folder's output. Colab's GPUs encode much faster than most PCs.");
                    ui.add_space(4.0);
                    ui.label(RichText::new(&self.info).color(MU));
                    ui.add_space(8.0);
                    ui.label(RichText::new("Where should the pack go?").strong());
                    let exports = st.abs("exports/colab").to_string_lossy().into_owned();
                    let mut ch = self.choice;
                    if let Some(d) = &self.drive {
                        ui.radio_value(&mut ch, Dest::Drive, "Google Drive (synced by Drive for desktop: no upload step)");
                        ui.label(RichText::new(d).monospace().size(10.5).color(MU));
                    }
                    ui.radio_value(&mut ch, Dest::Exports, "The project's exports folder");
                    ui.label(RichText::new(&exports).monospace().size(10.5).color(MU));
                    if let Some(c) = &self.custom {
                        ui.radio_value(&mut ch, Dest::Custom, "Somewhere else");
                        ui.label(RichText::new(c).monospace().size(10.5).color(MU));
                    }
                    self.choice = ch;
                    if widgets::small(ui, "Choose another folder…").clicked() {
                        let start = self.custom.clone().or(self.drive.clone()).map(PathBuf::from).unwrap_or_else(|| st.abs("exports"));
                        if let Some(d) = dialog::pick_folder("Where should the Colab pack go?", Some(&start)) {
                            let d = d.to_string_lossy().into_owned();
                            self.custom = Some(d.clone());
                            self.choice = Dest::Custom;
                            st.pm().colab_dest = Some(d);
                            st.mark_dirty();
                        }
                    }
                    ui.add_space(6.0);
                    let name = colab::safe(&st.p().name);
                    let dir = self.parent(st).join(format!("{name} colab"));
                    match colab::colab_path_for(&dir, &self.roots) {
                        Some(c) => {
                            ui.label(RichText::new(format!("Colab will find it at {c}. The notebook is already pointed there.")).size(12.0));
                        }
                        None => {
                            ui.label(RichText::new(format!("This folder isn't in Google Drive. Upload the {name} colab folder to the top of My Drive (the notebook looks there), or change PACK_DIR in the notebook.")).size(12.0));
                        }
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(self.job.is_some(), egui::Button::new(RichText::new("Make Colab pack").strong()).fill(cr_ui::theme::AC)).clicked() {
                            self.make(st);
                        }
                        if widgets::ghost(ui, "Cancel").clicked() {
                            close = true;
                        }
                    });
                }
                Phase::Running { last, .. } => {
                    ui.label("Copying media into the pack…");
                    ui.add_space(6.0);
                    let (done, total, file) = last.as_ref().map(|p| (p.done, p.total, p.file.clone())).unwrap_or((0, 1, String::new()));
                    widgets::bar(ui, done as f32 / total.max(1) as f32);
                    ui.label(RichText::new(format!("{} of {} · {}", fmt_bytes(done as f64), fmt_bytes(total as f64), file)).size(11.5).color(MU));
                }
                Phase::Done(r) => {
                    widgets::bar(ui, 1.0);
                    ui.label(format!("Pack ready: {} files, {}{}.", r.files, fmt_bytes(r.bytes as f64), if r.skipped > 0 { format!(" ({} already there)", r.skipped) } else { String::new() }));
                    ui.label(RichText::new(&r.dir).monospace().size(11.0).color(MU));
                    ui.add_space(6.0);
                    let name = colab::safe(&st.p().name);
                    let steps = [
                        if r.colab_dir.is_some() { "Wait for Google Drive to finish uploading the folder.".to_string() } else { format!("Upload the {name} colab folder to the top of My Drive.") },
                        "In Google Drive, right-click Render on Colab.ipynb → Open with → Google Colaboratory.".into(),
                        "Runtime → Change runtime type → L4 GPU if you have compute units (turn on High-RAM too), or T4 on the free tier. Skip A100/H100: no video encoder. Then Runtime → Run all.".into(),
                        "When it's done, come back to Export → Colab packs and press Bring it in.".into(),
                    ];
                    for (i, s) in steps.iter().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(format!("{}.", i + 1)).strong());
                            ui.label(s);
                        });
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if widgets::primary(ui, "Open Google Drive").clicked() {
                            open_url("https://drive.google.com/drive/my-drive");
                        }
                        if ui.button("Show folder").clicked() {
                            show_in_folder(&r.notebook);
                        }
                        if widgets::ghost(ui, "Close").clicked() {
                            close = true;
                        }
                    });
                }
                Phase::Failed(e) => {
                    ui.label("Making the pack failed.");
                    ui.label(RichText::new(e).color(DANGER).size(12.0));
                    if ui.button("Back").clicked() {
                        self.phase = Phase::Form;
                    }
                }
            }
        });
        if close || !open {
            self.open = false;
            if !self.busy() {
                self.phase = Phase::Form;
            }
        }
    }
}

/// Adds a finished render (from a pack's output folder, or anywhere) to the project's renders.
pub fn import_render(st: &mut Studio, file: &str) -> Option<String> {
    let probe = match st.ff() {
        Ok(i) => i.ffprobe.unwrap_or_default(),
        Err(e) => {
            st.toast(e);
            return None;
        }
    };
    let m = ffmpeg::probe(&probe, file);
    if m["ok"].as_bool() != Some(true) || m["kind"] != "video" {
        st.toast("That file isn't a video FFmpeg can read.");
        return None;
    }
    let pack = colab::pack_for_file(Path::new(file));
    let name = Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let rec = RenderRec {
        id: format!("r{}", uid()),
        path: file.to_string(),
        name: name.clone(),
        created: now_ms(),
        duration: m["duration"].as_f64().unwrap_or(0.0),
        w: m["width"].as_f64().unwrap_or(0.0),
        h: m["height"].as_f64().unwrap_or(0.0),
        fps: (m["fps"].as_f64().unwrap_or(0.0) * 100.0).round() / 100.0,
        crf: None,
        edit_hash: pack["editHash"].as_str().map(String::from),
        source: Some("colab".into()),
        extra: Default::default(),
    };
    let id = rec.id.clone();
    let p = st.pm();
    p.renders.retain(|x| x.path != file);
    p.renders.push(rec);
    st.mark_dirty();
    st.emit(Event::RendersChanged);
    st.toast_action(format!("Added {name} to your renders."), "Review it", Event::ReviewOpen { path: file.to_string(), media_id: None, render_id: Some(id.clone()) });
    Some(id)
}
