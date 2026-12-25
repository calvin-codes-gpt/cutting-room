//! Paints a thumbnail document with tiny-skia, the way the old canvas code did: every layer is drawn once
//! into its own picture (cached while it does not change), then placed with its position, turn, opacity,
//! blend mode and shadow.

use cr_core::text;
use cr_core::thumb::{Bg, Layer, ThumbDoc};
use std::collections::HashMap;
use std::sync::Arc;
use tiny_skia::{BlendMode, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Point, RadialGradient, Rect, SpreadMode, Stroke, Transform};

/// Gives the decoded picture of a photo layer's `src`, when it has one.
pub type PhotoFn<'a> = &'a dyn Fn(&str) -> Option<Arc<Pixmap>>;

/* ---------- text ---------- */

pub struct TextM {
    pub shaped: Vec<text::Line>,
    pub lh: f32,
    pub tw: f32,
    pub th: f32,
    pub w: f32,
    pub h: f32,
}

/// Lines, their widths and the layer's box (the old tm()).
pub fn text_metrics(l: &Layer) -> TextM {
    let (size, ls) = (l.size as f32, l.ls as f32);
    let src = if l.text.is_empty() { " " } else { l.text.as_str() };
    let lines: Vec<String> = src.split('\n').map(|s| if l.upper { s.to_uppercase() } else { s.to_string() }).collect();
    let shaped: Vec<text::Line> = lines.iter().map(|s| text::line(&l.font, size, if s.is_empty() { " " } else { s }, ls)).collect();
    let lh = size * l.lh as f32;
    let tw = shaped.iter().map(|s| s.width).fold(0.0f32, f32::max);
    let th = lines.len() as f32 * lh;
    let p = if l.box_.on { l.box_.pad as f32 } else { 0.0 };
    TextM { shaped, lh, tw, th, w: (tw + 2.0 * p).ceil(), h: (th + 2.0 * p).ceil() }
}

/// Fits a text layer's box to its text (the old sizeText()).
pub fn size_text(l: &mut Layer) {
    let m = text_metrics(l);
    l.w = (m.w as f64).max(10.0);
    l.h = (m.h as f64).max(10.0);
}

/// The size a layer is drawn at: text sizes itself, the rest use w and h.
pub fn dims(l: &Layer) -> (f32, f32) {
    if l.is_text() {
        let m = text_metrics(l);
        (m.w.max(10.0), m.h.max(10.0))
    } else {
        (l.w as f32, l.h as f32)
    }
}

fn cap_height(font: &str, size: f32) -> f32 {
    let f = text::face(font);
    let s = size / f.units_per_em() as f32;
    f.glyph_index('H').and_then(|g| f.glyph_bounding_box(g)).map(|b| b.y_max as f32 * s).filter(|v| *v > 0.0).unwrap_or(size * 0.7)
}

/* ---------- paths ---------- */

const K: f32 = 0.552_284_75;

pub fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.max(0.0).min(w / 2.0).min(h / 2.0);
    if r < 0.01 {
        return Some(PathBuilder::from_rect(Rect::from_xywh(x, y, w, h)?));
    }
    let k = r * K;
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(x + w - r, y);
    p.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    p.line_to(x + w, y + h - r);
    p.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    p.line_to(x + r, y + h);
    p.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    p.line_to(x, y + r);
    p.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    p.close();
    p.finish()
}

fn shape_path(l: &Layer) -> Option<Path> {
    let (w, h) = (l.w as f32, l.h as f32);
    match l.kind.as_str() {
        "rect" => rrect(-w / 2.0, -h / 2.0, w, h, l.r as f32),
        "ellipse" => PathBuilder::from_oval(Rect::from_xywh(-w / 2.0, -h / 2.0, w, h)?),
        "tri" => {
            let mut p = PathBuilder::new();
            p.move_to(0.0, -h / 2.0);
            p.line_to(w / 2.0, h / 2.0);
            p.line_to(-w / 2.0, h / 2.0);
            p.close();
            p.finish()
        }
        "star" => {
            let mut p = PathBuilder::new();
            for i in 0..10 {
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                let k = if i % 2 == 1 { 0.45 } else { 1.0 };
                let (x, y) = (a.cos() * w / 2.0 * k, a.sin() * h / 2.0 * k + h * 0.05);
                if i == 0 {
                    p.move_to(x, y);
                } else {
                    p.line_to(x, y);
                }
            }
            p.close();
            p.finish()
        }
        "arrow" => {
            let s = h * 0.42;
            let hl = (w * 0.5).min(h * 0.9);
            let mut p = PathBuilder::new();
            p.move_to(-w / 2.0, -s / 2.0);
            p.line_to(w / 2.0 - hl, -s / 2.0);
            p.line_to(w / 2.0 - hl, -h / 2.0);
            p.line_to(w / 2.0, 0.0);
            p.line_to(w / 2.0 - hl, h / 2.0);
            p.line_to(w / 2.0 - hl, s / 2.0);
            p.line_to(-w / 2.0, s / 2.0);
            p.close();
            p.finish()
        }
        _ => None,
    }
}

