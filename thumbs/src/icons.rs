//! Little icons drawn with the painter (no icon font needed) and small drawing helpers.

use egui::{pos2, Color32, Painter, Pos2, Rect, Shape, Stroke};

pub fn stroke(w: f32, c: Color32) -> Stroke {
    Stroke::new(w, c)
}

fn pts(r: Rect, list: &[(f32, f32)]) -> Vec<Pos2> {
    list.iter().map(|&(x, y)| pos2(r.left() + x / 24.0 * r.width(), r.top() + y / 24.0 * r.height())).collect()
}

/// Icons on a 24 x 24 grid: layer types in the tool rail and the buttons of the layer list.
pub fn icon(p: &Painter, r: Rect, kind: &str, c: Color32) {
    let st = stroke(1.7, c);
    let line = |list: &[(f32, f32)]| p.add(Shape::line(pts(r, list), st));
    let closed = |list: &[(f32, f32)]| p.add(Shape::closed_line(pts(r, list), st));
    let k = r.width() / 24.0;
    let at = |x: f32, y: f32| pos2(r.left() + x * k, r.top() + y * r.height() / 24.0);
    match kind {
        "image" => {
            closed(&[(3.0, 5.0), (21.0, 5.0), (21.0, 19.0), (3.0, 19.0)]);
            p.circle_stroke(at(9.0, 10.0), 2.0 * k, st);
            line(&[(21.0, 16.0), (16.0, 11.0), (7.0, 19.0)]);
        }
        "text" => {
            line(&[(5.0, 6.0), (5.0, 4.0), (19.0, 4.0), (19.0, 6.0)]);
            line(&[(12.0, 4.0), (12.0, 20.0)]);
            line(&[(9.0, 20.0), (15.0, 20.0)]);
        }
        "block" => {
            p.rect_filled(Rect::from_min_max(at(3.0, 5.0), at(21.0, 19.0)), 1, c);
        }
        "rect" => {
            closed(&[(4.0, 6.0), (20.0, 6.0), (20.0, 18.0), (4.0, 18.0)]);
        }
        "ellipse" => {
            p.circle_stroke(at(12.0, 12.0), 8.0 * k, st);
        }
        "tri" => {
            closed(&[(12.0, 4.0), (21.0, 19.0), (3.0, 19.0)]);
        }
        "star" => {
            let l: Vec<(f32, f32)> = (0..10)
                .map(|i| {
                    let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                    let k = if i % 2 == 1 { 0.45 } else { 1.0 };
                    (12.0 + a.cos() * 9.0 * k, 12.5 + a.sin() * 9.0 * k)
                })
                .collect();
            closed(&l);
        }
        "arrow" => {
            closed(&[(3.0, 9.5), (14.0, 9.5), (14.0, 5.0), (21.0, 12.0), (14.0, 19.0), (14.0, 14.5), (3.0, 14.5)]);
        }
        "line" => {
            line(&[(4.0, 20.0), (18.0, 6.0)]);
            line(&[(12.0, 6.0), (18.0, 6.0), (18.0, 12.0)]);
        }
        "eye" | "eyeoff" => {
            let top: Vec<(f32, f32)> = (0..=12).map(|i| (2.0 + 20.0 * i as f32 / 12.0, 12.0 - 7.0 * (std::f32::consts::PI * i as f32 / 12.0).sin())).collect();
            let bot: Vec<(f32, f32)> = (0..=12).map(|i| (2.0 + 20.0 * i as f32 / 12.0, 12.0 + 7.0 * (std::f32::consts::PI * i as f32 / 12.0).sin())).collect();
            line(&top);
            line(&bot);
            p.circle_stroke(at(12.0, 12.0), 3.0 * k, st);
            if kind == "eyeoff" {
                line(&[(3.0, 3.0), (21.0, 21.0)]);
            }
        }
        "lock" | "unlock" => {
            closed(&[(5.0, 11.0), (19.0, 11.0), (19.0, 20.0), (5.0, 20.0)]);
            let end = if kind == "lock" { 0.0 } else { 0.7 };
            let arc: Vec<(f32, f32)> = (0..=10).map(|i| {
                let a = std::f32::consts::PI - (std::f32::consts::PI - end) * i as f32 / 10.0;
                (12.0 + 4.0 * a.cos(), 8.0 - 4.0 * a.sin())
            }).collect();
            line(&[(8.0, 11.0), (8.0, 8.0)]);
            line(&arc);
            if kind == "lock" {
                line(&[(16.0, 8.0), (16.0, 11.0)]);
            }
        }
        "up" => {
            line(&[(6.0, 15.0), (12.0, 9.0), (18.0, 15.0)]);
        }
        "down" => {
            line(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)]);
        }
        _ => {}
    }
}
