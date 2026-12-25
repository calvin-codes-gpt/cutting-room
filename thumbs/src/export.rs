//! The Export dialog: JPG (kept under YouTube's 2 MB) or PNG, a preview, and where to save it.

use crate::{api, Env, Out, Thumbs};
use cr_core::thumb::ThumbDoc;
use cr_core::util::safe_name;
use cr_ui::gfx::Frame;
use cr_ui::state::{dialog, show_in_folder, Task};
use cr_ui::theme::{DANGER, MU, OK};
use cr_ui::widgets;
use egui::RichText;

struct Done {
    bytes: Vec<u8>,
    quality: f32,
    preview: Frame,
}

pub struct ExportDlg {
    fmt: String,
    doc_id: String,
    vertical: bool,
    task: Option<Task<Result<Done, String>>>,
    done: Option<Done>,
    tex: Option<egui::TextureHandle>,
    err: Option<String>,
    saved: Option<String>,
}

impl ExportDlg {
    pub fn new(doc: &ThumbDoc) -> Self {
        ExportDlg { fmt: "jpg".into(), doc_id: doc.id.clone(), vertical: doc.is_vertical(), task: None, done: None, tex: None, err: None, saved: None }
    }
    /// Makes the file (and its preview) on another thread.
    pub fn start(&mut self, ctx: &egui::Context, env: &Env, doc: &ThumbDoc) {
        self.done = None;
        self.tex = None;
        self.err = None;
        self.saved = None;
        let Some(ff) = env.ff.clone() else {
            self.err = Some("FFmpeg isn't ready. Try again in a moment, or set it up in Settings.".into());
            return;
        };
        let (dir, doc, fmt, pw) = (env.dir.clone(), doc.clone(), self.fmt.clone(), if self.vertical { 270 } else { 560 });
        self.task = Some(Task::spawn(ctx, move || {
            let e = api::render_export(&ff, &dir, &doc, &fmt)?;
            let preview = api::thumb_preview(&ff, &dir, &doc, pw)?;
            Ok(Done { bytes: e.bytes, quality: e.quality, preview })
        }));
    }
}

fn size_label(n: usize) -> String {
    let kb = n as f64 / 1024.0;
    if kb > 1024.0 {
        format!("{:.2} MB", kb / 1024.0)
    } else {
        format!("{} KB", kb.round())
    }
}

fn write(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, bytes).map_err(|e| e.to_string())
}

impl Thumbs {
    pub(crate) fn open_export(&mut self, ctx: &egui::Context, env: &Env, doc: &ThumbDoc) {
        let mut d = ExportDlg::new(doc);
        d.start(ctx, env, doc);
        self.export = Some(d);
    }

    pub(crate) fn export_ui(&mut self, ctx: &egui::Context, env: &Env, docs: &[ThumbDoc], out: &mut Out) {
        let Some(mut dlg) = self.export.take() else { return };
        let Some(doc) = docs.iter().find(|d| d.id == dlg.doc_id) else { return };
        if let Some(t) = &dlg.task {
            if let Some(r) = t.poll() {
                dlg.task = None;
                match r {
                    Ok(d) => {
                        let f = &d.preview;
                        let mut rgba = Vec::with_capacity(f.px.len() * 4);
                        for p in &f.px {
                            rgba.extend_from_slice(&[p[2], p[1], p[0], 255]);
                        }
                        let img = egui::ColorImage::from_rgba_unmultiplied([f.w as usize, f.h as usize], &rgba);
                        dlg.tex = Some(ctx.load_texture("tm_export", img, egui::TextureOptions::LINEAR));
                        dlg.done = Some(d);
                    }
                    Err(e) => dlg.err = Some(e),
                }
            }
        }
        let mut open = true;
        let mut restart = false;
        let name = safe_name(&doc.name);
        let mut save_to: Option<std::path::PathBuf> = None;
        let mut quick = false;
        cr_ui::widgets::dialog(ctx, "Export thumbnail", 560.0, &mut open, |ui| {
            ui.set_width(if dlg.vertical { 320.0 } else { 580.0 });
            ui.horizontal(|ui| {
                if widgets::chip(ui, "JPG (best for YouTube)", dlg.fmt == "jpg").clicked() && dlg.fmt != "jpg" {
                    dlg.fmt = "jpg".into();
                    restart = true;
                }
                if widgets::chip(ui, "PNG", dlg.fmt == "png").clicked() && dlg.fmt != "png" {
                    dlg.fmt = "png".into();
                    restart = true;
                }
            });
            widgets::hint(
                ui,
                if dlg.vertical {
                    "1080 × 1920 vertical cover, for Shorts, Reels and TikTok. JPG is kept under 2 MB."
                } else {
                    "1280 × 720. YouTube's limit is 2 MB; JPG quality is lowered only if needed to fit."
                },
            );
            if let Some(t) = &dlg.tex {
                let sz = t.size_vec2();
                ui.add(egui::Image::new((t.id(), sz)));
            } else if dlg.task.is_some() {
                ui.add_space(20.0);
            }
            if dlg.task.is_some() {
                ui.label(RichText::new("Making file…").color(MU));
            } else if let Some(e) = &dlg.err {
                ui.label(RichText::new(e).color(DANGER));
            } else if let Some(d) = &dlg.done {
                let over = d.bytes.len() > api::LIMIT;
                let q = if dlg.fmt == "jpg" { format!(" · quality {}%", (d.quality * 100.0).round()) } else { String::new() };
                let tail = if over { " · Over 2 MB: YouTube will refuse this. Use JPG." } else { " · Under the 2 MB limit." };
                ui.label(RichText::new(format!("{} · {}{}{}", dlg.fmt.to_uppercase(), size_label(d.bytes.len()), q, tail)).color(if over { DANGER } else { MU }));
            }
            if let Some(p) = &dlg.saved {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Saved {}", std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())).color(OK));
                    if widgets::small(ui, "Show").clicked() {
                        show_in_folder(p);
                    }
                });
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let ready = dlg.done.is_some();
                ui.add_enabled_ui(ready, |ui| {
                    if widgets::primary(ui, "Save…").clicked() {
                        let start = env.dir.join("exports").join("thumbnails").join(format!("{name}.{}", dlg.fmt));
                        save_to = dialog::save_file("Save thumbnail", &start, &dlg.fmt.to_uppercase(), &[dlg.fmt.as_str()]);
                    }
                    if ui.button("Save to project exports").clicked() {
                        quick = true;
                    }
                });
            });
        });
        if quick {
            save_to = Some(env.dir.join("exports").join("thumbnails").join(format!("{name}.{}", dlg.fmt)));
        }
        if let (Some(p), Some(d)) = (save_to, &dlg.done) {
            match write(&p, &d.bytes) {
                Ok(()) => {
                    out.toast(format!("Saved {}", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
                    dlg.saved = Some(p.to_string_lossy().into_owned());
                }
                Err(e) => out.toast(format!("Could not save: {e}")),
            }
        }
        if restart {
            dlg.start(ctx, env, doc);
        }
        if open {
            self.export = Some(dlg);
        }
    }
}