/* ---------- one layer ---------- */

fn pad_of(l: &Layer) -> f32 {
    let p = if l.is_text() {
        (if l.st.on { l.st.w } else { 0.0 }) + 6.0
    } else if l.is_image() {
        (if l.ol.on { l.ol.w } else { 0.0 }) + 2.0
    } else if l.kind == "line" {
        l.st.w * 3.0 + 4.0
    } else {
        (if l.st.on { l.st.w } else { 0.0 }) + 3.0
    };
    (p as f32).ceil()
}

fn fill(pm: &mut Pixmap, path: &Path, hex: &str, tf: Transform) {
    pm.fill_path(path, &text::paint(hex, 1.0), FillRule::Winding, tf, None);
}

fn draw_text(pm: &mut Pixmap, l: &Layer, base: Transform) {
    let m = text_metrics(l);
    let (w, h) = (m.w.max(10.0), m.h.max(10.0));
    if l.box_.on {
        if let Some(p) = rrect(-w / 2.0, -h / 2.0, w, h, l.box_.r as f32) {
            fill(pm, &p, &l.box_.c, base);
        }
    }
    let cap = cap_height(&l.font, l.size as f32);
    let ax = match l.align.as_str() {
        "left" => -m.tw / 2.0,
        "right" => m.tw / 2.0,
        _ => 0.0,
    };
    let stroke = Stroke { width: (l.st.w * 2.0) as f32, line_join: LineJoin::Round, miter_limit: 2.0, ..Default::default() };
    for (i, line) in m.shaped.iter().enumerate() {
        let Some(path) = &line.path else { continue };
        let y = -m.th / 2.0 + m.lh * i as f32 + m.lh / 2.0 + cap / 2.0;
        let x = match l.align.as_str() {
            "left" => ax,
            "right" => ax - line.width,
            _ => ax - line.width / 2.0,
        };
        let tf = base.pre_translate(x, y);
        if l.st.on && l.st.w > 0.0 {
            pm.stroke_path(path, &text::paint(&l.st.c, 1.0), &stroke, tf, None);
        }
        pm.fill_path(path, &text::paint(&l.color, 1.0), FillRule::Winding, tf, None);
    }
}

fn draw_line(pm: &mut Pixmap, l: &Layer, base: Transform) {
    let sw = l.st.w as f32;
    let hl = sw * 3.0;
    let w = l.w as f32;
    let paint = text::paint(&l.st.c, 1.0);
    let a = if l.head.a { hl * 0.8 } else { 0.0 };
    let b = if l.head.b { hl * 0.8 } else { 0.0 };
    let mut p = PathBuilder::new();
    p.move_to(-w / 2.0 + a, 0.0);
    p.line_to(w / 2.0 - b, 0.0);
    if let Some(path) = p.finish() {
        pm.stroke_path(&path, &paint, &Stroke { width: sw, line_cap: LineCap::Round, ..Default::default() }, base, None);
    }
    let head = |pm: &mut Pixmap, tx: f32, d: f32| {
        let mut p = PathBuilder::new();
        p.move_to(tx, 0.0);
        p.line_to(tx - d * hl, -hl * 0.75);
        p.line_to(tx - d * hl, hl * 0.75);
        p.close();
        if let Some(path) = p.finish() {
            pm.fill_path(&path, &paint, FillRule::Winding, base, None);
            pm.stroke_path(&path, &paint, &Stroke { width: sw * 0.4, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() }, base, None);
        }
    };
    if l.head.b {
        head(pm, w / 2.0, 1.0);
    }
    if l.head.a {
        head(pm, -w / 2.0, -1.0);
    }
}

