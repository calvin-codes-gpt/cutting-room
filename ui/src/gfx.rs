//! Pictures that bypass egui: video frames, previews and thumbnails are copied straight into the window's
//! pixel buffer before egui's own drawing is blended on top. No textures, no GPU.
//!
//! A screen calls [`show`] with a rect and a [`Frame`]; after egui has drawn, the window copies the frame there.
//! Anything egui draws over that rect (menus, dialogs, outlines) still lands on top, as long as the screen
//! does not paint an opaque fill over the rect itself.

use egui::{Pos2, Rect};
use std::cell::RefCell;
use std::sync::Arc;

/// Pixels in the window's order: B, G, R, A per pixel, rows top to bottom.
#[derive(Clone, Default)]
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub px: Vec<[u8; 4]>,
}
impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Frame({}x{})", self.w, self.h)
    }
}

impl Frame {
    pub fn new(w: u32, h: u32, fill: [u8; 4]) -> Self {
        Frame { w, h, px: vec![fill; (w * h) as usize] }
    }
    pub fn black(w: u32, h: u32) -> Self {
        Self::new(w, h, [0, 0, 0, 255])
    }
    /// From raw BGRA bytes (FFmpeg's -pix_fmt bgra).
    pub fn from_bgra(w: u32, h: u32, bytes: &[u8]) -> Self {
        Frame { w, h, px: bytemuck::cast_slice(bytes).to_vec() }
    }
    /// From a tiny-skia pixmap (premultiplied RGBA), composited over `bg`.
    pub fn from_pixmap(pm: &tiny_skia::Pixmap, bg: [u8; 3]) -> Self {
        let px = pm
            .pixels()
            .iter()
            .map(|p| {
                let a = p.alpha() as u32;
                let o = |c: u8, b: u8| (c as u32 + b as u32 * (255 - a) / 255).min(255) as u8;
                [o(p.blue(), bg[2]), o(p.green(), bg[1]), o(p.red(), bg[0]), 255]
            })
            .collect();
        Frame { w: pm.width(), h: pm.height(), px }
    }
    /// Into a tiny-skia pixmap (opaque), for drawing on.
    pub fn to_pixmap(&self) -> Option<tiny_skia::Pixmap> {
        let mut pm = tiny_skia::Pixmap::new(self.w, self.h)?;
        for (d, s) in pm.data_mut().chunks_exact_mut(4).zip(&self.px) {
            d.copy_from_slice(&[s[2], s[1], s[0], 255]);
        }
        Some(pm)
    }
    /// A resized copy (bilinear).
    pub fn scaled(&self, w: u32, h: u32) -> Frame {
        if w == self.w && h == self.h {
            return self.clone();
        }
        let mut out = Frame::black(w.max(1), h.max(1));
        if self.w == 0 || self.h == 0 {
            return out;
        }
        let (sx, sy) = (self.w as f32 / w as f32, self.h as f32 / h as f32);
        for y in 0..h {
            let fy = ((y as f32 + 0.5) * sy - 0.5).max(0.0);
            let y0 = (fy as u32).min(self.h - 1);
            let y1 = (y0 + 1).min(self.h - 1);
            let ty = fy - y0 as f32;
            for x in 0..w {
                let fx = ((x as f32 + 0.5) * sx - 0.5).max(0.0);
                let x0 = (fx as u32).min(self.w - 1);
                let x1 = (x0 + 1).min(self.w - 1);
                let tx = fx - x0 as f32;
                let g = |xx: u32, yy: u32| self.px[(yy * self.w + xx) as usize];
                let (a, b, c, d) = (g(x0, y0), g(x1, y0), g(x0, y1), g(x1, y1));
                let mut p = [0u8; 4];
                for i in 0..4 {
                    let top = a[i] as f32 * (1.0 - tx) + b[i] as f32 * tx;
                    let bot = c[i] as f32 * (1.0 - tx) + d[i] as f32 * tx;
                    p[i] = (top * (1.0 - ty) + bot * ty).round() as u8;
                }
                out.px[(y * w + x) as usize] = p;
            }
        }
        out
    }
    /// Multiplies colour by `g` (a fade to black).
    pub fn darken(&mut self, g: f32) {
        if g >= 0.999 {
            return;
        }
        let m = (g.clamp(0.0, 1.0) * 256.0) as u32;
        for p in &mut self.px {
            for c in &mut p[..3] {
                *c = ((*c as u32 * m) >> 8) as u8;
            }
        }
    }
    /// Blends a premultiplied RGBA image (same size) on top, at `alpha`.
    pub fn blend_premul_rgba(&mut self, src: &[u8], alpha: f32) {
        let am = (alpha.clamp(0.0, 1.0) * 256.0) as u32;
        if am == 0 || src.len() != self.px.len() * 4 {
            return;
        }
        for (d, s) in self.px.iter_mut().zip(src.chunks_exact(4)) {
            let sa = (s[3] as u32 * am) >> 8;
            if sa == 0 {
                continue;
            }
            let inv = 255 - sa;
            let ch = |sc: u8, dc: u8| (((sc as u32 * am) >> 8) + dc as u32 * inv / 255).min(255) as u8;
            *d = [ch(s[2], d[0]), ch(s[1], d[1]), ch(s[0], d[2]), 255];
        }
    }
    pub fn bytes(&self) -> usize {
        self.px.len() * 4
    }
}

