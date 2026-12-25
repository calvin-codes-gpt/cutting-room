//! The timeline: ruler, video, text, music and review-note lanes; seek and scrub, select, move, trim,
//! reorder clips, drop media from the list, zoom (Ctrl+wheel, slider, Fit) and snapping.

use super::{markers, Editor, Kind, Sel};
use cr_core::project::{layout, Clip, MusicItem, TextLayer};
use cr_core::util::{fmt, fmt_short};
use cr_ui::gfx;
use cr_ui::state::Studio;
use cr_ui::theme::{self, MU};
use cr_ui::widgets;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, FontId, Rect, RichText, Sense, Stroke, Ui};

const RULER: f32 = 25.0;
const LANES: [(&str, f32); 4] = [("Video", 63.0), ("Text", 35.0), ("Music", 39.0), ("Notes", 23.0)];
const HEADS: f32 = 64.0;

#[derive(Default)]
pub struct TlState {
    scroll: f32,
    drag: Option<Drag>,
    scrub: bool,
    width: f32,
}

#[derive(Clone)]
enum Orig {
    Clip(Clip),
    Text(TextLayer),
    Music(MusicItem),
}
struct Drag {
    kind: Kind,
    id: String,
    side: Option<char>,
    x0: f32,
    orig: Orig,
    moved: bool,
    idx: Option<usize>,
}

fn snap(ed: &Editor, p: &cr_core::project::Project, t: f64, ignore: &str) -> f64 {
    let mut pts = vec![0.0, ed.t];
    for o in layout(&p.edit.clips) {
        pts.push(o.start);
        pts.push(o.end);
    }
    for x in p.edit.texts.iter().filter(|x| x.id != ignore) {
        pts.push(x.start);
        pts.push(x.end);
    }
    for x in p.edit.music.iter().filter(|x| x.id != ignore) {
        pts.push(x.start);
        pts.push(x.start + x.len());
    }
    let th = 8.0 / ed.pps;
    let (mut best, mut bd) = (t, th);
    for q in pts {
        let d = (q - t).abs();
        if d < bd {
            bd = d;
            best = q;
        }
    }
    best
}

fn fit_zoom(ed: &mut Editor, p: &cr_core::project::Project, w: f32) {
    let end = (p.timeline_end() * 1.04).max(10.0);
    ed.pps = ((w as f64 - 30.0) / end).clamp(4.0, 400.0);
}