/// CSS brightness, contrast and saturate (in that order) on a premultiplied pixmap.
fn adjust(pm: &mut Pixmap, b: f32, c: f32, s: f32) {
    if (b - 1.0).abs() < 1e-3 && (c - 1.0).abs() < 1e-3 && (s - 1.0).abs() < 1e-3 {
        return;
    }
    for p in pm.data_mut().chunks_exact_mut(4) {
        let a = p[3] as f32;
        if a <= 0.0 {
            continue;
        }
        let mut v = [p[0] as f32 / a, p[1] as f32 / a, p[2] as f32 / a];
        for x in &mut v {
            *x = (*x * b).clamp(0.0, 1.0);
            *x = ((*x - 0.5) * c + 0.5).clamp(0.0, 1.0);
        }
        let [r, g, bl] = v;
        let n = [
            (0.213 + 0.787 * s) * r + (0.715 - 0.715 * s) * g + (0.072 - 0.072 * s) * bl,
            (0.213 - 0.213 * s) * r + (0.715 + 0.285 * s) * g + (0.072 - 0.072 * s) * bl,
            (0.213 - 0.213 * s) * r + (0.715 - 0.715 * s) * g + (0.072 + 0.928 * s) * bl,
        ];
        for i in 0..3 {
            p[i] = (n[i].clamp(0.0, 1.0) * a).round() as u8;
        }
    }
}

/// A copy of `src` where every pixel is `hex` with the same opacity.
fn tinted(src: &Pixmap, hex: &str) -> Option<Pixmap> {
    let (r, g, b) = cr_core::util::parse_hex(hex);
    let mut out = Pixmap::new(src.width(), src.height())?;
    for (d, s) in out.data_mut().chunks_exact_mut(4).zip(src.data().chunks_exact(4)) {
        let a = s[3] as u32;
        d.copy_from_slice(&[((r as u32 * a + 127) / 255) as u8, ((g as u32 * a + 127) / 255) as u8, ((b as u32 * a + 127) / 255) as u8, s[3]]);
    }
    Some(out)
}

fn draw_image(pm: &mut Pixmap, l: &Layer, base: Transform, s: f32, photo: Option<&Pixmap>) {
    let Some(img) = photo else { return };
    let (w, h) = (l.w as f32, l.h as f32);
    if w < 1.0 || h < 1.0 {
        return;
    }
    let Some(mut g) = Pixmap::new(pm.width(), pm.height()) else { return };
    let flip = if l.flip { -1.0 } else { 1.0 };
    let tf = base.pre_scale(flip, 1.0).pre_translate(-w / 2.0, -h / 2.0).pre_scale(w / img.width() as f32, h / img.height() as f32);
    g.draw_pixmap(0, 0, img.as_ref(), &PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() }, tf, None);
    adjust(&mut g, (l.fx.b / 100.0) as f32, (l.fx.c / 100.0) as f32, (l.fx.s / 100.0) as f32);
    if l.fx.blur > 0.0 {
        text::blur(&mut g, l.fx.blur as f32 * s);
    }
    if l.r > 0.0 {
        if let (Some(p), Some(mut mask)) = (rrect(-w / 2.0, -h / 2.0, w, h, l.r as f32), Mask::new(pm.width(), pm.height())) {
            mask.fill_path(&p, FillRule::Winding, true, base);
            g.apply_mask(&mask);
        }
    }
    if l.ol.on && l.ol.w > 0.0 {
        if let Some(t) = tinted(&g, &l.ol.c) {
            let n = 24;
            let paint = PixmapPaint::default();
            for i in 0..n {
                let a = i as f32 / n as f32 * std::f32::consts::TAU;
                let r = l.ol.w as f32 * s;
                pm.draw_pixmap(0, 0, t.as_ref(), &paint, Transform::from_translate(a.cos() * r, a.sin() * r), None);
            }
        }
    }
    pm.draw_pixmap(0, 0, g.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
}

/// The layer on its own transparent picture at scale `s`, with room around it for outlines.
pub fn layer_bitmap(l: &Layer, s: f32, photo: Option<&Pixmap>) -> Option<Pixmap> {
    let (w, h) = dims(l);
    let pad = pad_of(l);
    let (cw, ch) = ((w + 2.0 * pad).ceil().max(1.0), (h + 2.0 * pad).ceil().max(1.0));
    let (pw, ph) = ((cw * s).ceil().max(1.0), (ch * s).ceil().max(1.0));
    if pw > 16000.0 || ph > 16000.0 || pw * ph > 120_000_000.0 {
        return None;
    }
    let mut pm = Pixmap::new(pw as u32, ph as u32)?;
    let base = Transform::from_translate(pw / 2.0, ph / 2.0).pre_scale(s, s);
    match l.kind.as_str() {
        "text" => draw_text(&mut pm, l, base),
        "image" => draw_image(&mut pm, l, base, s, photo),
        "line" => draw_line(&mut pm, l, base),
        _ => {
            if let Some(p) = shape_path(l) {
                if l.fill.on {
                    fill(&mut pm, &p, &l.fill.c, base);
                }
                if l.st.on && l.st.w > 0.0 {
                    pm.stroke_path(&p, &text::paint(&l.st.c, 1.0), &Stroke { width: l.st.w as f32, line_join: LineJoin::Round, ..Default::default() }, base, None);
                }
            }
        }
    }
    Some(pm)
}

