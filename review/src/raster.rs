//! The grease pencil on a picture, drawn with tiny-skia: for exported frames and note thumbnails.
//! (The live sheet draws the same strokes with egui's painter; widths and shapes follow the old canvas code.)

use cr_core::review::Stroke;
use cr_core::text;
use cr_core::util::parse_hex;
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Rect, Transform};

pub const LABEL_FONT: &str = "Martian Mono";

/// Line width for a picture `w` px wide (the old Math.max(2, w * 0.005)).
pub fn line_width(w: f32) -> f32 {
    (w * 0.005).max(2.0)
}

fn paint(hex: &str, a: f32) -> Paint<'static> {
    let (r, g, b) = parse_hex(hex);
    let mut p = Paint::default();
    p.set_color_rgba8(r, g, b, (a.clamp(0.0, 1.0) * 255.0).round() as u8);
    p.anti_alias = true;
    p
}

/// Arrow head corners for a line a -> b (the head is lw * 5 long, 0.45 rad each side).
pub fn arrow_head(a: [f32; 2], b: [f32; 2], lw: f32) -> [[f32; 2]; 3] {
    let ang = (b[1] - a[1]).atan2(b[0] - a[0]);
    let hl = lw * 5.0;
    [b, [b[0] - hl * (ang - 0.45).cos(), b[1] - hl * (ang - 0.45).sin()], [b[0] - hl * (ang + 0.45).cos(), b[1] - hl * (ang + 0.45).sin()]]
}

/// One stroke, with points scaled to the pixmap.
pub fn draw_stroke(pm: &mut Pixmap, s: &Stroke, lw: f32) {
    let (w, h) = (pm.width() as f32, pm.height() as f32);
    let pts: Vec<[f32; 2]> = s.p.iter().map(|q| [q[0] as f32 * w, q[1] as f32 * h]).collect();
    let (Some(&a), Some(&b)) = (pts.first(), pts.last()) else { return };
    let st = tiny_skia::Stroke { width: lw, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
    let pt = paint(&s.c, 1.0);
    let id = Transform::identity();
    match s.k.as_str() {
        "pen" => {
            let mut pb = PathBuilder::new();
            pb.move_to(a[0], a[1]);
            for q in &pts[1..] {
                pb.line_to(q[0], q[1]);
            }
            if pts.len() == 1 {
                pb.line_to(a[0] + 0.01, a[1]);
            }
            if let Some(p) = pb.finish() {
                pm.stroke_path(&p, &pt, &st, id, None);
            }
        }
        "box" => {
            if let Some(r) = Rect::from_ltrb(a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]).max(a[0].min(b[0]) + 0.01), a[1].max(b[1]).max(a[1].min(b[1]) + 0.01)) {
                pm.stroke_path(&PathBuilder::from_rect(r), &pt, &st, id, None);
            }
        }
        "circle" => {
            if let Some(r) = Rect::from_ltrb(a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]).max(a[0].min(b[0]) + 0.01), a[1].max(b[1]).max(a[1].min(b[1]) + 0.01)) {
                if let Some(p) = PathBuilder::from_oval(r) {
                    pm.stroke_path(&p, &pt, &st, id, None);
                }
            }
        }
        _ => {
            let mut pb = PathBuilder::new();
            pb.move_to(a[0], a[1]);
            pb.line_to(b[0], b[1]);
            if let Some(p) = pb.finish() {
                pm.stroke_path(&p, &pt, &st, id, None);
            }
            let hd = arrow_head(a, b, lw);
            let mut pb = PathBuilder::new();
            pb.move_to(hd[0][0], hd[0][1]);
            pb.line_to(hd[1][0], hd[1][1]);
            pb.line_to(hd[2][0], hd[2][1]);
            pb.close();
            if let Some(p) = pb.finish() {
                pm.fill_path(&p, &pt, FillRule::Winding, id, None);
            }
        }
    }
}

/// "#01 IN 00:12.34"
pub fn frame_label(idx: usize, role: &str, t: f64) -> String {
    format!("#{:02}{}{}", idx, match role { "in" => " IN ", "out" => " OUT ", _ => " " }, cr_core::util::fmt(t))
}

/// The number-and-timestamp label burnt into the top-left corner.
pub fn draw_label(pm: &mut Pixmap, txt: &str) {
    let w = pm.width() as f32;
    let fs = (w * 0.022).round().max(13.0);
    let p = (fs * 0.55).round();
    let tw = text::measure(LABEL_FONT, fs, txt, 0.0);
    if let Some(r) = Rect::from_xywh(p, p, tw + p * 2.0, fs + p * 1.6) {
        pm.fill_rect(r, &paint("#000000", 0.78), Transform::identity(), None);
    }
    let l = text::line(LABEL_FONT, fs, txt, 0.0);
    if let Some(path) = l.path {
        let f = text::face(LABEL_FONT);
        let asc = f.ascender() as f32 * fs / f.units_per_em() as f32;
        pm.fill_path(&path, &paint("#f2c230", 1.0), FillRule::Winding, Transform::from_translate(p * 2.0, p + p * 0.75 + asc), None);
    }
}

/// Strokes and (when given) the label on a picture.
pub fn paint_marks(pm: &mut Pixmap, strokes: &[Stroke], label: Option<&str>) {
    let lw = line_width(pm.width() as f32);
    for s in strokes {
        draw_stroke(pm, s, lw);
    }
    if let Some(l) = label {
        draw_label(pm, l);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(k: &str, c: &str, p: &[[f64; 2]]) -> Stroke {
        Stroke { k: k.into(), c: c.into(), p: p.to_vec(), ..Default::default() }
    }

    #[test]
    fn strokes_and_label_leave_marks() {
        let mut pm = Pixmap::new(320, 180).unwrap();
        pm.fill(tiny_skia::Color::BLACK);
        let list = [
            stroke("pen", "#ff0000", &[[0.1, 0.5], [0.3, 0.6], [0.5, 0.5]]),
            stroke("arrow", "#00ff00", &[[0.1, 0.9], [0.5, 0.9]]),
            stroke("box", "#0000ff", &[[0.6, 0.3], [0.9, 0.6]]),
            stroke("circle", "#ffffff", &[[0.6, 0.65], [0.9, 0.95]]),
        ];
        paint_marks(&mut pm, &list, Some("#01 00:00.00"));
        let px = |x: f32, y: f32| pm.pixel((x * 320.0) as u32, (y * 180.0) as u32).unwrap();
        assert!(px(0.3, 0.6).red() > 200, "pen");
        assert!(px(0.3, 0.9).green() > 200, "arrow");
        assert!(px(0.6, 0.45).blue() > 200, "box edge");
        assert!(px(0.75, 0.65).red() > 200, "circle top");
        // The label's box darkens nothing (already black) but its text is yellow somewhere.
        let yellow = pm.pixels().iter().take(320 * 40).any(|p| p.red() > 150 && p.green() > 120 && p.blue() < 100);
        assert!(yellow, "label text");
        assert_eq!(frame_label(3, "out", 62.5), "#03 OUT 01:02.50");
    }
}
