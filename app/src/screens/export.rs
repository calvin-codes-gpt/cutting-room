//! Export tab: one place for the rendered video, every thumbnail and every review pack.

use crate::screens::colab_dlg::import_render;
use cr_core::colab;
use cr_core::ffmpeg::Info;
use cr_core::project::{Project, RenderRec};
use cr_core::util::{date_stamp, fmt, fmt_bytes, fmt_short, now_ms, safe_name, time_stamp};
use cr_ui::gfx::{self, Frame};
use cr_ui::state::{dialog, open_path, show_in_folder, Event, Studio, Task};
use cr_ui::theme::{self, DANGER, MU, OK};
use cr_ui::widgets;
use egui::{vec2, RichText, Ui};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

type Job<T> = Task<Result<T, String>>;

pub struct Export {
    fmt: String,
    picked: HashSet<String>,
    clips: bool,
    zip: bool,
    exists: HashMap<String, bool>,
    packs: HashMap<String, serde_json::Value>,
    previews: HashMap<String, Option<Arc<Frame>>>,
    preview_jobs: Vec<(String, Job<Frame>)>,
    thumbs_job: Option<Job<Vec<String>>>,
    review_jobs: HashMap<String, Job<cr_review::ExportedReview>>,
    all: Option<(Receiver<(f32, String)>, Job<String>)>,
    all_state: (f32, String, Option<bool>),
}

impl Default for Export {
    fn default() -> Self {
        Self::new()
    }
}

impl Export {
    pub fn new() -> Self {
        Export {
            fmt: "jpg".into(),
            picked: HashSet::new(),
            clips: true,
            zip: false,
            exists: HashMap::new(),
            packs: HashMap::new(),
            previews: HashMap::new(),
            preview_jobs: vec![],
            thumbs_job: None,
            review_jobs: HashMap::new(),
            all: None,
            all_state: (0.0, String::new(), None),
        }
    }
    pub fn reset(&mut self, _st: &mut Studio) {
        *self = Export::new();
    }
    /// Re-checks files on disk each time the tab is shown.
    pub fn on_show(&mut self, st: &mut Studio) {
        if !st.has_project() {
            return;
        }
        self.exists = st.p().renders.iter().map(|r| (r.id.clone(), Path::new(&r.path).is_file())).collect();
        self.packs = st.p().colab_packs.iter().map(|p| (p.id.clone(), colab::outputs(Path::new(&p.dir)))).collect();
        self.picked = st.p().thumbs.iter().map(|d| d.id.clone()).collect();
        self.previews.clear();
    }
    pub fn on_hide(&mut self, _st: &mut Studio) {
        self.previews.clear();
        self.preview_jobs.clear();
    }
    pub fn event(&mut self, e: &Event, st: &mut Studio) {
        if matches!(e, Event::RendersChanged) && st.has_project() {
            self.on_show(st);
        }
    }

    fn poll(&mut self, st: &mut Studio) {
        let mut done = vec![];
        for (i, (id, t)) in self.preview_jobs.iter().enumerate() {
            if let Some(r) = t.poll() {
                self.previews.insert(id.clone(), r.ok().map(Arc::new));
                done.push(i);
            }
        }
        for i in done.into_iter().rev() {
            self.preview_jobs.remove(i);
        }
        if let Some(t) = &self.thumbs_job {
            if let Some(r) = t.poll() {
                self.thumbs_job = None;
                match r {
                    Ok(out) if !out.is_empty() => {
                        let first = out[0].clone();
                        st.toast_action(format!("Exported {} thumbnail{}.", out.len(), if out.len() > 1 { "s" } else { "" }), "Show", Event::ShowFile(first));
                    }
                    Ok(_) => {}
                    Err(e) => st.toast(format!("Export failed: {e}")),
                }
            }
        }
        let ids: Vec<String> = self.review_jobs.keys().cloned().collect();
        for id in ids {
            if let Some(r) = self.review_jobs[&id].poll() {
                self.review_jobs.remove(&id);
                match r {
                    Ok(x) => {
                        let show = x.zip.clone().unwrap_or_else(|| x.dir.join("notes.md"));
                        st.toast_action("Review exported.", "Show", Event::ShowFile(show.to_string_lossy().into_owned()));
                    }
                    Err(e) => st.toast(format!("Export failed: {e}")),
                }
            }
        }
        if let Some((rx, t)) = &self.all {
            while let Ok((f, m)) = rx.try_recv() {
                self.all_state = (f, m, None);
            }
            if let Some(r) = t.poll() {
                self.all = None;
                match r {
                    Ok(m) => {
                        self.all_state = (1.0, m, Some(true));
                        open_path(&st.abs("exports").to_string_lossy());
                    }
                    Err(e) => self.all_state = (self.all_state.0, format!("Export failed: {e}"), Some(false)),
                }
            }
        }
    }