/* ---------- the document ---------- */

#[derive(Default)]
pub struct LayerCache {
    map: HashMap<String, (String, Arc<Pixmap>)>,
}
impl LayerCache {
    pub fn clear(&mut self) {
        self.map.clear();
    }
}

fn cache_key(l: &Layer, s: f32, photo: Option<&Arc<Pixmap>>) -> String {
    let mut c = l.clone();
    c.id.clear();
    c.x = 0.0;
    c.y = 0.0;
    c.rot = 0.0;
    c.opacity = 1.0;
    c.blend = "source-over".into();
    c.sh = Default::default();
    c.hidden = false;
    c.locked = false;
    format!("{s:.4}|{}|{}", photo.map(|p| Arc::as_ptr(p) as usize).unwrap_or(0), serde_json::to_string(&c).unwrap_or_default())
}

fn blend_of(b: &str) -> BlendMode {
    match b {
        "multiply" => BlendMode::Multiply,
        "screen" => BlendMode::Screen,
        "overlay" => BlendMode::Overlay,
        "lighten" => BlendMode::Lighten,
        "color-dodge" => BlendMode::ColorDodge,
        _ => BlendMode::SourceOver,
    }
}

fn paint_bg(pm: &mut Pixmap, bg: &Bg, cw: f32, ch: f32, s: f32) {
    let stops = || vec![GradientStop::new(0.0, text::color(&bg.c1, 1.0)), GradientStop::new(1.0, text::color(&bg.c2, 1.0))];
    let ts = Transform::from_scale(s, s);
    let shader = match bg.mode.as_str() {
        "linear" => {
            let a = (bg.angle as f32).to_radians();
            let (dx, dy) = (a.cos() * cw / 2.0, a.sin() * ch / 2.0);
            LinearGradient::new(Point::from_xy(cw / 2.0 - dx, ch / 2.0 - dy), Point::from_xy(cw / 2.0 + dx, ch / 2.0 + dy), stops(), SpreadMode::Pad, ts)
        }
        "radial" => RadialGradient::new(Point::from_xy(cw / 2.0, ch / 2.0), 0.0, Point::from_xy(cw / 2.0, ch / 2.0), cw * 0.62, stops(), SpreadMode::Pad, ts),
        _ => None,
    };
    let mut paint = Paint::default();
    match shader {
        Some(sh) => paint.shader = sh,
        None => paint.set_color(text::color(&bg.c1, 1.0)),
    }
    if let Some(r) = Rect::from_xywh(0.0, 0.0, pm.width() as f32, pm.height() as f32) {
        pm.fill_rect(r, &paint, Transform::identity(), None);
    }
}

/// Where `bmp` lands: its centre at the layer's position, turned by its angle.
fn place_transform(l: &Layer, bmp: &Pixmap, s: f32) -> Transform {
    let (bw, bh) = (bmp.width() as f32, bmp.height() as f32);
    if l.rot.abs() < 1e-6 {
        // Straight layers sit on whole pixels so text and edges stay sharp.
        Transform::from_translate((l.x as f32 * s - bw / 2.0).round(), (l.y as f32 * s - bh / 2.0).round())
    } else {
        Transform::from_translate(l.x as f32 * s, l.y as f32 * s).pre_rotate(l.rot as f32).pre_translate(-bw / 2.0, -bh / 2.0)
    }
}

