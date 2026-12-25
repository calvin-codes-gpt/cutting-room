//! The starting points offered by "New" (the old TPL list) and a new thumbnail's preview settings.

use crate::render::size_text;
use cr_core::settings::Channel;
use cr_core::thumb::{Bg, Fill, Layer, Pv, Shadow, Stroke, TextBox, LANDSCAPE, VERTICAL};

pub struct Tpl {
    pub name: &'static str,
    pub vertical: bool,
    pub blank: bool,
}

pub const TPLS: [Tpl; 7] = [
    Tpl { name: "Big reaction", vertical: false, blank: false },
    Tpl { name: "Documentary B&W", vertical: false, blank: false },
    Tpl { name: "Versus", vertical: false, blank: false },
    Tpl { name: "Blank", vertical: false, blank: true },
    Tpl { name: "Vertical · Big title", vertical: true, blank: false },
    Tpl { name: "Vertical · Before / after", vertical: true, blank: false },
    Tpl { name: "Vertical · Blank", vertical: true, blank: true },
];

/// The blank template for a landscape or vertical canvas.
pub fn blank_idx(vertical: bool) -> usize {
    TPLS.iter().position(|t| t.blank && t.vertical == vertical).unwrap_or(3)
}

fn shape(kind: &str, c: (f64, f64), x: f64, y: f64, w: f64, h: f64) -> Layer {
    Layer { x, y, w, h, ..Layer::new(kind, c.0, c.1) }
}
#[allow(clippy::too_many_arguments)]
fn text(c: (f64, f64), txt: &str, size: f64, x: f64, y: f64, f: impl FnOnce(&mut Layer)) -> Layer {
    let mut l = Layer::new("text", c.0, c.1);
    l.text = txt.into();
    l.size = size;
    l.x = x;
    l.y = y;
    f(&mut l);
    size_text(&mut l);
    l
}
fn sh(on: bool, a: f64, blur: f64, x: f64, y: f64) -> Shadow {
    Shadow::new(on, "#000000", a, blur, x, y)
}