    fn preview(&mut self, st: &mut Studio, d: &cr_core::thumb::ThumbDoc) -> Option<Arc<Frame>> {
        if let Some(p) = self.previews.get(&d.id) {
            return p.clone();
        }
        let ff = st.ff().ok()?;
        self.previews.insert(d.id.clone(), None);
        let (dir, doc) = (st.dir().to_path_buf(), d.clone());
        self.preview_jobs.push((d.id.clone(), Task::spawn(&st.ctx, move || cr_thumbs::thumb_preview(&ff, &dir, &doc, 128))));
        None
    }

    pub fn ui(&mut self, ui: &mut Ui, st: &mut Studio) {
        self.poll(st);
        gfx::fill(ui, ui.max_rect(), theme::BG, 0.0);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::same(18)).show(ui, |ui| {
                let w = ui.available_width();
                let col = ((w - 18.0) / 2.0).max(380.0);
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(col);
                        panel(ui, |ui| self.video(ui, st));
                    });
                    ui.add_space(18.0);
                    ui.vertical(|ui| {
                        ui.set_width(col);
                        panel(ui, |ui| self.thumbs(ui, st));
                    });
                });
                ui.add_space(18.0);
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(col);
                        panel(ui, |ui| self.reviews(ui, st));
                    });
                    ui.add_space(18.0);
                    ui.vertical(|ui| {
                        ui.set_width(col);
                        panel(ui, |ui| self.everything(ui, st));
                    });
                });
            });
        });
    }

    fn video(&mut self, ui: &mut Ui, st: &mut Studio) {
        ui.label(RichText::new("Video").font(theme::bold(18.0)));
        widgets::hint(ui, "Renders are saved in the project's exports folder unless you chose somewhere else.");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if widgets::primary(ui, "Render now…").clicked() {
                st.emit(Event::OpenRender);
            }
            if ui.button("Render on Colab…").clicked() {
                st.emit(Event::OpenColab);
            }
            if widgets::ghost(ui, "Add a render…").on_hover_text("Add a finished video file (say, one you downloaded from Colab) to this list").clicked() {
                if let Some(p) = dialog::open_file("Add a finished render", "Video", &["mp4", "mov", "mkv", "webm"]) {
                    import_render(st, &p.to_string_lossy());
                }
            }
        });
        ui.add_space(6.0);
        let hash = st.p().edit_hash();
        let mut rs: Vec<RenderRec> = st.p().renders.clone();
        rs.sort_by(|a, b| b.created.total_cmp(&a.created));
        if rs.is_empty() {
            widgets::hint(ui, "No renders yet.");
        }
        let mut forget = None;
        for (i, r) in rs.iter().enumerate() {
            let exists = *self.exists.entry(r.id.clone()).or_insert_with(|| Path::new(&r.path).is_file());
            widgets::list_row(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width() - 150.0);
                        ui.add(egui::Label::new(RichText::new(format!("{}{}", if i == 0 { "★ " } else { "" }, r.name)).strong()).truncate());
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.label(RichText::new(format!("{} · {} · {}×{} {}fps", time_stamp(r.created), fmt(r.duration), r.w, r.h, cr_core::util::js_num(r.fps))).size(11.0).color(MU));
                            if r.source.as_deref() == Some("colab") {
                                ui.label(RichText::new("  Colab").size(11.0).color(theme::THINK));
                            }
                            if !exists {
                                ui.label(RichText::new(" · file missing").size(11.0).color(DANGER));
                            }
                            if r.edit_hash.as_deref() == Some(hash.as_str()) {
                                ui.label(RichText::new(" · matches current edit").size(11.0).color(MU));
                            }
                        });
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new("×").frame(false)).on_hover_text("Remove from this list (keeps the file)").clicked() {
                            forget = Some(r.id.clone());
                        }
                        if exists {
                            if widgets::small(ui, "Review").clicked() {
                                st.emit(Event::ReviewOpen { path: r.path.clone(), media_id: None, render_id: Some(r.id.clone()) });
                            }
                            if widgets::small(ui, "Show").clicked() {
                                show_in_folder(&r.path);
                            }
                        }
                    });
                });
            });
        }
        if let Some(id) = forget {
            st.pm().renders.retain(|x| x.id != id);
            st.mark_dirty();
            st.emit(Event::RendersChanged);
        }

        ui.add_space(14.0);
        ui.label(RichText::new("Colab packs").font(theme::bold(14.0)));
        widgets::hint(ui, "For long renders: the footage, a render script and a notebook, ready for Google Drive.");
        let mut ps = st.p().colab_packs.clone();
        ps.sort_by(|a, b| b.created.total_cmp(&a.created));
        if ps.is_empty() {
            widgets::hint(ui, "None yet. Use Render on Colab for long renders.");
        }
        let mut forget = None;
        let mut bring = None;
        for p in &ps {
            let o = self.packs.entry(p.id.clone()).or_insert_with(|| colab::outputs(Path::new(&p.dir))).clone();
            let f = o["files"].get(0).cloned();
            let have = f.as_ref().is_some_and(|f| st.p().renders.iter().any(|r| Some(r.path.as_str()) == f["path"].as_str()));
            widgets::list_row(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width() - 190.0);
                        ui.add(egui::Label::new(RichText::new(format!("{} colab", p.name)).strong()).truncate());
                        ui.label(
                            RichText::new(format!(
                                "{} · {} · {}×{} {}fps · {}",
                                time_stamp(p.created),
                                fmt(p.duration),
                                p.w,
                                p.h,
                                cr_core::util::js_num(p.fps),
                                if p.edit_hash.as_deref() == Some(hash.as_str()) { "matches current edit" } else { "edit has changed since" }
                            ))
                            .size(11.0)
                            .color(MU),
                        );
                        if o["exists"] != true {
                            ui.label(RichText::new("folder missing").size(11.0).color(DANGER));
                        } else if let Some(f) = &f {
                            if have {
                                ui.label(RichText::new("finished · added to your renders").size(11.0).color(MU));
                            } else {
                                ui.label(RichText::new(format!("finished: {} ({})", f["name"].as_str().unwrap_or(""), fmt_bytes(f["bytes"].as_f64().unwrap_or(0.0)))).size(11.0).strong().color(OK));
                            }
                        } else {
                            ui.label(RichText::new("waiting for the render").size(11.0).color(MU));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new("×").frame(false)).on_hover_text("Remove from this list (keeps the folder)").clicked() {
                            forget = Some(p.id.clone());
                        }
                        if o["exists"] == true && widgets::small(ui, "Open folder").clicked() {
                            open_path(&p.dir);
                        }
                        if let Some(f) = &f {
                            if !have && widgets::small_primary(ui, "Bring it in").clicked() {
                                bring = f["path"].as_str().map(String::from);
                            }
                        }
                    });
                });
            });
        }
        if let Some(id) = forget {
            st.pm().colab_packs.retain(|x| x.id != id);
            st.mark_dirty();
        }
        if let Some(f) = bring {
            import_render(st, &f);
            self.on_show(st);
        }
    }

    fn thumbs(&mut self, ui: &mut Ui, st: &mut Studio) {
        ui.label(RichText::new("Thumbnails").font(theme::bold(18.0)));
        widgets::hint(ui, "1280 × 720, or 1080 × 1920 for vertical covers. JPG is kept under YouTube's 2 MB limit.");
        ui.add_space(6.0);
        let docs = st.p().thumbs.clone();
        ui.horizontal(|ui| {
            widgets::select(ui, "xTfmt", &mut self.fmt, &[("jpg", "JPG"), ("png", "PNG")]);
            let busy = self.thumbs_job.is_some();
            if ui.add_enabled(!docs.is_empty() && !busy, egui::Button::new(RichText::new(if busy { "Exporting…" } else { "Export selected" }).strong()).fill(theme::AC)).clicked() {
                let ids: Vec<String> = docs.iter().filter(|d| self.picked.contains(&d.id)).map(|d| d.id.clone()).collect();
                self.export_thumbs(st, ids);
            }
        });
        ui.add_space(6.0);
        if docs.is_empty() {
            widgets::hint(ui, "No thumbnails yet. Make one on the Thumbnails tab.");
        }
        for d in &docs {
            let pic = self.preview(st, d);
            widgets::list_row_pic(ui, |ui| {
                ui.horizontal(|ui| {
                    let mut on = self.picked.contains(&d.id);
                    if ui.checkbox(&mut on, "").changed() {
                        if on {
                            self.picked.insert(d.id.clone());
                        } else {
                            self.picked.remove(&d.id);
                        }
                    }
                    let (r, _) = ui.allocate_exact_size(vec2(96.0, 54.0), egui::Sense::hover());
                    gfx::fill(ui, r, theme::FIELD, 4.0);
                    if let Some(f) = &pic {
                        gfx::show_clipped(ui, gfx::fit(r, f.w as f32, f.h as f32), r, f);
                    }
                    ui.vertical(|ui| {
                        ui.add(egui::Label::new(RichText::new(&d.name).strong()).truncate());
                        let mut s = if d.is_vertical() { "Vertical · 1080×1920".to_string() } else { "1280×720".to_string() };
                        if !d.pv.title.is_empty() {
                            s += &format!(" · {}", d.pv.title);
                        }
                        ui.add(egui::Label::new(RichText::new(s).size(11.0).color(MU)).truncate());
                    });
                });
            });
        }
    }

    fn export_thumbs(&mut self, st: &mut Studio, ids: Vec<String>) {
        let ff = match st.ff() {
            Ok(f) => f,
            Err(e) => {
                st.toast(e);
                return;
            }
        };
        let (dir, docs, fmtx) = (st.dir().to_path_buf(), st.p().thumbs.clone(), self.fmt.clone());
        self.thumbs_job = Some(Task::spawn(&st.ctx, move || write_thumbs(&ff, &dir, &docs, &ids, &fmtx)));
    }

    fn reviews(&mut self, ui: &mut Ui, st: &mut Studio) {
        ui.label(RichText::new("Review notes").font(theme::bold(18.0)));
        widgets::hint(ui, "Each review becomes a folder: notes.md, notes.json, marked-up frames, and clips of marked sections.");
        ui.checkbox(&mut self.clips, "Cut clips of marked sections");
        ui.checkbox(&mut self.zip, "Also save each as a .zip");
        ui.add_space(4.0);
        let rv: Vec<_> = st.p().reviews.iter().filter(|r| !r.notes.is_empty()).cloned().collect();
        if rv.is_empty() {
            widgets::hint(ui, "No review notes yet. Mark moments on the Review tab.");
        }
        for r in &rv {
            let c = |v: &str| r.notes.iter().filter(|n| n.verdict == v).count();
            let src = Path::new(&r.source.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            widgets::list_row(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width() - 170.0);
                        ui.add(egui::Label::new(RichText::new(if r.title.is_empty() { "Review" } else { &r.title }).strong()).truncate());
                        ui.add(egui::Label::new(RichText::new(format!("{} note{} · {} fix · {} consider · {} keep · {}", r.notes.len(), if r.notes.len() == 1 { "" } else { "s" }, c("fix"), c("think"), c("keep"), src)).size(11.0).color(MU)).truncate());
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let busy = self.review_jobs.contains_key(&r.id);
                        if ui.add_enabled(!busy, egui::Button::new(RichText::new(if busy { "Exporting…" } else { "Export" }).strong()).fill(theme::AC).small()).clicked() {
                            match st.ff() {
                                Ok(ff) => {
                                    let (dir, p, rr, clips, zip) = (st.dir().to_path_buf(), st.p().clone(), r.clone(), self.clips, self.zip);
                                    self.review_jobs.insert(r.id.clone(), Task::spawn(&st.ctx, move || cr_review::export_review(&ff, &dir, &p, &rr, clips, zip)));
                                }
                                Err(e) => st.toast(e),
                            }
                        }
                        if widgets::small(ui, "Copy text").clicked() {
                            ui.ctx().copy_text(cr_review::notes_md(st.p(), r));
                            st.toast("Notes copied as text.");
                        }
                    });
                });
            });
        }
    }

    fn everything(&mut self, ui: &mut Ui, st: &mut Studio) {
        ui.label(RichText::new("Export everything").font(theme::bold(18.0)));
        widgets::hint(ui, "Writes every thumbnail, every review pack and a summary (with chapter ideas from your text titles) into the project's exports folder, then opens it.");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let busy = self.all.is_some();
            if ui.add_enabled(!busy, egui::Button::new(RichText::new("Export everything").strong()).fill(theme::AC)).clicked() {
                self.export_all(st);
            }
            if ui.button("Open exports folder").clicked() {
                let d = st.abs("exports");
                let _ = std::fs::create_dir_all(&d);
                open_path(&d.to_string_lossy());
            }
        });
        ui.add_space(10.0);
        widgets::bar(ui, self.all_state.0);
        if !self.all_state.1.is_empty() {
            let c = match self.all_state.2 {
                Some(true) => OK,
                Some(false) => DANGER,
                None => MU,
            };
            ui.label(RichText::new(&self.all_state.1).size(12.0).color(c));
        }
    }

    fn export_all(&mut self, st: &mut Studio) {
        let ff = match st.ff() {
            Ok(f) => f,
            Err(e) => {
                st.toast(e);
                return;
            }
        };
        st.save_now();
        let (dir, p, clips, zip, fmtx) = (st.dir().to_path_buf(), st.p().clone(), self.clips, self.zip, self.fmt.clone());
        let (tx, rx) = channel();
        let ctx = st.ctx.clone();
        self.all_state = (0.0, "Thumbnails…".into(), None);
        let task = Task::spawn(&st.ctx, move || {
            let rv: Vec<_> = p.reviews.iter().filter(|r| !r.notes.is_empty()).collect();
            let steps = 2 + rv.len();
            let mut k = 0;
            let mut tick = |m: String| {
                k += 1;
                let _ = tx.send((k as f32 / steps as f32, m));
                ctx.request_repaint();
            };
            let ids: Vec<String> = p.thumbs.iter().map(|d| d.id.clone()).collect();
            let th = write_thumbs(&ff, &dir, &p.thumbs, &ids, &fmtx)?;
            tick(format!("{} thumbnails written.", th.len()));
            for r in &rv {
                cr_review::export_review(&ff, &dir, &p, r, clips, zip)?;
                tick(format!("Review exported: {}", r.title));
            }
            let path = dir.join("exports").join(format!("{} summary.md", safe_name(&p.name)));
            std::fs::create_dir_all(dir.join("exports")).map_err(|e| e.to_string())?;
            std::fs::write(&path, summary(&p)).map_err(|e| e.to_string())?;
            tick("Summary written.".into());
            Ok(format!("Done: {} thumbnail{}, {} review pack{} and a summary in the exports folder.", th.len(), if th.len() == 1 { "" } else { "s" }, rv.len(), if rv.len() == 1 { "" } else { "s" }))
        });
        self.all = Some((rx, task));
    }
}