fn place(pm: &mut Pixmap, bmp: &Pixmap, l: &Layer, s: f32) {
    let t = place_transform(l, bmp, s);
    let (bw, bh) = (bmp.width() as f32, bmp.height() as f32);
    let mut pts = [Point::from_xy(0.0, 0.0), Point::from_xy(bw, 0.0), Point::from_xy(bw, bh), Point::from_xy(0.0, bh)];
    t.map_points(&mut pts);
    let (x0, x1) = (pts.iter().map(|p| p.x).fold(f32::MAX, f32::min), pts.iter().map(|p| p.x).fold(f32::MIN, f32::max));
    let (y0, y1) = (pts.iter().map(|p| p.y).fold(f32::MAX, f32::min), pts.iter().map(|p| p.y).fold(f32::MIN, f32::max));
    let (mw, mh) = (pm.width() as f32, pm.height() as f32);
    if x1 < 0.0 && !l.sh.on || y1 < 0.0 && !l.sh.on || x0 > mw && !l.sh.on || y0 > mh && !l.sh.on {
        return;
    }
    let opacity = l.opacity.clamp(0.0, 1.0) as f32;
    let blend = blend_of(&l.blend);
    let q = if l.rot.abs() < 1e-6 { FilterQuality::Nearest } else { FilterQuality::Bilinear };
    if l.sh.on && l.sh.a > 0.0 {
        let sigma = (l.sh.blur as f32 * s / 2.0).max(0.0);
        let (dx, dy) = ((l.sh.x as f32 * s).round(), (l.sh.y as f32 * s).round());
        let pad = (sigma * 3.0).ceil() + 2.0;
        // The part of the layer whose shadow can land on the picture.
        let rx0 = (x0 - pad).max(-dx - pad).floor();
        let ry0 = (y0 - pad).max(-dy - pad).floor();
        let rx1 = (x1 + pad).min(mw - dx + pad).ceil();
        let ry1 = (y1 + pad).min(mh - dy + pad).ceil();
        if rx1 > rx0 && ry1 > ry0 && (rx1 - rx0) * (ry1 - ry0) < 120_000_000.0 {
            if let Some(mut tmp) = Pixmap::new((rx1 - rx0) as u32, (ry1 - ry0) as u32) {
                tmp.draw_pixmap(0, 0, bmp.as_ref(), &PixmapPaint { quality: q, ..Default::default() }, t.post_translate(-rx0, -ry0), None);
                if let Some(mut sh) = tinted(&tmp, &l.sh.c) {
                    text::blur(&mut sh, sigma);
                    let pp = PixmapPaint { opacity: (l.sh.a as f32 * opacity).clamp(0.0, 1.0), blend_mode: blend, quality: FilterQuality::Nearest };
                    pm.draw_pixmap((rx0 + dx) as i32, (ry0 + dy) as i32, sh.as_ref(), &pp, Transform::identity(), None);
                }
            }
        }
    }
    pm.draw_pixmap(0, 0, bmp.as_ref(), &PixmapPaint { opacity, blend_mode: blend, quality: q }, t, None);
}

/// Paints the document onto `pm`, which is the document at scale `s`.
pub fn paint_doc(pm: &mut Pixmap, doc: &ThumbDoc, s: f32, photo: PhotoFn, mut cache: Option<&mut LayerCache>) {
    let (cw, ch) = doc.sizef();
    paint_bg(pm, &doc.bg, cw as f32, ch as f32, s);
    let mut seen: Vec<&str> = vec![];
    for l in &doc.layers {
        if l.hidden {
            continue;
        }
        let ph = if l.is_image() { l.src.as_deref().and_then(photo) } else { None };
        let key = cache.as_ref().map(|_| cache_key(l, s, ph.as_ref()));
        seen.push(&l.id);
        let bmp: Arc<Pixmap> = match (&mut cache, &key) {
            (Some(c), Some(k)) => match c.map.get(&l.id) {
                Some((ck, b)) if ck == k => b.clone(),
                _ => match layer_bitmap(l, s, ph.as_deref()) {
                    Some(b) => {
                        let b = Arc::new(b);
                        c.map.insert(l.id.clone(), (k.clone(), b.clone()));
                        b
                    }
                    None => continue,
                },
            },
            _ => match layer_bitmap(l, s, ph.as_deref()) {
                Some(b) => Arc::new(b),
                None => continue,
            },
        };
        place(pm, &bmp, l, s);
    }
    if let Some(c) = cache {
        c.map.retain(|k, _| seen.contains(&k.as_str()));
    }
}

/// The document at scale `s` (1 = 1280x720 or 1080x1920).
pub fn render_doc(doc: &ThumbDoc, s: f32, photo: PhotoFn, cache: Option<&mut LayerCache>) -> Option<Pixmap> {
    let (w, h) = doc.sizef();
    let mut pm = Pixmap::new(((w as f32 * s).round() as u32).max(1), ((h as f32 * s).round() as u32).max(1))?;
    paint_doc(&mut pm, doc, s, photo, cache);
    Some(pm)
}

/// Sources of the visible photo layers and how many px their long side needs at scale `s`.
pub fn photo_needs(doc: &ThumbDoc, s: f32) -> Vec<(String, u32)> {
    let mut v: Vec<(String, u32)> = vec![];
    for l in doc.layers.iter().filter(|l| l.is_image() && !l.hidden) {
        let Some(src) = &l.src else { continue };
        let need = (l.w.max(l.h) as f32 * s).ceil() as u32 + 2;
        match v.iter_mut().find(|(k, _)| k == src) {
            Some(e) => e.1 = e.1.max(need),
            None => v.push((src.clone(), need)),
        }
    }
    v
}
