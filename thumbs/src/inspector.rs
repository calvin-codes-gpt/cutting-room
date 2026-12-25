//! The Edit pane: background settings, or every setting of the selected layer.

use cr_core::text::TEXT_FONTS;
use cr_core::thumb::{Layer, ThumbDoc};
use cr_ui::widgets::{self, Change};
use egui::Ui;

/// Buttons in the pane that need the rest of the screen to act.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    AddBlock,
    AddPhoto,
    Cover,
    Fit,
    Ratio,
    Flip,
    Replace,
    Shadow(&'static str),
    CentreAcross,
    CentreDown,
    Front,
    Back,
    Duplicate,
    Lock,
    Delete,
}

#[derive(Default)]
pub struct Insp {
    pub ch: Change,
    pub act: Option<Act>,
}

const BLENDS: [(&str, &str); 6] = [("source-over", "Normal"), ("multiply", "Multiply"), ("screen", "Screen"), ("overlay", "Overlay"), ("lighten", "Lighten"), ("color-dodge", "Dodge")];

fn btn(ui: &mut Ui, out: &mut Insp, label: &str, act: Act) {
    if widgets::small(ui, label).clicked() {
        out.act = Some(act);
    }
}

pub fn background(ui: &mut Ui, doc: &mut ThumbDoc) -> Insp {
    let mut out = Insp::default();
    widgets::section(ui, "Background", |ui| {
        widgets::row(ui, "Fill", |ui| out.ch |= widgets::select(ui, "tm_bgmode", &mut doc.bg.mode, &[("solid", "Solid colour"), ("linear", "Gradient"), ("radial", "Radial glow")]));
        out.ch |= widgets::color(ui, "Colour", &mut doc.bg.c1);
        if doc.bg.mode != "solid" {
            out.ch |= widgets::color(ui, "Colour 2", &mut doc.bg.c2);
            if doc.bg.mode == "linear" {
                out.ch |= widgets::num(ui, "Angle", &mut doc.bg.angle, 0.0, 360.0, 1.0);
            }
        }
        ui.horizontal(|ui| {
            btn(ui, &mut out, "Add colour block", Act::AddBlock);
            btn(ui, &mut out, "Add photo", Act::AddPhoto);
        });
        widgets::hint(ui, "Click a layer to edit it. Drag a corner to resize, the yellow dot to turn it. Paste or drop pictures straight onto the canvas.");
    });
    out
}

