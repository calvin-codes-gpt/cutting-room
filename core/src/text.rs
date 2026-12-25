//! Text drawn the way the old canvas code drew it: shaped with rustybuzz, outlined into tiny-skia paths,
//! with the same stroke, box and drop shadow rules. Used for video titles (preview and render overlays)
//! and for thumbnail text.

use crate::project::TextLayer;
use crate::util::parse_hex;
use rustybuzz::{ttf_parser, Face, UnicodeBuffer};
use std::sync::OnceLock;
use tiny_skia::{Color, FillRule, LineJoin, Paint, Path, PathBuilder, Pixmap, PixmapMut, PixmapPaint, Rect, Transform};

/// The title fonts and their weights, in the order the font menus list them.
pub const TEXT_FONTS: [(&str, u16); 12] = [
    ("Anton", 400),
    ("Bebas Neue", 400),
    ("Archivo Black", 400),
    ("Montserrat", 900),
    ("Poppins", 800),
    ("Oswald", 700),
    ("Bangers", 400),
    ("Luckiest Guy", 400),
    ("Permanent Marker", 400),
    ("Space Grotesk", 700),
    ("Inter", 700),
    ("Roboto", 700),
];

macro_rules! font {
    ($f:literal) => {
        include_bytes!(concat!("../../assets/fonts/", $f))
    };
}
pub static INTER_400: &[u8] = font!("inter-400.ttf");
pub static INTER_600: &[u8] = font!("inter-600.ttf");
pub static INTER_700: &[u8] = font!("inter-700.ttf");
pub static MONO_400: &[u8] = font!("martian-mono-400.ttf");

fn data_for(family: &str) -> &'static [u8] {
    match family {
        "Bebas Neue" => font!("bebas-neue-400.ttf"),
        "Archivo Black" => font!("archivo-black-400.ttf"),
        "Montserrat" => font!("montserrat-900.ttf"),
        "Poppins" => font!("poppins-800.ttf"),
        "Oswald" => font!("oswald-700.ttf"),
        "Bangers" => font!("bangers-400.ttf"),
        "Luckiest Guy" => font!("luckiest-guy-400.ttf"),
        "Permanent Marker" => font!("permanent-marker-400.ttf"),
        "Space Grotesk" => font!("space-grotesk-700.ttf"),
        "Inter" => INTER_700,
        "Inter 400" => INTER_400,
        "Inter 600" => INTER_600,
        "Roboto" => font!("roboto-700.ttf"),
        "Martian Mono" => MONO_400,
        _ => font!("anton-400.ttf"),
    }
}

/// A parsed font face; unknown families fall back to Anton (the old "Impact" fallback).
pub fn face(family: &str) -> &'static Face<'static> {
    static FACES: OnceLock<std::sync::Mutex<Vec<(String, &'static Face<'static>)>>> = OnceLock::new();
    let m = FACES.get_or_init(Default::default);
    let mut g = m.lock().unwrap();
    if let Some((_, f)) = g.iter().find(|(n, _)| n == family) {
        return f;
    }
    let f: &'static Face<'static> = Box::leak(Box::new(Face::from_slice(data_for(family), 0).expect("bundled font")));
    g.push((family.to_string(), f));
    f
}

struct Outline<'a> {
    pb: &'a mut PathBuilder,
    x: f32,
    y: f32,
    s: f32,
}
impl ttf_parser::OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pb.move_to(self.x + x * self.s, self.y - y * self.s);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.pb.line_to(self.x + x * self.s, self.y - y * self.s);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.pb.quad_to(self.x + x1 * self.s, self.y - y1 * self.s, self.x + x * self.s, self.y - y * self.s);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.pb.cubic_to(self.x + x1 * self.s, self.y - y1 * self.s, self.x + x2 * self.s, self.y - y2 * self.s, self.x + x * self.s, self.y - y * self.s);
    }
    fn close(&mut self) {
        self.pb.close();
    }
}

/// One shaped line: its outline (baseline at y = 0, starting at x = 0) and its advance width.
pub struct Line {
    pub path: Option<Path>,
    pub width: f32,
}

/// Shapes one line of text at `size` px. `spacing` is extra px after every character (CSS letter-spacing).
pub fn line(family: &str, size: f32, text: &str, spacing: f32) -> Line {
    let f = face(family);
    let s = size / f.units_per_em() as f32;
    let mut buf = UnicodeBuffer::new();
    buf.push_str(text);
    let out = rustybuzz::shape(f, &[], buf);
    let mut pb = PathBuilder::new();
    let mut x = 0.0f32;
    for (info, pos) in out.glyph_infos().iter().zip(out.glyph_positions()) {
        let mut o = Outline { pb: &mut pb, x: x + pos.x_offset as f32 * s, y: -(pos.y_offset as f32) * s, s };
        f.outline_glyph(ttf_parser::GlyphId(info.glyph_id as u16), &mut o);
        x += pos.x_advance as f32 * s + spacing;
    }
    Line { path: pb.finish(), width: x }
}
pub fn measure(family: &str, size: f32, text: &str, spacing: f32) -> f32 {
    let f = face(family);
    let s = size / f.units_per_em() as f32;
    let mut buf = UnicodeBuffer::new();
    buf.push_str(text);
    let out = rustybuzz::shape(f, &[], buf);
    out.glyph_positions().iter().map(|p| p.x_advance as f32 * s + spacing).sum()
}