/// The background and layers of template `i`.
pub fn make(i: usize) -> (Bg, Vec<Layer>) {
    let t = &TPLS[i.min(TPLS.len() - 1)];
    let c = if t.vertical { (VERTICAL.0 as f64, VERTICAL.1 as f64) } else { (LANDSCAPE.0 as f64, LANDSCAPE.1 as f64) };
    match i {
        0 => (
            Bg::new("linear", "#ff2d2d", "#4a0000", 135.0),
            vec![
                Layer { fill: Fill::new(false, "#ffffff"), st: Stroke::new(true, "#ffffff", 16.0), sh: sh(true, 0.6, 20.0, 6.0, 8.0), ..shape("ellipse", c, 985.0, 330.0, 400.0, 400.0) },
                Layer { rot: -28.0, fill: Fill::new(true, "#ffd23f"), st: Stroke::new(true, "#000000", 8.0), sh: sh(true, 0.7, 18.0, 8.0, 10.0), ..shape("arrow", c, 740.0, 530.0, 270.0, 140.0) },
                text(c, "IT'S\nOVER", 240.0, 350.0, 350.0, |l| {
                    l.color = "#ffd23f".into();
                    l.lh = 0.92;
                    l.st = Stroke::new(true, "#000000", 14.0);
                    l.sh = sh(true, 0.85, 30.0, 12.0, 14.0);
                }),
            ],
        ),
        1 => (
            Bg::new("radial", "#2a2a2a", "#050505", 0.0),
            vec![
                Layer { r: 0.0, fill: Fill::new(false, "#ffffff"), st: Stroke::new(true, "#ffffff", 4.0), ..shape("rect", c, 640.0, 360.0, 1200.0, 640.0) },
                text(c, "THE CHIP\nWAR", 230.0, 440.0, 330.0, |l| {
                    l.font = "Bebas Neue".into();
                    l.lh = 0.86;
                    l.align = "left".into();
                    l.st = Stroke::new(false, "#000000", 6.0);
                    l.sh = sh(true, 0.8, 30.0, 0.0, 10.0);
                }),
                text(c, "THE HORIZON PROBLEM", 30.0, 280.0, 600.0, |l| {
                    l.font = "Inter".into();
                    l.color = "#000000".into();
                    l.ls = 3.0;
                    l.st = Stroke::new(false, "#000000", 4.0);
                    l.box_ = TextBox { on: true, c: "#ffffff".into(), pad: 14.0, r: 0.0 };
                    l.sh = Shadow::default();
                }),
            ],
        ),
        2 => (
            Bg::new("solid", "#111111", "#000000", 0.0),
            vec![
                Layer { r: 0.0, fill: Fill::new(true, "#1f6bff"), ..shape("rect", c, 320.0, 360.0, 640.0, 720.0) },
                Layer { r: 0.0, fill: Fill::new(true, "#ff3b3b"), ..shape("rect", c, 960.0, 360.0, 640.0, 720.0) },
                text(c, "OLD", 160.0, 320.0, 600.0, |l| l.st = Stroke::new(true, "#000000", 10.0)),
                text(c, "NEW", 160.0, 960.0, 600.0, |l| l.st = Stroke::new(true, "#000000", 10.0)),
                Layer { fill: Fill::new(true, "#ffd23f"), st: Stroke::new(true, "#000000", 10.0), sh: sh(true, 0.7, 30.0, 0.0, 10.0), ..shape("ellipse", c, 640.0, 360.0, 220.0, 220.0) },
                text(c, "VS", 120.0, 640.0, 360.0, |l| {
                    l.color = "#000000".into();
                    l.st = Stroke::new(false, "#000000", 4.0);
                    l.sh = Shadow::default();
                }),
            ],
        ),
        3 => (Bg::new("solid", "#151515", "#ff3b3b", 135.0), vec![]),
        4 => (
            Bg::new("linear", "#ff2d2d", "#3a0000", 160.0),
            vec![
                Layer { fill: Fill::new(false, "#ffffff"), st: Stroke::new(true, "#ffffff", 18.0), sh: sh(true, 0.6, 24.0, 6.0, 10.0), ..shape("ellipse", c, 540.0, 1180.0, 620.0, 620.0) },
                text(c, "WAIT FOR\nIT…", 220.0, 540.0, 560.0, |l| {
                    l.color = "#ffd23f".into();
                    l.lh = 0.9;
                    l.st = Stroke::new(true, "#000000", 16.0);
                    l.sh = sh(true, 0.85, 30.0, 12.0, 14.0);
                }),
                text(c, "PART 2", 64.0, 540.0, 1620.0, |l| {
                    l.font = "Inter".into();
                    l.st = Stroke::new(false, "#000000", 4.0);
                    l.box_ = TextBox { on: true, c: "#000000".into(), pad: 22.0, r: 14.0 };
                    l.sh = Shadow::default();
                }),
            ],
        ),
        5 => (
            Bg::new("solid", "#111111", "#000000", 0.0),
            vec![
                Layer { r: 0.0, fill: Fill::new(true, "#1f6bff"), ..shape("rect", c, 540.0, 480.0, 1080.0, 960.0) },
                Layer { r: 0.0, fill: Fill::new(true, "#ff3b3b"), ..shape("rect", c, 540.0, 1440.0, 1080.0, 960.0) },
                text(c, "BEFORE", 170.0, 540.0, 300.0, |l| l.st = Stroke::new(true, "#000000", 12.0)),
                text(c, "AFTER", 170.0, 540.0, 1620.0, |l| l.st = Stroke::new(true, "#000000", 12.0)),
                Layer { fill: Fill::new(true, "#ffd23f"), st: Stroke::new(true, "#000000", 12.0), sh: sh(true, 0.7, 30.0, 0.0, 10.0), ..shape("ellipse", c, 540.0, 960.0, 240.0, 240.0) },
                text(c, "VS", 130.0, 540.0, 960.0, |l| {
                    l.color = "#000000".into();
                    l.st = Stroke::new(false, "#000000", 4.0);
                    l.sh = Shadow::default();
                }),
            ],
        ),
        _ => (Bg::new("solid", "#151515", "#ff3b3b", 160.0), vec![]),
    }
}

/// The preview settings of a new thumbnail (the old defaultPv()).
pub fn default_pv(vertical: bool, project_name: &str, channels: &[Channel]) -> Pv {
    let ch = channels.first();
    Pv {
        title: if project_name.is_empty() { "My new video".into() } else { project_name.into() },
        channel: ch.map(|c| c.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Your channel".into()),
        views: "1.2K".into(),
        age: "2 days ago".into(),
        dur: "12:42".into(),
        avc: ch.map(|c| c.bg.clone()).unwrap_or_else(|| "#ff3b3b".into()),
        avt: ch.map(|c| c.fg.clone()).unwrap_or_else(|| "#ffffff".into()),
        layout: if vertical { "shelf" } else { "home" }.into(),
        theme: "dark".into(),
        hl: true,
        blur: false,
        grey: false,
        pos: 2.0,
        avatar: None,
        extra: Default::default(),
    }
}
