//! The inspector: project canvas when nothing is selected, else the selected clip, title or music.

use super::{Editor, Kind};
use cr_core::project::{layout, Clip, MusicItem, TextLayer};
use cr_core::text::TEXT_FONTS;
use cr_core::util::{fmt, nearest_tier, shape_of, size_for, size_ladder, SHAPES};
use cr_ui::state::{Event, Studio};
use cr_ui::theme::{self, MU};
use cr_ui::widgets::{self, Change};
use egui::{RichText, Ui};

pub fn ui(ed: &mut Editor, ui: &mut Ui, st: &mut Studio) {
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            match ed.sel.clone() {
                Some(s) if s.kind == Kind::Clip => {
                    if let Some(c) = st.p().edit.clips.iter().find(|c| c.id == s.id).cloned() {
                        clip(ed, ui, st, c);
                    }
                }
                Some(s) if s.kind == Kind::Text => {
                    if let Some(t) = st.p().edit.texts.iter().find(|t| t.id == s.id).cloned() {
                        text(ed, ui, st, t);
                    }
                }
                Some(s) => {
                    if let Some(m) = st.p().edit.music.iter().find(|t| t.id == s.id).cloned() {
                        music(ed, ui, st, m);
                    }
                }
                None => canvas(ed, ui, st),
            }
        });
    });
}

fn apply(ed: &mut Editor, st: &mut Studio, c: Change) {
    if c.live {
        st.mark_dirty();
        ed.view.dirty();
    }
    if c.commit {
        ed.commit(st);
    }
}

fn canvas(ed: &mut Editor, ui: &mut Ui, st: &mut Studio) {
    let mut es = st.p().edit.settings.clone();
    let shp = shape_of(es.w as f64, es.h as f64);
    let lad = size_ladder(shp);
    let std = lad.iter().any(|r| r.w == es.w && r.h == es.h);
    let mut changed_size = false;
    let mut c = Change::default();
    widgets::section(ui, "Project canvas", |ui| {
        widgets::row(ui, "Shape", |ui| {
            let mut to = shp.to_string();
            if widgets::select(ui, "eShape", &mut to, &SHAPES).commit {
                let (w, h) = size_for(&to, nearest_tier(es.w.min(es.h) as f64, &to));
                es.w = w;
                es.h = h;
                es.locked = true;
                if to == "v" && !es.frame_set {
                    es.frame = Some("blur".into());
                    st.toast("Vertical canvas. Landscape clips now sit on a blurred copy of themselves; change it under Other shapes or per clip.");
                }
                changed_size = true;
                c.live = true;
                c.commit = true;
            }
        });
        widgets::row(ui, "Size", |ui| {
            let mut v = format!("{}x{}", es.w, es.h);
            let mut opts: Vec<(String, String)> = lad.iter().map(|r| (format!("{}x{}", r.w, r.h), r.label.clone())).collect();
            if !std {
                opts.push((v.clone(), format!("{} × {} (from footage)", es.w, es.h)));
            }
            let o: Vec<(&str, &str)> = opts.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
            if widgets::select(ui, "eSize", &mut v, &o).commit {
                let mut it = v.split('x').map(|s| s.parse::<u32>().unwrap_or(0));
                es.w = it.next().unwrap_or(1920);
                es.h = it.next().unwrap_or(1080);
                es.locked = true;
                changed_size = true;
                c.live = true;
                c.commit = true;
            }
        });
        widgets::row(ui, "Frame rate", |ui| {
            let mut v = cr_core::util::js_num(es.fps);
            if widgets::select(ui, "eFps", &mut v, &[("24", "24"), ("25", "25"), ("30", "30"), ("50", "50"), ("60", "60")]).commit {
                es.fps = v.parse().unwrap_or(30.0);
                es.locked = true;
                c.live = true;
                c.commit = true;
            }
        });
        widgets::row(ui, "Other shapes", |ui| {
            let mut v = es.frame.clone().unwrap_or_else(|| "fit".into());
            if widgets::select(ui, "eFrame", &mut v, &[("fit", "Fit, black bars"), ("blur", "Fit on a blurred copy"), ("fill", "Fill (crop the edges)")]).commit {
                es.frame = Some(v);
                es.frame_set = true;
                c.live = true;
                c.commit = true;
            }
        });
        widgets::hint(ui, "How footage of a different shape sits in the frame; each clip can override it. For Shorts, pick Vertical: landscape footage then sits on a blurred copy of itself, or fill and drag it on the preview to choose the crop.");
    });
    widgets::section(ui, "Keys", |ui| {
        widgets::hint(ui, "Space play · S split · T text · Del delete · Ctrl+D duplicate · ← → one frame (Shift: 1 s) · Home / End · Ctrl+Z undo · Ctrl+wheel zoom");
    });
    widgets::section(ui, "Workflow", |ui| {
        widgets::hint(ui, "1. Import and arrange clips. 2. Render. 3. Review the render on the Review tab; its notes show as markers under the timeline. 4. Fix, re-render. 5. Make the thumbnail and export everything.");
    });
    if c.any() {
        st.pm().edit.settings = es;
        apply(ed, st, c);
        if changed_size {
            st.emit(Event::CanvasChanged);
        }
    }
}

