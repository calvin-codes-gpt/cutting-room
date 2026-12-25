//! The media list: import, thumbnails, add to the timeline, drag onto it, relink, remove.

use super::Editor;
use cr_core::ffmpeg;
use cr_core::util::fmt_short;
use cr_ui::gfx;
use cr_ui::state::{dialog, show_in_folder, Event, Studio};
use cr_ui::theme::{self, DANGER, MU};
use cr_ui::widgets;
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Ui};

#[derive(Default)]
pub struct BinState {
    confirm_remove: Option<String>,
}

fn kind_label(k: &str) -> &'static str {
    match k {
        "audio" => "Audio",
        "image" => "Picture",
        _ => "Video",
    }
}

pub fn ui(ed: &mut Editor, ui: &mut Ui, st: &mut Studio) {
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.label(RichText::new("Media").font(theme::bold(13.0)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(10.0);
            if widgets::small(ui, "+ Import").on_hover_text("Import video, audio or pictures (Ctrl+I)").clicked() {
                let p = dialog::open_media("Import video, audio or pictures");
                if !p.is_empty() {
                    ed.import(st, p.into_iter().map(|p| p.to_string_lossy().into_owned()).collect());
                }
            }
        });
    });
    ui.add_space(6.0);
    if st.p().media.is_empty() {
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.add(egui::Label::new(RichText::new("Import footage, music and pictures, or drop files anywhere on the window.").color(MU).size(12.0)).wrap());
        });
        return;
    }
    let ids: Vec<String> = st.p().media.iter().map(|m| m.id.clone()).collect();
    let mut act: Option<(String, &'static str)> = None;
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for id in &ids {
            let Some(m) = st.p().media(id).cloned() else { continue };
            let th = if m.missing || m.kind == "audio" { None } else { ed.thumb(st, &m.id) };
            let w = ui.available_width() - 16.0;
            let (outer, resp) = ui.allocate_exact_size(vec2(w + 16.0, 92.0), Sense::click_and_drag());
            let card = Rect::from_min_size(outer.min + vec2(8.0, 2.0), vec2(w, 86.0));
            gfx::fill(ui, card, if resp.hovered() { theme::P3 } else { theme::P2 }, 8.0);
            let tb = Rect::from_min_size(card.min + vec2(8.0, 8.0), vec2(72.0, 44.0));
            gfx::fill(ui, tb, theme::FIELD, 5.0);
            if let Some(f) = &th {
                gfx::show_clipped(ui, gfx::fit(tb, f.w as f32, f.h as f32), tb, f);
            } else if m.kind == "audio" {
                ui.painter().text(tb.center(), Align2::CENTER_CENTER, "♪", FontId::proportional(20.0), MU);
            }
            let p = ui.painter_at(card);
            let tx = tb.right() + 9.0;
            p.text(pos2(tx, card.top() + 10.0), Align2::LEFT_TOP, &m.name, theme::semi(12.5), theme::INK);
            let mut meta = kind_label(&m.kind).to_string();
            if m.duration > 0.0 {
                meta += &format!(" · {}", fmt_short(m.duration));
            }
            if m.width > 0.0 {
                meta += &format!(" · {}×{}", m.width, m.height);
            }
            p.text(pos2(tx, card.top() + 29.0), Align2::LEFT_TOP, meta, FontId::proportional(11.0), MU);
            if m.missing {
                p.text(pos2(tx, card.top() + 44.0), Align2::LEFT_TOP, "Missing", theme::bold(11.0), DANGER);
            }
            let resp = resp.on_hover_text(&m.path);
            if resp.drag_started() && !m.missing {
                egui::DragAndDrop::set_payload(ui.ctx(), m.id.clone());
            }
            if resp.dragged() {
                if let Some(pp) = ui.ctx().pointer_latest_pos() {
                    ui.painter().text(pp + vec2(12.0, 4.0), Align2::LEFT_TOP, &m.name, theme::semi(12.0), theme::INK);
                }
            }
            let br = Rect::from_min_max(pos2(card.left() + 8.0, card.bottom() - 30.0), pos2(card.right() - 6.0, card.bottom() - 4.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(br).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if m.missing {
                    if widgets::small(ui, "Relink…").clicked() {
                        act = Some((m.id.clone(), "relink"));
                    }
                } else if m.kind == "audio" {
                    if widgets::small(ui, "Add as music").clicked() {
                        act = Some((m.id.clone(), "music"));
                    }
                } else {
                    if widgets::small(ui, "Add to end").clicked() {
                        act = Some((m.id.clone(), "end"));
                    }
                    if widgets::small(ui, "At playhead").clicked() {
                        act = Some((m.id.clone(), "ins"));
                    }
                }
                let used = st.p().edit.clips.iter().any(|c| c.media_id == m.id) || st.p().edit.music.iter().any(|x| x.media_id == m.id);
                ui.menu_button("…", |ui| {
                    ui.set_min_width(190.0);
                    if ui.button("Review this file").clicked() {
                        act = Some((m.id.clone(), "review"));
                    }
                    if m.kind != "audio" && ui.button("Add as music").clicked() {
                        act = Some((m.id.clone(), "music"));
                    }
                    if ui.button("Show in folder").clicked() {
                        act = Some((m.id.clone(), "show"));
                    }
                    if ui.button("Relink…").clicked() {
                        act = Some((m.id.clone(), "relink"));
                    }
                    if ui.button(if used { "Remove (used in timeline)" } else { "Remove from project" }).clicked() {
                        act = Some((m.id.clone(), if used { "ask_remove" } else { "remove" }));
                    }
                });
            });
        }
        ui.add_space(8.0);
    });

    if let Some((id, a)) = act {
        let t = ed.t;
        match a {
            "end" => {
                let n = st.p().edit.clips.len();
                ed.add_clip(st, &id, n);
            }
            "ins" => ed.insert_at_playhead(st, &id),
            "music" => ed.add_music(st, &id, t),
            "relink" => relink(ed, st, &id),
            "review" => {
                if let Some(m) = st.p().media(&id) {
                    let path = m.path.clone();
                    st.emit(Event::ReviewOpen { path, media_id: Some(id.clone()), render_id: None });
                }
            }
            "show" => {
                if let Some(m) = st.p().media(&id) {
                    show_in_folder(&m.path);
                }
            }
            "ask_remove" => ed.bin.confirm_remove = Some(id),
            "remove" => remove(ed, st, &id),
            _ => {}
        }
    }

    if let Some(id) = ed.bin.confirm_remove.clone() {
        let name = st.p().media(&id).map(|m| m.name.clone()).unwrap_or_default();
        let mut close = false;
        egui::Modal::new(egui::Id::new("binRemove")).show(ui.ctx(), |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new("Remove media?").font(theme::bold(15.0)));
            ui.add_space(6.0);
            ui.label(format!("{name} is used in the timeline. Remove it and its clips?"));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if widgets::danger(ui, "Remove").clicked() {
                    remove(ed, st, &id);
                    close = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            });
        });
        if close {
            ed.bin.confirm_remove = None;
        }
    }
}