/// One picture to copy into the window this frame.
pub struct Blit {
    /// Where, in egui points.
    pub rect: Rect,
    /// What is visible of it (the clip rect of the ui that showed it).
    pub clip: Rect,
    pub frame: Arc<Frame>,
}

thread_local! {
    static BLITS: RefCell<Vec<Blit>> = const { RefCell::new(Vec::new()) };
}

/// Shows `frame` in `rect` (points). The frame is stretched to the rect's pixel size if it differs.
pub fn show(ui: &egui::Ui, rect: Rect, frame: &Arc<Frame>) {
    let clip = ui.clip_rect().intersect(rect);
    if clip.is_negative() || frame.w == 0 {
        return;
    }
    BLITS.with(|b| b.borrow_mut().push(Blit { rect, clip, frame: frame.clone() }));
}

/// The pixel size a rect has on screen: frames made at this size are copied without scaling.
pub fn px_size(ctx: &egui::Context, rect: Rect) -> (u32, u32) {
    let ppp = ctx.pixels_per_point();
    ((rect.width() * ppp).round().max(2.0) as u32, (rect.height() * ppp).round().max(2.0) as u32)
}

/// A rect of size (w, h) fitted inside `outer`, centred, keeping its shape.
pub fn fit(outer: Rect, w: f32, h: f32) -> Rect {
    if w <= 0.0 || h <= 0.0 {
        return outer;
    }
    let s = (outer.width() / w).min(outer.height() / h);
    Rect::from_center_size(outer.center(), egui::vec2(w * s, h * s))
}

pub fn take() -> Vec<Blit> {
    BLITS.with(|b| std::mem::take(&mut *b.borrow_mut()))
}

/// Copies queued pictures into the window buffer (BGRA rows of `width`).
pub fn draw_all(buf: &mut [[u8; 4]], width: usize, height: usize, ppp: f32, blits: &[Blit]) {
    for b in blits {
        let r = Rect::from_min_max(Pos2::new((b.rect.min.x * ppp).round(), (b.rect.min.y * ppp).round()), Pos2::new((b.rect.max.x * ppp).round(), (b.rect.max.y * ppp).round()));
        let c = Rect::from_min_max(Pos2::new((b.clip.min.x * ppp).round(), (b.clip.min.y * ppp).round()), Pos2::new((b.clip.max.x * ppp).round(), (b.clip.max.y * ppp).round()));
        let (rw, rh) = (r.width().max(1.0), r.height().max(1.0));
        let x0 = c.min.x.max(0.0) as usize;
        let y0 = c.min.y.max(0.0) as usize;
        let x1 = (c.max.x as usize).min(width);
        let y1 = (c.max.y as usize).min(height);
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        let f = &b.frame;
        let same = (rw as u32 == f.w) && (rh as u32 == f.h);
        let (sx, sy) = (f.w as f32 / rw, f.h as f32 / rh);
        for y in y0..y1 {
            let fy = if same { y as i64 - r.min.y as i64 } else { (((y as f32 - r.min.y) + 0.5) * sy) as i64 };
            if fy < 0 || fy >= f.h as i64 {
                continue;
            }
            let row = &mut buf[y * width..y * width + width];
            if same {
                let fx0 = x0 as i64 - r.min.x as i64;
                let fx1 = x1 as i64 - r.min.x as i64;
                if fx0 < 0 || fx1 > f.w as i64 {
                    continue;
                }
                let src = &f.px[(fy as usize * f.w as usize + fx0 as usize)..(fy as usize * f.w as usize + fx1 as usize)];
                row[x0..x1].copy_from_slice(src);
            } else {
                for x in x0..x1 {
                    let fx = (((x as f32 - r.min.x) + 0.5) * sx) as i64;
                    if fx >= 0 && fx < f.w as i64 {
                        row[x] = f.px[fy as usize * f.w as usize + fx as usize];
                    }
                }
            }
        }
    }
}

