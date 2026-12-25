//! The welcome screen: a new project, an existing one, recent projects, and FFmpeg's status.

use cr_ui::state::{dialog, Studio};
use cr_ui::theme::{self, MU};
use cr_ui::widgets;
use egui::{Key, RichText, Ui};

pub struct Welcome {
    name: String,
    parent: String,
}

impl Welcome {
    pub fn new(st: &Studio) -> Welcome {
        Welcome { name: String::new(), parent: st.settings.projects_dir().to_string_lossy().into_owned() }
    }

    /// Some(true) once a project is open; Some(false) when Escape asks to go back.
    pub fn ui(&mut self, ui: &mut Ui, st: &mut Studio) -> Option<bool> {
        let mut done = None;
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            done = Some(false);
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG)).show_inside(ui, |ui| {
            let w = ui.available_width().min(880.0);
            let side = (ui.available_width() - w) / 2.0;
            ui.add_space((ui.available_height() - 520.0).max(20.0) / 2.0);
            ui.horizontal(|ui| {
                ui.add_space(side);
                ui.vertical(|ui| {
                    ui.set_width(w);
                    ui.horizontal(|ui| {
                        cr_ui::widgets::logo(ui);
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Cutting Room").font(theme::bold(28.0)));
                            ui.label(RichText::new("Edit, review and package a YouTube video in one place. Everything stays on this computer.").color(MU));
                        });
                    });
                    ui.add_space(14.0);
                    ui.columns(2, |c| {
                        widgets::card(&mut c[0], |ui| {
                            ui.set_min_height(300.0);
                            ui.heading("New project");
                            ui.add_space(6.0);
                            widgets::row(ui, "Video name", |ui| {
                                let r = ui.add(egui::TextEdit::singleline(&mut self.name).hint_text("e.g. The Chip War, part 2").desired_width(f32::INFINITY));
                                if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                    self.create(st, &mut done);
                                }
                            });
                            widgets::row(ui, "Save in", |ui| {
                                ui.add(egui::Label::new(RichText::new(&self.parent).monospace().size(11.5)).truncate()).on_hover_text(&self.parent);
                            });
                            ui.horizontal(|ui| {
                                ui.add_space(94.0);
                                if ui.button("Change…").clicked() {
                                    if let Some(d) = dialog::pick_folder("Where should new projects go?", Some(std::path::Path::new(&self.parent))) {
                                        self.parent = d.to_string_lossy().into_owned();
                                        st.settings.set("projectsDir", self.parent.clone().into());
                                        let _ = st.settings.save();
                                    }
                                }
                            });
                            widgets::hint(ui, "A project is a folder: your edit, thumbnails, review notes and exports live inside it. Your footage stays where it is.");
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                if widgets::primary(ui, "Create project").clicked() {
                                    self.create(st, &mut done);
                                }
                                if ui.button("Open project…").clicked() {
                                    if let Some(d) = dialog::pick_folder("Open a Cutting Room project folder", Some(&st.settings.projects_dir())) {
                                        match st.open_project(&d) {
                                            Ok(()) => done = Some(true),
                                            Err(e) => st.toast(e),
                                        }
                                    }
                                }
                            });
                        });
                        widgets::card(&mut c[1], |ui| {
                            ui.set_min_height(300.0);
                            ui.heading("Recent");
                            ui.add_space(6.0);
                            let recent = st.settings.recent();
                            if recent.is_empty() {
                                widgets::hint(ui, "Projects you open show here.");
                            }
                            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                                for r in recent {
                                    let label = format!("{}\n{}", if r.name.is_empty() { "Untitled" } else { &r.name }, cr_core::util::time_stamp(r.at));
                                    let b = egui::Button::new(RichText::new(label)).min_size(egui::vec2(ui.available_width(), 44.0));
                                    if ui.add(b).on_hover_text(&r.dir).clicked() {
                                        if !std::path::Path::new(&r.dir).join("project.json").exists() {
                                            st.toast("That project folder has moved or been deleted.");
                                            st.settings.forget_recent(&r.dir);
                                            let _ = st.settings.save();
                                        } else {
                                            match st.open_project(std::path::Path::new(&r.dir)) {
                                                Ok(()) => done = Some(true),
                                                Err(e) => st.toast(e),
                                            }
                                        }
                                    }
                                }
                            });
                        });
                    });
                    ui.add_space(10.0);
                    let ff = st.ff_info().cloned();
                    ui.horizontal(|ui| match ff {
                        None => {
                            ui.label(RichText::new("Looking for FFmpeg…").color(MU).size(12.0));
                        }
                        Some(f) if f.ok => {
                            ui.label(RichText::new(format!("FFmpeg {} ready for rendering.", f.version.unwrap_or_default())).color(MU).size(12.0));
                        }
                        Some(_) => {
                            ui.label(RichText::new("FFmpeg was not found, so playback, rendering and clip cutting won't work. Install it (for example winget install Gyan.FFmpeg) or").color(theme::DANGER).size(12.0));
                            if widgets::small(ui, "locate ffmpeg.exe").clicked() {
                                if let Some(p) = dialog::open_file("Find ffmpeg.exe", "ffmpeg", &["exe"]) {
                                    st.settings.set("ffmpegPath", p.to_string_lossy().into_owned().into());
                                    let _ = st.settings.save();
                                    st.relocate_ffmpeg();
                                }
                            }
                        }
                    });
                });
            });
        });
        done
    }

    fn create(&mut self, st: &mut Studio, done: &mut Option<bool>) {
        let name = if self.name.trim().is_empty() { "Untitled video".to_string() } else { self.name.trim().to_string() };
        match st.create_project(&name, std::path::Path::new(&self.parent)) {
            Ok(()) => *done = Some(true),
            Err(e) => st.toast(format!("Could not create the project: {e}")),
        }
    }
}