pub fn ui(ed: &mut Editor, ui: &mut Ui, st: &mut Studio) {
    let full = ui.max_rect();
    gfx::fill(ui, full, theme::P, 0.0);

    // Toolbar.
    let bar = Rect::from_min_max(full.min + vec2(10.0, 6.0), pos2(full.max.x - 10.0, full.min.y + 38.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(bar).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if widgets::small(ui, "✂ Split  S").on_hover_text("Split clip at playhead (S)").clicked() {
            ed.split(st);
        }
        if widgets::small(ui, "🗑 Delete").on_hover_text("Delete selected (Del)").clicked() {
            ed.delete_sel(st);
        }
        if widgets::small(ui, "T Add text  T").on_hover_text("Add a title at the playhead (T)").clicked() {
            ed.add_text(st);
        }
        if ui.add_enabled(ed.can_undo(), egui::Button::new("Undo").small()).on_hover_text("Undo (Ctrl+Z)").clicked() {
            ed.undo(st);
        }
        if ui.add_enabled(ed.can_redo(), egui::Button::new("Redo").small()).on_hover_text("Redo (Ctrl+Shift+Z)").clicked() {
            ed.redo(st);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let mut z = ed.pps as f32;
            if ui.add(egui::Slider::new(&mut z, 4.0..=400.0).logarithmic(true).show_value(false)).on_hover_text("Zoom").changed() {
                let mid = (ed.tl.scroll + ed.tl.width / 2.0) as f64 / ed.pps;
                ed.fit = false;
                ed.pps = z as f64;
                ed.tl.scroll = (mid * ed.pps) as f32 - ed.tl.width / 2.0;
            }
            if widgets::small(ui, "Fit").clicked() {
                ed.fit = true;
            }
            let es = &st.p().edit.settings;
            ui.label(RichText::new(format!("{}×{} · {} fps · {}", es.w, es.h, cr_core::util::js_num(es.fps), fmt(st.p().total()))).size(12.0).color(MU));
        });
    });

    // Lane heads.
    let top = full.min.y + 44.0;
    let mut y = top + RULER;
    let p = ui.painter();
    for (name, h) in LANES {
        p.text(pos2(full.min.x + 12.0, y + h / 2.0), Align2::LEFT_CENTER, name, FontId::proportional(11.5), MU);
        y += h;
    }
    let area = Rect::from_min_max(pos2(full.min.x + HEADS, top), pos2(full.max.x - 8.0, y + 6.0));
    ed.tl.width = area.width();
    if ed.fit {
        fit_zoom(ed, st.p(), area.width());
    }
    let pps = ed.pps as f32;
    let end = st.p().timeline_end();
    let content_w = area.width().max(((end + 8.0) as f32) * pps);
    ed.tl.scroll = ed.tl.scroll.clamp(0.0, (content_w - area.width()).max(0.0));

    // Ctrl+wheel zooms round the pointer; the wheel scrolls sideways.
    let resp = ui.interact(area, ui.id().with("tlArea"), Sense::click_and_drag());
    if resp.hovered() {
        let (scroll, zoom, pos) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
        if zoom != 1.0 {
            if let Some(pp) = pos {
                let t = ((pp.x - area.left() + ed.tl.scroll) / pps) as f64;
                ed.fit = false;
                ed.pps = (ed.pps * zoom as f64).clamp(4.0, 400.0);
                ed.tl.scroll = (t * ed.pps) as f32 - (pp.x - area.left());
            }
        } else if scroll.x != 0.0 || scroll.y != 0.0 {
            ed.tl.scroll = (ed.tl.scroll - if scroll.x != 0.0 { scroll.x } else { scroll.y }).max(0.0);
        }
    }
    if ed.playing || std::mem::take(&mut ed.scroll_to_t) {
        let x = ed.t as f32 * pps;
        if x > ed.tl.scroll + area.width() - 40.0 || x < ed.tl.scroll {
            ed.tl.scroll = (x - 60.0).max(0.0);
        }
    }
    let pps = ed.pps as f32;
    let scroll = ed.tl.scroll;
    let x_of = move |t: f64| area.left() + t as f32 * pps - scroll;
    let t_of = move |x: f32| (((x - area.left() + scroll) / pps) as f64).max(0.0);
    let painter = ui.painter_at(area);

    // Ruler.
    let steps = [0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0];
    let major = steps.iter().copied().find(|s| s * pps as f64 >= 70.0).unwrap_or(600.0);
    let minor = steps.iter().rev().copied().find(|s| *s < major && s * pps as f64 >= 12.0);
    let t0 = t_of(area.left());
    let t1 = t_of(area.right());
    if let Some(mn) = minor {
        let mut t = (t0 / mn).floor() * mn;
        while t <= t1 {
            painter.vline(x_of(t), top + RULER - 5.0..=top + RULER, Stroke::new(1.0_f32, theme::LN));
            t += mn;
        }
    }
    let mut t = (t0 / major).floor() * major;
    while t <= t1 {
        let x = x_of(t);
        painter.vline(x, top + 4.0..=top + RULER, Stroke::new(1.0_f32, theme::LN2));
        painter.text(pos2(x + 4.0, top + 4.0), Align2::LEFT_TOP, fmt_short(t), FontId::monospace(10.0), theme::DIM);
        t += major;
    }
    painter.hline(area.x_range(), top + RULER, Stroke::new(1.0_f32, theme::LN));

    // Lanes.
    let lane_rect = |i: usize| {
        let y0 = top + RULER + LANES[..i].iter().map(|l| l.1).sum::<f32>();
        Rect::from_min_max(pos2(area.left(), y0 + 3.0), pos2(area.right(), y0 + LANES[i].1 - 3.0))
    };
    let sel_id = ed.sel.as_ref().map(|s| s.id.clone()).unwrap_or_default();
    let mut items: Vec<(Kind, String, Rect)> = vec![];
    let fade_marks = |painter: &egui::Painter, r: Rect, fi: f64, fo: f64, dur: f64| {
        let c = Color32::from_black_alpha(110);
        if fi > 0.0 {
            let w = (fi.min(dur) as f32) * pps;
            painter.add(egui::Shape::convex_polygon(vec![r.left_top(), pos2(r.left() + w, r.top()), r.left_bottom()], c, Stroke::NONE));
        }
        if fo > 0.0 {
            let w = (fo.min(dur) as f32) * pps;
            painter.add(egui::Shape::convex_polygon(vec![pos2(r.right() - w, r.top()), r.right_top(), r.right_bottom()], c, Stroke::NONE));
        }
    };
    let item_box = |painter: &egui::Painter, r: Rect, fill: Color32, sel: bool, label: &str, picture: bool| {
        if !picture {
            painter.rect_filled(r, 5.0, fill);
        }
        let lr = Rect::from_min_size(r.min + vec2(6.0, 3.0), vec2((r.width() - 10.0).max(0.0), 16.0));
        if lr.width() > 12.0 {
            let g = painter.layout_no_wrap(label.to_string(), FontId::proportional(11.0), Color32::WHITE);
            let pl = painter.with_clip_rect(lr.intersect(painter.clip_rect()));
            if picture {
                pl.rect_filled(Rect::from_min_size(lr.min - vec2(3.0, 1.0), vec2((g.size().x + 6.0).min(lr.width() + 4.0), 16.0)), 3.0, Color32::from_black_alpha(150));
            }
            pl.galley(lr.min, g, Color32::WHITE);
        }
        painter.rect_stroke(r, 5.0, if sel { Stroke::new(2.0_f32, theme::MARK) } else { Stroke::new(1.0_f32, Color32::from_white_alpha(28)) }, egui::StrokeKind::Inside);
    };

    // Video lane (with a picture of each clip's footage).
    let lr = lane_rect(0);
    let plan = layout(&st.p().edit.clips);
    for o in &plan {
        let c = st.p().edit.clips[o.index].clone();
        let r = Rect::from_min_max(pos2(x_of(o.start), lr.top()), pos2(x_of(o.start) + ((o.dur as f32) * pps).max(3.0), lr.bottom()));
        if r.right() < area.left() || r.left() > area.right() {
            items.push((Kind::Clip, c.id.clone(), r));
            continue;
        }
        let m = st.p().media(&c.media_id).cloned();
        let th = m.as_ref().filter(|m| !m.missing).and_then(|m| ed.thumb(st, &m.id));
        let fill = if m.as_ref().is_some_and(|m| m.kind == "image") { Color32::from_rgb(0x4a, 0x3f, 0x8f) } else { theme::CLIP };
        let vis = r.intersect(area);
        if let Some(f) = &th {
            gfx::fill(ui, vis, fill, 0.0);
            // Repeat the picture along the clip.
            let tw = (f.w as f32 / f.h as f32) * r.height();
            let mut x = r.left();
            while x < r.right() {
                let tr = Rect::from_min_size(pos2(x, r.top()), vec2(tw, r.height()));
                if tr.right() > area.left() && tr.left() < area.right() {
                    let px = gfx::px_size(ui.ctx(), tr);
                    let small = scaled_cache(ed, &c.media_id, f, px);
                    gfx::show_clipped(ui, tr, vis, &small);
                }
                x += tw;
            }
        }
        let name = m.as_ref().map(|m| m.name.clone()).unwrap_or_else(|| "Missing media".into());
        let label = format!("{}{}", if c.mute { "🔇 " } else { "" }, name);
        fade_marks(&painter, r, c.fade_in, c.fade_out, o.dur);
        item_box(&painter, r, fill, sel_id == c.id, &label, th.is_some());
        items.push((Kind::Clip, c.id.clone(), r));
    }
    if plan.is_empty() {
        painter.text(lr.left_center() + vec2(14.0, 0.0), Align2::LEFT_CENTER, "Add media from the left, or drag it here.", FontId::proportional(12.0), MU);
    }
    // Text lane.
    let lr = lane_rect(1);
    for t in &st.p().edit.texts {
        let r = Rect::from_min_max(pos2(x_of(t.start), lr.top()), pos2(x_of(t.start) + (((t.end - t.start) as f32) * pps).max(3.0), lr.bottom()));
        item_box(&painter, r, theme::TEXT, sel_id == t.id, &t.text.replace('\n', " "), false);
        items.push((Kind::Text, t.id.clone(), r));
    }
    // Music lane.
    let lr = lane_rect(2);
    for x in &st.p().edit.music {
        let d = x.len();
        let r = Rect::from_min_max(pos2(x_of(x.start), lr.top()), pos2(x_of(x.start) + ((d as f32) * pps).max(3.0), lr.bottom()));
        let name = st.p().media(&x.media_id).map(|m| m.name.clone()).unwrap_or_else(|| "Missing".into());
        fade_marks(&painter, r, x.fade_in, x.fade_out, d);
        item_box(&painter, r, theme::MUSIC, sel_id == x.id, &format!("♪ {} · {}%", name, (x.volume * 100.0).round()), false);
        items.push((Kind::Music, x.id.clone(), r));
    }
    // Review notes of the newest reviewed render.
    let lr = lane_rect(3);
    let mk = markers(st.p());
    let mut note_hits = vec![];
    for (start, verdict, text) in &mk.notes {
        let x = x_of(*start);
        let c = theme::verdict_color(verdict);
        let c = if mk.stale { c.gamma_multiply(0.45) } else { c };
        let r = Rect::from_center_size(pos2(x, lr.center().y), vec2(10.0, 14.0));
        painter.add(egui::Shape::convex_polygon(vec![pos2(x - 5.0, r.top()), pos2(x + 5.0, r.top()), pos2(x + 5.0, r.bottom() - 4.0), pos2(x, r.bottom()), pos2(x - 5.0, r.bottom() - 4.0)], c, Stroke::NONE));
        note_hits.push((r, *start, format!("{}{} {}", if mk.stale { "(edit changed since this render) " } else { "" }, fmt(*start), text)));
    }

    // Pointer.
    let hover = resp.hover_pos();
    let handle_at = |p: egui::Pos2| -> Option<(Kind, String, Option<char>)> {
        for (k, id, r) in items.iter().rev() {
            if r.expand2(vec2(2.0, 0.0)).contains(p) {
                let side = if p.x < r.left() + 7.0 { Some('l') } else if p.x > r.right() - 7.0 { Some('r') } else { None };
                return Some((*k, id.clone(), side));
            }
        }
        None
    };
    if let Some(hp) = hover {
        if let Some((_, _, Some(_))) = handle_at(hp) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        } else if let Some((_, _, tip)) = note_hits.iter().find(|n| n.0.contains(hp)) {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            #[allow(deprecated)]
            egui::show_tooltip_at_pointer(ui.ctx(), ui.layer_id(), ui.id().with("noteTip"), |ui| {
                ui.label(tip);
            });
        }
    }
    let pressed = resp.drag_started() || resp.clicked();
    if pressed && ed.tl.drag.is_none() && !ed.tl.scrub {
        if let Some(pp) = cr_ui::widgets::pressed_at(&resp) {
            if let Some((_, t, _)) = note_hits.iter().find(|n| n.0.contains(pp)) {
                ed.seek(st, *t);
            } else if let Some((kind, id, side)) = handle_at(pp) {
                ed.select(kind, &id);
                let orig = match kind {
                    Kind::Clip => st.p().edit.clips.iter().find(|x| x.id == id).cloned().map(Orig::Clip),
                    Kind::Text => st.p().edit.texts.iter().find(|x| x.id == id).cloned().map(Orig::Text),
                    Kind::Music => st.p().edit.music.iter().find(|x| x.id == id).cloned().map(Orig::Music),
                };
                if let (Some(orig), true) = (orig, resp.drag_started()) {
                    ed.tl.drag = Some(Drag { kind, id, side, x0: pp.x, orig, moved: false, idx: None });
                }
            } else if pp.y > top + RULER || resp.drag_started() || resp.clicked() {
                ed.stop();
                ed.seek(st, t_of(pp.x));
                ed.sel = None;
                ed.tl.scrub = resp.drag_started();
            }
        }
    }
    if resp.dragged() {
        if let Some(pp) = resp.interact_pointer_pos() {
            if ed.tl.scrub {
                ed.seek(st, t_of(pp.x));
            } else if let Some(d) = ed.tl.drag.as_mut() {
                if d.moved || (pp.x - d.x0).abs() >= 3.0 {
                    d.moved = true;
                    let dx = ((pp.x - d.x0) / pps) as f64;
                    drag_move(ed, st, dx, t_of(pp.x));
                }
            }
        }
    }
    if resp.drag_stopped() {
        ed.tl.scrub = false;
        if let Some(d) = ed.tl.drag.take() {
            if let (Kind::Clip, None, Some(idx)) = (d.kind, d.side, d.idx) {
                let clips = &mut st.pm().edit.clips;
                if let Some(i) = clips.iter().position(|c| c.id == d.id) {
                    let c = clips.remove(i);
                    clips.insert(idx.min(clips.len()), c);
                }
            }
            if d.moved {
                ed.commit(st);
            }
        }
    }
    // Where a dragged clip, or media dragged from the list, will land.
    let mut ins_at: Option<f64> = None;
    if let Some(d) = &ed.tl.drag {
        if let (Kind::Clip, None, Some(idx)) = (d.kind, d.side, d.idx) {
            let others: Vec<f64> = st.p().edit.clips.iter().filter(|c| c.id != d.id).map(Clip::dur).collect();
            ins_at = Some(others[..idx.min(others.len())].iter().sum());
        }
    }
    let lane_a = lane_rect(2);
    if let Some(pp) = ui.ctx().pointer_hover_pos().filter(|p| area.contains(*p)) {
        if resp.dnd_hover_payload::<String>().is_some() || egui::DragAndDrop::has_payload_of_type::<String>(ui.ctx()) {
            let tp = t_of(pp.x);
            ins_at = Some(if lane_a.y_range().contains(pp.y) { tp } else { plan.iter().filter(|l| tp > l.start + l.dur / 2.0).map(|l| l.end).fold(0.0, f64::max) });
        }
    }
    if let Some(id) = resp.dnd_release_payload::<String>() {
        if let Some(pp) = ui.ctx().pointer_latest_pos() {
            let tp = t_of(pp.x);
            let audio = st.p().media(&id).is_some_and(|m| m.kind == "audio");
            if audio || lane_a.y_range().contains(pp.y) {
                ed.add_music(st, &id, tp);
            } else {
                let idx = plan.iter().filter(|l| tp > l.start + l.dur / 2.0).count();
                ed.add_clip(st, &id, idx);
            }
        }
    }
    if let Some(t) = ins_at {
        let x = x_of(t);
        painter.vline(x, top + RULER..=lane_rect(3).bottom(), Stroke::new(2.0_f32, theme::MARK));
    }

    // Playhead.
    let x = x_of(ed.t);
    painter.vline(x, top..=lane_rect(3).bottom() + 3.0, Stroke::new(2.0_f32, theme::AC));
    painter.add(egui::Shape::convex_polygon(vec![pos2(x - 6.0, top), pos2(x + 6.0, top), pos2(x, top + 8.0)], theme::AC, Stroke::NONE));
}