fn remove(ed: &mut Editor, st: &mut Studio, id: &str) {
    let e = &mut st.pm().edit;
    e.clips.retain(|c| c.media_id != id);
    e.music.retain(|x| x.media_id != id);
    st.pm().media.retain(|m| m.id != id);
    ed.forget_thumb(id);
    if ed.sel.as_ref().is_some_and(|s| !ed.sel_exists_pub(st.p(), s)) {
        ed.sel = None;
    }
    ed.commit(st);
}

fn relink(ed: &mut Editor, st: &mut Studio, id: &str) {
    let name = st.p().media(id).map(|m| m.name.clone()).unwrap_or_default();
    let Some(p) = dialog::open_media(&format!("Find {name}")).into_iter().next() else { return };
    let probe = match st.ff() {
        Ok(i) => i.ffprobe.unwrap_or_default(),
        Err(e) => {
            st.toast(e);
            return;
        }
    };
    let i = ffmpeg::probe(&probe, &p.to_string_lossy());
    if i["ok"].as_bool() != Some(true) {
        st.toast("That file could not be read.");
        return;
    }
    if let Some(m) = st.pm().media_mut(id) {
        m.path = p.to_string_lossy().into_owned();
        m.name = i["name"].as_str().unwrap_or("").into();
        m.duration = i["duration"].as_f64().unwrap_or(0.0);
        m.width = i["width"].as_f64().unwrap_or(0.0);
        m.height = i["height"].as_f64().unwrap_or(0.0);
        m.fps = i["fps"].as_f64().unwrap_or(0.0);
        m.has_audio = i["hasAudio"].as_bool().unwrap_or(false);
        m.missing = false;
    }
    ed.forget_thumb(id);
    st.mark_dirty();
    ed.view.dirty();
    let _ = Color32::BLACK;
}