fn panel(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    // The background goes under pictures (thumbnail previews), so it is a buffer fill, not an egui fill.
    let r = egui::Frame::new().inner_margin(egui::Margin::same(16)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        body(ui);
    });
    gfx::fill(ui, r.response.rect, theme::P, 12.0);
    ui.painter().rect_stroke(r.response.rect, 12.0, egui::Stroke::new(1.0_f32, theme::LN), egui::StrokeKind::Inside);
}

fn write_thumbs(ff: &Info, dir: &Path, docs: &[cr_core::thumb::ThumbDoc], ids: &[String], fmtx: &str) -> Result<Vec<String>, String> {
    let mut out = vec![];
    let folder = dir.join("exports").join("thumbnails");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    for id in ids {
        let Some(d) = docs.iter().find(|d| &d.id == id) else { continue };
        let bytes = cr_thumbs::render_thumb(ff, dir, d, fmtx)?;
        let p: PathBuf = folder.join(format!("{}.{fmtx}", safe_name(&d.name)));
        std::fs::write(&p, bytes).map_err(|e| e.to_string())?;
        out.push(p.to_string_lossy().into_owned());
    }
    Ok(out)
}

/// The summary written by Export everything, as the old app wrote it.
pub fn summary(p: &Project) -> String {
    let now = now_ms();
    let ed = &p.edit;
    let r = p.renders.iter().max_by(|a, b| a.created.total_cmp(&b.created));
    let mut s = format!("# {}\n\nExported {} from Cutting Room.\n\n## Video\n\n", p.name, time_stamp(now));
    match r {
        Some(r) => {
            s += &format!("- Latest render: {}\n- Length: {} · {}×{} · {} fps\n- Rendered: {}", r.path, fmt(r.duration), r.w, r.h, cr_core::util::js_num(r.fps), time_stamp(r.created));
            if r.edit_hash.as_deref() != Some(p.edit_hash().as_str()) {
                s += "\n- Note: the edit has changed since this render.";
            }
            s += "\n\n";
        }
        None => s += "- Not rendered yet.\n\n",
    }
    let mut texts: Vec<_> = ed.texts.iter().filter(|t| !t.text.trim().is_empty()).collect();
    texts.sort_by(|a, b| a.start.total_cmp(&b.start));
    if !texts.is_empty() {
        s += "## Chapter ideas (from text titles)\n\nYouTube needs the first chapter at 0:00 and at least three chapters of 10 seconds or more.\n\n";
        if texts[0].start > 0.5 {
            s += "0:00 Intro\n";
        }
        for (i, t) in texts.iter().enumerate() {
            let at = if i == 0 && texts[0].start <= 0.5 { "0:00".to_string() } else { fmt_short(t.start) };
            let one = t.text.split('\n').map(str::trim).collect::<Vec<_>>().join(" ");
            s += &format!("{at} {one}\n");
        }
        s += "\n";
    }
    s += "## Thumbnails\n\n";
    if p.thumbs.is_empty() {
        s += "- None yet.";
    } else {
        s += &p
            .thumbs
            .iter()
            .map(|d| format!("- {}: exports/thumbnails/{}.jpg{}", d.name, safe_name(&d.name), if d.pv.title.is_empty() { String::new() } else { format!(" (title tried: “{}”)", d.pv.title) }))
            .collect::<Vec<_>>()
            .join("\n");
    }
    s += "\n\n## Reviews\n\n";
    let rv: Vec<String> = p
        .reviews
        .iter()
        .filter(|x| !x.notes.is_empty())
        .map(|x| {
            let c = |v: &str| x.notes.iter().filter(|n| n.verdict == v).count();
            let title = if x.title.is_empty() { "Review" } else { &x.title };
            let folder = if x.title.is_empty() { "review" } else { &x.title };
            format!("- {}: {} notes ({} fix, {} consider, {} keep). Folder: exports/reviews/{} {}/", title, x.notes.len(), c("fix"), c("think"), c("keep"), safe_name(folder), date_stamp(now))
        })
        .collect();
    s += &if rv.is_empty() { "- None yet.".to_string() } else { rv.join("\n") };
    s += "\n\n## Timeline\n\n| # | Starts | Length | Source | Source in → out |\n|---|---|---|---|---|\n";
    let mut t = 0.0;
    for (i, c) in ed.clips.iter().enumerate() {
        let m = p.media(&c.media_id);
        let d = c.out - c.in_;
        let src = if m.is_some_and(|m| m.kind == "image") { "picture".to_string() } else { format!("{} → {}", fmt(c.in_), fmt(c.out)) };
        s += &format!("| {} | {} | {} | {} | {} |\n", i + 1, fmt(t), fmt(d), m.map(|m| m.name.as_str()).unwrap_or("missing"), src);
        t += d;
    }
    if !ed.music.is_empty() {
        s += "\n**Music:** ";
        s += &ed
            .music
            .iter()
            .map(|x| format!("{} from {} at {}%", p.media(&x.media_id).map(|m| m.name.as_str()).unwrap_or("missing"), fmt(x.start), (x.volume * 100.0).round()))
            .collect::<Vec<_>>()
            .join("; ");
        s += "\n";
    }
    s
}
