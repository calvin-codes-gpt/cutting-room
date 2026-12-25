//! Settings: where FFmpeg is, your channels (for thumbnail previews), review tags.

use cr_ui::state::{dialog, Studio};
use cr_ui::theme::MU;
use cr_ui::widgets;
use cr_core::settings::Channel;
use egui::RichText;

#[derive(Default)]
pub struct SettingsDialog {
    open: bool,
    channels: Vec<Channel>,
    tags: String,
}

impl SettingsDialog {
    pub fn open(&mut self, st: &mut Studio) {
        self.open = true;
        self.channels = st.settings.channels();
        self.tags = st.settings.tags().join(", ");
    }

    pub fn ui(&mut self, ctx: &egui::Context, st: &mut Studio) {
        if !self.open {
            return;
        }
        let mut open = true;
        let mut save = false;
        cr_ui::widgets::dialog(ctx, "Settings", 560.0, &mut open, |ui| {
            ui.set_width(540.0);
            widgets::section(ui, "FFmpeg", |ui| {
                match st.ff_info().cloned() {
                    Some(f) if f.ok => {
                        ui.label(format!("Using FFmpeg {}", f.version.unwrap_or_default()));
                        ui.label(RichText::new(f.ffmpeg.unwrap_or_default()).monospace().size(11.0).color(MU));
                    }
                    Some(_) => {
                        ui.label(RichText::new("FFmpeg not found. Playback, rendering and clip cutting need it.").color(cr_ui::theme::DANGER));
                    }
                    None => {
                        ui.label("Looking for FFmpeg…");
                    }
                }
                ui.horizontal(|ui| {
                    if ui.button("Choose ffmpeg.exe…").clicked() {
                        if let Some(p) = dialog::open_file("Find ffmpeg.exe", "ffmpeg", &["exe"]) {
                            st.settings.set("ffmpegPath", p.to_string_lossy().into_owned().into());
                            let _ = st.settings.save();
                            st.relocate_ffmpeg();
                        }
                    }
                    if ui.button("Find automatically").clicked() {
                        st.settings.set("ffmpegPath", serde_json::Value::Null);
                        let _ = st.settings.save();
                        st.relocate_ffmpeg();
                    }
                });
            });
            widgets::section(ui, "Your channels (for thumbnail previews)", |ui| {
                let mut del = None;
                for (i, c) in self.channels.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut c.name).desired_width(200.0));
                        ui.label(RichText::new("Avatar").color(MU).size(12.0));
                        let mut bg = cr_ui::theme::hex(&c.bg);
                        if ui.color_edit_button_srgba(&mut bg).changed() {
                            c.bg = cr_ui::theme::to_hex(bg);
                        }
                        ui.label(RichText::new("Letter").color(MU).size(12.0));
                        let mut fg = cr_ui::theme::hex(&c.fg);
                        if ui.color_edit_button_srgba(&mut fg).changed() {
                            c.fg = cr_ui::theme::to_hex(fg);
                        }
                        if ui.button("×").on_hover_text("Remove").clicked() {
                            del = Some(i);
                        }
                    });
                }
                if let Some(i) = del {
                    self.channels.remove(i);
                }
                if widgets::small(ui, "Add channel").clicked() {
                    self.channels.push(Channel { name: "My channel".into(), bg: "#ff3b3b".into(), fg: "#ffffff".into() });
                }
            });
            widgets::section(ui, "Review tags", |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.tags).hint_text("Sync, Text, Motion…").desired_width(f32::INFINITY));
                widgets::hint(ui, "Comma separated. These show as tag chips when you write a review note.");
            });
            ui.add_space(10.0);
            if widgets::primary(ui, "Save settings").clicked() {
                save = true;
            }
        });
        if save {
            let tags: Vec<String> = self.tags.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            let chans: Vec<Channel> = self.channels.iter().filter(|c| !c.name.trim().is_empty()).cloned().collect();
            st.settings.set_channels(&chans);
            if tags.is_empty() {
                st.settings.map.remove("tags");
            } else {
                st.settings.set_tags(&tags);
            }
            match st.settings.save() {
                Ok(()) => st.toast("Settings saved."),
                Err(e) => st.toast(format!("Could not save settings: {e}")),
            }
            open = false;
        }
        self.open = open;
    }
}