/// How far below a 'middle' text baseline point the alphabetic baseline sits (canvas textBaseline = 'middle').
pub fn middle_offset(family: &str, size: f32) -> f32 {
    let f = face(family);
    let s = size / f.units_per_em() as f32;
    (f.ascender() as f32 + f.descender() as f32) * s / 2.0
}

pub fn color(hex: &str, alpha: f32) -> Color {
    let (r, g, b) = parse_hex(hex);
    Color::from_rgba8(r, g, b, (alpha.clamp(0.0, 1.0) * 255.0).round() as u8)
}
pub fn paint(hex: &str, alpha: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(color(hex, alpha));
    p.anti_alias = true;
    p
}

/// Blurs a premultiplied RGBA pixmap in place (three box passes, close to a gaussian of `sigma`).
pub fn blur(pm: &mut Pixmap, sigma: f32) {
    if sigma < 0.5 {
        return;
    }
    let w = ((12.0 * sigma * sigma / 3.0 + 1.0).sqrt()).round().max(1.0) as usize;
    let r = w / 2;
    let (wd, ht) = (pm.width() as usize, pm.height() as usize);
    let data = pm.data_mut();
    let mut tmp = vec![0u8; data.len()];
    for _ in 0..3 {
        box_pass(data, &mut tmp, wd, ht, r, true);
        box_pass(&tmp, data, wd, ht, r, false);
    }
}
fn box_pass(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize, horiz: bool) {
    let (n, lines) = if horiz { (w, h) } else { (h, w) };
    let idx = |l: usize, i: usize| if horiz { (l * w + i) * 4 } else { (i * w + l) * 4 };
    let div = (2 * r + 1) as u32;
    for l in 0..lines {
        let mut acc = [0u32; 4];
        for i in 0..=r.min(n - 1) {
            let p = idx(l, i);
            for c in 0..4 {
                acc[c] += src[p + c] as u32;
            }
        }
        for i in 0..n {
            let p = idx(l, i);
            for c in 0..4 {
                dst[p + c] = (acc[c] / div).min(255) as u8;
            }
            if i + r + 1 < n {
                let q = idx(l, i + r + 1);
                for c in 0..4 {
                    acc[c] += src[q + c] as u32;
                }
            }
            if i >= r {
                let q = idx(l, i - r);
                for c in 0..4 {
                    acc[c] -= src[q + c] as u32;
                }
            }
        }
    }
}

/// Where a text layer sits, in frame pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

struct Laid {
    lines: Vec<(Line, f32, f32)>, // shaped line, its x, its baseline y
    b: Bounds,
    k: f32,
}
fn lay_out(t: &TextLayer, w: f32, h: f32) -> Laid {
    let k = w.min(h) / 1080.0;
    let size = (t.size as f32 * k).max(0.5);
    let lh = size * if t.lh > 0.0 { t.lh as f32 } else { 1.05 };
    let texts: Vec<String> = t.text.split('\n').map(|s| if t.upper { s.to_uppercase() } else { s.to_string() }).collect();
    let shaped: Vec<Line> = texts.iter().map(|s| line(&t.font, size, s, 0.0)).collect();
    let space = measure(&t.font, size, " ", 0.0);
    let tw = shaped.iter().map(|l| if l.width > 0.0 { l.width } else { space }).fold(0.0f32, f32::max);
    let th = shaped.len() as f32 * lh;
    let (cx, cy) = (t.x as f32 * w, t.y as f32 * h);
    let mid = middle_offset(&t.font, size);
    let lines = shaped
        .into_iter()
        .enumerate()
        .map(|(i, l)| {
            let y = cy - th / 2.0 + lh * i as f32 + lh / 2.0 + mid;
            let x = match t.align.as_str() {
                "left" => cx - tw / 2.0,
                "right" => cx + tw / 2.0 - l.width,
                _ => cx - l.width / 2.0,
            };
            (l, x, y)
        })
        .collect();
    Laid { lines, b: Bounds { x: cx - tw / 2.0, y: cy - th / 2.0, w: tw, h: th }, k }
}

/// The box a text layer covers on a w×h frame (for hit testing and selection outlines).
pub fn text_bounds(t: &TextLayer, w: f32, h: f32) -> Bounds {
    lay_out(t, w, h).b
}