/* ---------- background fills under pictures ---------- */

/// A flat colour put into the window buffer before pictures and egui. Panels that hold pictures use this
/// for their background instead of an egui fill (which would cover the pictures).
pub struct Fill {
    pub rect: Rect,
    pub clip: Rect,
    pub color: egui::Color32,
    pub radius: f32,
}

thread_local! {
    static FILLS: RefCell<Vec<Fill>> = const { RefCell::new(Vec::new()) };
}

/// Fills `rect` (points) with `color` under everything egui draws, with rounded corners of `radius`.
pub fn fill(ui: &egui::Ui, rect: Rect, color: egui::Color32, radius: f32) {
    let clip = ui.clip_rect().intersect(rect);
    if clip.is_negative() {
        return;
    }
    FILLS.with(|f| f.borrow_mut().push(Fill { rect, clip, color, radius }));
}

/// Holds a place in the fill order for a background whose size is known only
/// after its contents are laid out; fill it in with [`fill_slot`].
pub fn reserve_fill() -> usize {
    FILLS.with(|f| {
        let mut f = f.borrow_mut();
        f.push(Fill { rect: Rect::NOTHING, clip: Rect::NOTHING, color: egui::Color32::TRANSPARENT, radius: 0.0 });
        f.len() - 1
    })
}
pub fn fill_slot(ui: &egui::Ui, slot: usize, rect: Rect, color: egui::Color32, radius: f32) {
    let clip = ui.clip_rect().intersect(rect);
    if clip.is_negative() {
        return;
    }
    FILLS.with(|f| {
        if let Some(s) = f.borrow_mut().get_mut(slot) {
            *s = Fill { rect, clip, color, radius };
        }
    });
}

/// Like [`show`], but also cut to `clip` (points).
pub fn show_clipped(ui: &egui::Ui, rect: Rect, clip: Rect, frame: &Arc<Frame>) {
    let clip = ui.clip_rect().intersect(rect).intersect(clip);
    if clip.is_negative() || frame.w == 0 {
        return;
    }
    BLITS.with(|b| b.borrow_mut().push(Blit { rect, clip, frame: frame.clone() }));
}

pub fn take_fills() -> Vec<Fill> {
    FILLS.with(|f| std::mem::take(&mut *f.borrow_mut()))
}

/// Paints queued fills into the window buffer (BGRA rows of `width`).
pub fn draw_fills(buf: &mut [[u8; 4]], width: usize, height: usize, ppp: f32, fills: &[Fill]) {
    for f in fills {
        if f.color.a() == 0 || f.clip.is_negative() {
            continue;
        }
        let r = Rect::from_min_max(Pos2::new(f.rect.min.x * ppp, f.rect.min.y * ppp), Pos2::new(f.rect.max.x * ppp, f.rect.max.y * ppp));
        let x0 = (f.clip.min.x * ppp).round().max(0.0) as usize;
        let y0 = (f.clip.min.y * ppp).round().max(0.0) as usize;
        let x1 = ((f.clip.max.x * ppp).round() as usize).min(width);
        let y1 = ((f.clip.max.y * ppp).round() as usize).min(height);
        let px = [f.color.b(), f.color.g(), f.color.r(), 255];
        let rad = f.radius * ppp;
        for y in y0..y1 {
            let row = &mut buf[y * width..y * width + width];
            let fy = y as f32 + 0.5;
            if rad <= 0.5 || (fy >= r.min.y + rad && fy <= r.max.y - rad) {
                if x1 > x0 {
                    row[x0..x1].fill(px);
                }
                continue;
            }
            for (x, p) in row.iter_mut().enumerate().take(x1).skip(x0) {
                let fx = x as f32 + 0.5;
                let cx = if fx < r.min.x + rad { r.min.x + rad } else if fx > r.max.x - rad { r.max.x - rad } else { fx };
                let cy = if fy < r.min.y + rad { r.min.y + rad } else { r.max.y - rad };
                if (fx - cx).powi(2) + (fy - cy).powi(2) <= rad * rad {
                    *p = px;
                }
            }
        }
    }
}