fn buttons(ed: &mut Editor, ui: &mut Ui, st: &mut Studio, list: &[(&str, &str)]) {
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for (a, l) in list {
            let r = if *a == "del" { widgets::danger(ui, l) } else { ui.button(*l) };
            if r.clicked() {
                match *a {
                    "split" => ed.split(st),
                    "dup" => ed.dup_sel(st),
                    "del" => ed.delete_sel(st),
                    "review" => {
                        if let Some(super::Sel { id, .. }) = &ed.sel {
                            if let Some(c) = st.p().edit.clips.iter().find(|c| &c.id == id) {
                                if let Some(m) = st.p().media(&c.media_id) {
                                    let (path, mid) = (m.path.clone(), m.id.clone());
                                    st.emit(Event::ReviewOpen { path, media_id: Some(mid), render_id: None });
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    });
}

fn clip(ed: &mut Editor, ui: &mut Ui, st: &mut Studio, mut x: Clip) {
    let m = st.p().media(&x.media_id).cloned();
    let (name, kind, mdur, has_audio) = m.as_ref().map(|m| (m.name.clone(), m.kind.clone(), m.duration, m.has_audio)).unwrap_or(("Missing".into(), "video".into(), 0.0, false));
    let o = layout(&st.p().edit.clips).into_iter().find(|o| st.p().edit.clips[o.index].id == x.id);
    let proj_frame = st.p().edit.settings.frame.clone().unwrap_or_else(|| "fit".into());
    let mut c = Change::default();
    widgets::section(ui, if kind == "image" { "Picture clip" } else { "Clip" }, |ui| {
        ui.add(egui::Label::new(RichText::new(&name).font(theme::semi(13.0))).truncate());
        if let Some(o) = o {
            ui.label(RichText::new(format!("On timeline {} → {}", fmt(o.start), fmt(o.end))).size(11.5).color(MU));
        }
        ui.add_space(4.0);
        if kind == "image" {
            c |= widgets::number(ui, "Length (s)", &mut x.out, 0.2, 3600.0, 0.1);
        } else {
            c |= widgets::number(ui, "Source in", &mut x.in_, 0.0, mdur.max(0.1), 0.01);
            c |= widgets::number(ui, "Source out", &mut x.out, 0.0, mdur.max(0.1), 0.01);
        }
        if kind == "video" && has_audio {
            c |= widgets::num(ui, "Volume", &mut x.volume, 0.0, 2.0, 0.05);
            c |= widgets::check(ui, &mut x.mute, "Mute this clip");
        } else if kind == "video" {
            widgets::hint(ui, "This file has no sound.");
        }
        c |= widgets::num(ui, "Fade in", &mut x.fade_in, 0.0, 5.0, 0.1);
        c |= widgets::num(ui, "Fade out", &mut x.fade_out, 0.0, 5.0, 0.1);
        let def = format!("Project default ({})", match proj_frame.as_str() {
            "blur" => "blurred copy",
            "fill" => "fill",
            _ => "fit",
        });
        widgets::row(ui, "Framing", |ui| {
            let mut v = x.frame.clone().unwrap_or_default();
            if widgets::select(ui, "cFrame", &mut v, &[("", def.as_str()), ("fit", "Fit, black bars"), ("blur", "Fit on a blurred copy"), ("fill", "Fill (crop the edges)")]).commit {
                x.frame = if v.is_empty() { None } else { Some(v) };
                if x.frame.as_deref() == Some("fill") {
                    x.pan_x.get_or_insert(0.5);
                    x.pan_y.get_or_insert(0.5);
                }
                c.live = true;
                c.commit = true;
            }
        });
        if x.frame.as_deref().unwrap_or(&proj_frame) == "fill" {
            let mut px = x.pan_x.unwrap_or(0.5);
            let mut py = x.pan_y.unwrap_or(0.5);
            let cc = widgets::num(ui, "Crop across", &mut px, 0.0, 1.0, 0.01) | widgets::num(ui, "Crop down", &mut py, 0.0, 1.0, 0.01);
            if cc.any() {
                x.pan_x = Some(px);
                x.pan_y = Some(py);
            }
            c |= cc;
            widgets::hint(ui, "Or drag the picture on the preview.");
        }
        buttons(ed, ui, st, &[("split", "Split at playhead"), ("dup", "Duplicate"), ("review", "Review source"), ("del", "Delete")]);
        widgets::hint(ui, "Fades go to and from black. Preview volume stops at 100%; the render uses the full value.");
    });
    if c.any() {
        if kind == "image" {
            x.in_ = 0.0;
            x.out = x.out.max(0.2);
        } else {
            let md = if mdur > 0.0 { mdur } else { x.out };
            x.in_ = x.in_.clamp(0.0, (md - 0.1).max(0.0));
            x.out = x.out.clamp(x.in_ + 0.1, md.max(x.in_ + 0.1));
        }
        if let Some(t) = st.pm().edit.clips.iter_mut().find(|t| t.id == x.id) {
            *t = x;
        }
        apply(ed, st, c);
    }
}

fn text(ed: &mut Editor, ui: &mut Ui, st: &mut Studio, mut x: TextLayer) {
    let mut c = Change::default();
    widgets::section(ui, "Text", |ui| {
        let r = ui.add(egui::TextEdit::multiline(&mut x.text).desired_rows(3).desired_width(f32::INFINITY));
        if std::mem::take(&mut ed.focus_text) {
            r.request_focus();
            if let Some(mut s) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                s.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(x.text.chars().count()))));
                s.store(ui.ctx(), r.id);
            }
        }
        if r.changed() {
            c.live = true;
        }
        if r.lost_focus() {
            c.commit = true;
        }
        let fonts: Vec<(&str, &str)> = TEXT_FONTS.iter().map(|(f, _)| (*f, *f)).collect();
        widgets::row(ui, "Font", |ui| c |= widgets::select(ui, "tFont", &mut x.font, &fonts));
        c |= widgets::num(ui, "Size", &mut x.size, 20.0, 400.0, 1.0);
        c |= widgets::color(ui, "Colour", &mut x.color);
        ui.horizontal(|ui| {
            c |= widgets::check(ui, &mut x.upper, "ALL CAPS");
            c |= widgets::select(ui, "tAlign", &mut x.align, &[("left", "Left"), ("center", "Centre"), ("right", "Right")]);
        });
        c |= widgets::num(ui, "Across", &mut x.x, 0.0, 1.0, 0.005);
        c |= widgets::num(ui, "Down", &mut x.y, 0.0, 1.0, 0.005);
        ui.horizontal(|ui| {
            for (l, y) in [("Top", 0.12), ("Middle", 0.5), ("Lower third", 0.82)] {
                if ui.button(l).clicked() {
                    x.y = y;
                    x.x = 0.5;
                    x.align = "center".into();
                    c.live = true;
                    c.commit = true;
                }
            }
        });
        c |= widgets::check(ui, &mut x.st.on, "Outline");
        if x.st.on {
            c |= widgets::color(ui, "Colour", &mut x.st.c);
            c |= widgets::num(ui, "Width", &mut x.st.w, 1.0, 30.0, 1.0);
        }
        c |= widgets::check(ui, &mut x.box_.on, "Box behind");
        if x.box_.on {
            c |= widgets::color(ui, "Colour", &mut x.box_.c);
            c |= widgets::num(ui, "Opacity", &mut x.box_.a, 0.0, 1.0, 0.05);
            c |= widgets::num(ui, "Padding", &mut x.box_.pad, 0.0, 80.0, 1.0);
        }
        c |= widgets::check(ui, &mut x.sh.on, "Drop shadow");
        widgets::hint(ui, "Drag the text on the preview to place it.");
    });
    widgets::section(ui, "Timing", |ui| {
        let ct = widgets::number(ui, "Start", &mut x.start, 0.0, 36000.0, 0.05) | widgets::number(ui, "End", &mut x.end, 0.0, 36000.0, 0.05);
        if ct.any() {
            x.start = x.start.max(0.0);
            x.end = x.end.max(x.start + 0.1);
        }
        c |= ct;
        c |= widgets::num(ui, "Fade in", &mut x.fade_in, 0.0, 3.0, 0.05);
        c |= widgets::num(ui, "Fade out", &mut x.fade_out, 0.0, 3.0, 0.05);
        buttons(ed, ui, st, &[("dup", "Duplicate"), ("del", "Delete")]);
    });
    if c.any() {
        if let Some(t) = st.pm().edit.texts.iter_mut().find(|t| t.id == x.id) {
            *t = x;
        }
        apply(ed, st, c);
    }
}

fn music(ed: &mut Editor, ui: &mut Ui, st: &mut Studio, mut x: MusicItem) {
    let m = st.p().media(&x.media_id).cloned();
    let (name, mdur) = m.map(|m| (m.name, m.duration)).unwrap_or(("Missing".into(), 0.0));
    let mut c = Change::default();
    widgets::section(ui, "Music", |ui| {
        ui.add(egui::Label::new(RichText::new(&name).font(theme::semi(13.0))).truncate());
        ui.add_space(4.0);
        c |= widgets::number(ui, "Starts at", &mut x.start, 0.0, 36000.0, 0.05);
        c |= widgets::number(ui, "Song in", &mut x.in_, 0.0, mdur.max(0.1), 0.05);
        c |= widgets::number(ui, "Song out", &mut x.out, 0.0, mdur.max(0.1), 0.05);
        c |= widgets::num(ui, "Volume", &mut x.volume, 0.0, 1.5, 0.01);
        c |= widgets::num(ui, "Fade in", &mut x.fade_in, 0.0, 10.0, 0.1);
        c |= widgets::num(ui, "Fade out", &mut x.fade_out, 0.0, 10.0, 0.1);
        buttons(ed, ui, st, &[("dup", "Loop again after"), ("del", "Delete")]);
        widgets::hint(ui, "Music is mixed under the clip sound. 30–40% usually sits well under speech.");
    });
    if c.any() {
        let md = if mdur > 0.0 { mdur } else { x.out };
        x.start = x.start.max(0.0);
        x.in_ = x.in_.clamp(0.0, (md - 0.1).max(0.0));
        x.out = x.out.clamp(x.in_ + 0.1, md.max(x.in_ + 0.1));
        if let Some(t) = st.pm().edit.music.iter_mut().find(|t| t.id == x.id) {
            *t = x;
        }
        apply(ed, st, c);
    }
}