/// Draws a title onto a frame, as the old drawTextLayer() did. Returns where it went.
pub fn draw_text_layer(pm: &mut PixmapMut, t: &TextLayer, alpha: f32) -> Bounds {
    let (w, h) = (pm.width() as f32, pm.height() as f32);
    let lay = lay_out(t, w, h);
    let k = lay.k;
    if t.box_.on {
        let p = t.box_.pad as f32 * k;
        let b = lay.b;
        if let Some(r) = Rect::from_xywh(b.x - p, b.y - p * 0.6, b.w + 2.0 * p, b.h + p * 1.2) {
            pm.fill_rect(r, &paint(&t.box_.c, alpha * t.box_.a as f32), Transform::identity(), None);
        }
    }
    let stroke_on = t.st.on && t.st.w > 0.0;
    let stroke = tiny_skia::Stroke { width: (t.st.w as f32 * 2.0 * k).max(0.01), line_join: LineJoin::Round, miter_limit: 2.0, ..Default::default() };
    // The canvas shadow fell on the first thing drawn after it was set: the first line's outline when
    // there is one (then it was cleared), else every fill.
    let mut shadow = t.sh.on;
    for (i, (l, x, y)) in lay.lines.iter().enumerate() {
        let Some(path) = &l.path else { continue };
        let tf = Transform::from_translate(*x, *y);
        if stroke_on {
            if shadow {
                draw_shadow(pm, path, tf, Some(&stroke), k, alpha);
                shadow = false;
            }
            pm.stroke_path(path, &paint(&t.st.c, alpha), &stroke, tf, None);
        } else if shadow {
            draw_shadow(pm, path, tf, None, k, alpha);
        }
        let _ = i;
        pm.fill_path(path, &paint(&t.color, alpha), FillRule::Winding, tf, None);
    }
    lay.b
}

/// rgba(0,0,0,.75) shadow, blur 18k, 6k down, under a filled or stroked path.
fn draw_shadow(pm: &mut PixmapMut, path: &Path, tf: Transform, stroke: Option<&tiny_skia::Stroke>, k: f32, alpha: f32) {
    let blur_px = 18.0 * k;
    shadow_path(pm, path, tf, stroke, blur_px / 2.0, 0.0, 6.0 * k, "#000000", 0.75 * alpha);
}

/// A soft shadow of a path: drawn into a scratch pixmap the size of the path's bounds, blurred, then composited.
#[allow(clippy::too_many_arguments)]
pub fn shadow_path(pm: &mut PixmapMut, path: &Path, tf: Transform, stroke: Option<&tiny_skia::Stroke>, sigma: f32, dx: f32, dy: f32, hex: &str, alpha: f32) {
    let Some(p) = path.clone().transform(tf) else { return };
    let b = p.bounds();
    let pad = (sigma * 3.0).ceil() + stroke.map(|s| s.width).unwrap_or(0.0) + 2.0;
    let (x0, y0) = ((b.left() - pad).floor(), (b.top() - pad).floor());
    let (w, h) = ((b.width() + 2.0 * pad).ceil() as u32, (b.height() + 2.0 * pad).ceil() as u32);
    let Some(mut tmp) = Pixmap::new(w.max(1), h.max(1)) else { return };
    let local = Transform::from_translate(-x0, -y0);
    let pt = paint(hex, 1.0);
    match stroke {
        Some(s) => tmp.stroke_path(&p, &pt, s, local, None),
        None => tmp.fill_path(&p, &pt, FillRule::Winding, local, None),
    }
    blur(&mut tmp, sigma);
    let pp = PixmapPaint { opacity: alpha.clamp(0.0, 1.0), ..Default::default() };
    pm.draw_pixmap((x0 + dx).round() as i32, (y0 + dy).round() as i32, tmp.as_ref(), &pp, Transform::identity(), None);
}

/// A title on a transparent w×h image, as PNG bytes (the render's overlay files).
pub fn overlay_png(t: &TextLayer, w: u32, h: u32) -> Result<Vec<u8>, String> {
    let mut pm = Pixmap::new(w, h).ok_or("bad size")?;
    draw_text_layer(&mut pm.as_mut(), t, 1.0);
    pm.encode_png().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_font_shapes() {
        for (f, _) in TEXT_FONTS {
            let l = line(f, 100.0, "Hello Wörld", 0.0);
            assert!(l.width > 100.0, "{f} {}", l.width);
            assert!(l.path.is_some(), "{f}");
        }
    }
    #[test]
    fn draws_a_title() {
        let t = TextLayer { text: "Big title\nline two".into(), ..Default::default() };
        let mut pm = Pixmap::new(640, 360).unwrap();
        let b = draw_text_layer(&mut pm.as_mut(), &t, 1.0);
        assert!(b.w > 100.0 && b.h > 50.0);
        let lit = pm.pixels().iter().filter(|p| p.alpha() > 200).count();
        assert!(lit > 1000, "{lit}");
        assert!(overlay_png(&t, 320, 180).unwrap().starts_with(&[0x89, b'P', b'N', b'G']));
    }
}