/// Like clamp, but a range that is upside down (an item shorter than the 0.1 s minimum) keeps `lo`
/// instead of crashing.
fn limit(v: f64, lo: f64, hi: f64) -> f64 {
    v.min(hi).max(lo)
}

/// Moves or trims what is being dragged.
fn drag_move(ed: &mut Editor, st: &mut Studio, dx: f64, tp: f64) {
    let Some(d) = ed.tl.drag.as_ref() else { return };
    let (side, id, orig) = (d.side, d.id.clone(), d.orig.clone());
    match orig {
        Orig::Clip(o) => {
            if side.is_none() {
                // Reorder: where it would go among the other clips.
                let others: Vec<f64> = st.p().edit.clips.iter().filter(|c| c.id != id).map(Clip::dur).collect();
                let (mut idx, mut t) = (0, 0.0);
                for dur in others {
                    if tp > t + dur / 2.0 {
                        idx += 1;
                    }
                    t += dur;
                }
                if let Some(d) = ed.tl.drag.as_mut() {
                    d.idx = Some(idx);
                }
                return;
            }
            let m = st.p().media(&o.media_id).cloned();
            let image = m.as_ref().is_some_and(|m| m.kind == "image");
            let mdur = m.as_ref().map(|m| m.duration).unwrap_or(o.out);
            if let Some(x) = st.pm().edit.clips.iter_mut().find(|c| c.id == id) {
                if image {
                    x.in_ = 0.0;
                    x.out = ((o.out - o.in_) + if side == Some('r') { dx } else { -dx }).max(0.2);
                } else if side == Some('l') {
                    x.in_ = limit(o.in_ + dx, 0.0, o.out - 0.1);
                } else {
                    x.out = (o.out + dx).clamp(o.in_ + 0.1, mdur.max(o.in_ + 0.1));
                }
            }
        }
        Orig::Text(o) => {
            let p = st.p();
            let (start, end) = match side {
                None => {
                    let len = o.end - o.start;
                    let mut s = (o.start + dx).max(0.0);
                    let ss = snap(ed, p, s, &id);
                    let se = snap(ed, p, s + len, &id);
                    if ss != s {
                        s = ss;
                    } else if se != s + len {
                        s = se - len;
                    }
                    let s = s.max(0.0);
                    (s, s + len)
                }
                Some('l') => (limit(snap(ed, p, o.start + dx, &id), 0.0, o.end - 0.1), o.end),
                _ => (o.start, snap(ed, p, o.end + dx, &id).max(o.start + 0.1)),
            };
            if let Some(x) = st.pm().edit.texts.iter_mut().find(|t| t.id == id) {
                x.start = start;
                x.end = end;
            }
        }
        Orig::Music(o) => {
            let len = o.out - o.in_;
            let mdur = st.p().media(&o.media_id).map(|m| m.duration).unwrap_or(o.out);
            let snapped = snap(ed, st.p(), (o.start + dx).max(0.0), &id);
            if let Some(x) = st.pm().edit.music.iter_mut().find(|t| t.id == id) {
                match side {
                    None => x.start = snapped,
                    Some('l') => {
                        let d = limit(dx, (-o.in_).max(-o.start), len - 0.1);
                        x.start = o.start + d;
                        x.in_ = o.in_ + d;
                    }
                    _ => x.out = (o.out + dx).clamp(o.in_ + 0.1, mdur.max(o.in_ + 0.1)),
                }
            }
        }
    }
    ed.view.dirty();
    let _ = Sel { kind: Kind::Clip, id: String::new() };
}

/// Media pictures shrunk to the lane height (one per media file and size).
fn scaled_cache(ed: &mut Editor, media_id: &str, f: &std::sync::Arc<cr_ui::gfx::Frame>, (w, h): (u32, u32)) -> std::sync::Arc<cr_ui::gfx::Frame> {
    let key = format!("{media_id}@{w}x{h}");
    if let Some(s) = ed.lane_pics.get(&key) {
        return s.clone();
    }
    let s = std::sync::Arc::new(f.scaled(w.max(1), h.max(1)));
    ed.lane_pics.insert(key, s.clone());
    s
}