pub fn layer(ui: &mut Ui, l: &mut Layer, focus_text: &mut bool) -> Insp {
    let mut out = Insp::default();
    let kind = l.kind.clone();
    if l.is_text() {
        widgets::section(ui, "Text", |ui| {
            let id = egui::Id::new("tm_text");
            let r = ui.add(egui::TextEdit::multiline(&mut l.text).id(id).desired_rows(3).desired_width(f32::INFINITY));
            if *focus_text {
                r.request_focus();
                *focus_text = false;
            }
            if r.changed() {
                out.ch.live = true;
            }
            if r.lost_focus() {
                out.ch.commit = true;
            }
            let fonts: Vec<(&str, &str)> = TEXT_FONTS.iter().map(|(n, _)| (*n, *n)).collect();
            widgets::row(ui, "Font", |ui| out.ch |= widgets::select(ui, "tm_font", &mut l.font, &fonts));
            out.ch |= widgets::num(ui, "Size", &mut l.size, 8.0, 600.0, 1.0);
            out.ch |= widgets::color(ui, "Colour", &mut l.color);
            ui.horizontal(|ui| {
                out.ch |= widgets::check(ui, &mut l.upper, "ALL CAPS");
                out.ch |= widgets::select(ui, "tm_align", &mut l.align, &[("left", "Left"), ("center", "Centre"), ("right", "Right")]);
            });
            out.ch |= widgets::num(ui, "Line height", &mut l.lh, 0.6, 2.0, 0.05);
            out.ch |= widgets::num(ui, "Spacing", &mut l.ls, -20.0, 60.0, 1.0);
            out.ch |= widgets::check(ui, &mut l.st.on, "Outline");
            if l.st.on {
                out.ch |= widgets::color(ui, "Colour", &mut l.st.c);
                out.ch |= widgets::num(ui, "Width", &mut l.st.w, 1.0, 60.0, 1.0);
            }
            out.ch |= widgets::check(ui, &mut l.box_.on, "Box behind text");
            if l.box_.on {
                out.ch |= widgets::color(ui, "Colour", &mut l.box_.c);
                out.ch |= widgets::num(ui, "Padding", &mut l.box_.pad, 0.0, 120.0, 1.0);
                out.ch |= widgets::num(ui, "Corners", &mut l.box_.r, 0.0, 100.0, 1.0);
            }
        });
    }
    if l.is_image() {
        widgets::section(ui, "Photo", |ui| {
            ui.horizontal_wrapped(|ui| {
                btn(ui, &mut out, "Fill canvas", Act::Cover);
                btn(ui, &mut out, "Fit inside", Act::Fit);
                btn(ui, &mut out, "Flip", Act::Flip);
                btn(ui, &mut out, "Replace", Act::Replace);
                btn(ui, &mut out, "Reset shape", Act::Ratio);
            });
            out.ch |= widgets::num(ui, "Brightness", &mut l.fx.b, 0.0, 200.0, 1.0);
            out.ch |= widgets::num(ui, "Contrast", &mut l.fx.c, 0.0, 200.0, 1.0);
            out.ch |= widgets::num(ui, "Saturation", &mut l.fx.s, 0.0, 300.0, 1.0);
            out.ch |= widgets::num(ui, "Blur", &mut l.fx.blur, 0.0, 40.0, 1.0);
            out.ch |= widgets::num(ui, "Corners", &mut l.r, 0.0, 360.0, 1.0);
            out.ch |= widgets::check(ui, &mut l.ol.on, "Outline (follows cut-out PNGs)");
            if l.ol.on {
                out.ch |= widgets::color(ui, "Colour", &mut l.ol.c);
                out.ch |= widgets::num(ui, "Width", &mut l.ol.w, 1.0, 60.0, 1.0);
            }
            widgets::hint(ui, "Corners keep the photo's shape. Hold Shift to stretch.");
        });
    }
    if l.is_shape() {
        widgets::section(ui, "Shape", |ui| {
            out.ch |= widgets::check(ui, &mut l.fill.on, "Filled");
            if l.fill.on {
                out.ch |= widgets::color(ui, "Fill", &mut l.fill.c);
            }
            out.ch |= widgets::check(ui, &mut l.st.on, "Outline");
            if l.st.on {
                out.ch |= widgets::color(ui, "Colour", &mut l.st.c);
                out.ch |= widgets::num(ui, "Width", &mut l.st.w, 1.0, 80.0, 1.0);
            }
            if kind == "rect" {
                out.ch |= widgets::num(ui, "Corners", &mut l.r, 0.0, 360.0, 1.0);
            }
            btn(ui, &mut out, "Fill canvas", Act::Cover);
        });
    }
    if kind == "line" {
        widgets::section(ui, "Line", |ui| {
            out.ch |= widgets::color(ui, "Colour", &mut l.st.c);
            out.ch |= widgets::num(ui, "Thickness", &mut l.st.w, 2.0, 80.0, 1.0);
            ui.horizontal(|ui| {
                out.ch |= widgets::check(ui, &mut l.head.a, "Arrow at start");
                out.ch |= widgets::check(ui, &mut l.head.b, "Arrow at end");
            });
        });
    }
    widgets::section(ui, "Shadow", |ui| {
        out.ch |= widgets::check(ui, &mut l.sh.on, "Shadow");
        if l.sh.on {
            ui.horizontal(|ui| {
                btn(ui, &mut out, "Soft", Act::Shadow("drop"));
                btn(ui, &mut out, "Hard", Act::Shadow("hard"));
                btn(ui, &mut out, "Glow", Act::Shadow("glow"));
            });
            out.ch |= widgets::color(ui, "Colour", &mut l.sh.c);
            out.ch |= widgets::num(ui, "Strength", &mut l.sh.a, 0.0, 1.0, 0.05);
            out.ch |= widgets::num(ui, "Blur", &mut l.sh.blur, 0.0, 120.0, 1.0);
            out.ch |= widgets::num(ui, "Across", &mut l.sh.x, -80.0, 80.0, 1.0);
            out.ch |= widgets::num(ui, "Down", &mut l.sh.y, -80.0, 80.0, 1.0);
        }
    });
    widgets::section(ui, "Layer", |ui| {
        out.ch |= widgets::num(ui, "Opacity", &mut l.opacity, 0.0, 1.0, 0.01);
        out.ch |= widgets::num(ui, "Turn", &mut l.rot, -180.0, 180.0, 1.0);
        widgets::row(ui, "Blend", |ui| out.ch |= widgets::select(ui, "tm_blend", &mut l.blend, &BLENDS));
        ui.horizontal_wrapped(|ui| {
            btn(ui, &mut out, "Centre across", Act::CentreAcross);
            btn(ui, &mut out, "Centre down", Act::CentreDown);
            btn(ui, &mut out, "To front", Act::Front);
            btn(ui, &mut out, "To back", Act::Back);
            btn(ui, &mut out, "Duplicate", Act::Duplicate);
            btn(ui, &mut out, if l.locked { "Unlock" } else { "Lock" }, Act::Lock);
            if widgets::danger(ui, "Delete").clicked() {
                out.act = Some(Act::Delete);
            }
        });
    });
    out
}
