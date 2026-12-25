//! The YouTube preview pages (home grid, search, up next, phone feeds, Shorts shelves, size test), drawn as
//! one picture with tiny-skia: your thumbnail among made-up neighbours, with your title, channel and
//! time stamp. Measurements follow the old page styles (`.yt` in app.css).

use cr_core::text;
use std::sync::Arc;
use tiny_skia::{Color, FillRule, FilterQuality, Paint, Path, PathBuilder, Pattern, Pixmap, PixmapPaint, Rect, SpreadMode, Stroke, Transform};

use crate::render::rrect;

/// One video as the pages show it.
#[derive(Clone)]
pub struct Card {
    pub me: bool,
    pub title: String,
    pub channel: String,
    pub views: String,
    pub age: String,
    pub dur: String,
    pub thumb: Option<Arc<Pixmap>>,
    pub avatar: Option<Arc<Pixmap>>,
    pub avc: String,
    pub avt: String,
    pub desc: String,
}
impl Card {
    fn meta(&self) -> String {
        [self.views.as_str(), self.age.as_str()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" • ")
    }
}

#[derive(Clone)]
pub struct Opts {
    pub layout: String,
    pub dark: bool,
    pub hl: bool,
    pub blur: bool,
    pub grey: bool,
    /// The video title, shown in the search box of the search pages.
    pub title: String,
}

struct Th {
    bg: Color,
    t: Color,
    m: Color,
    c: Color,
    ch: Color,
}
fn theme(dark: bool) -> Th {
    let h = |s: &str| text::color(s, 1.0);
    if dark {
        Th { bg: h("#0f0f0f"), t: h("#f1f1f1"), m: h("#aaaaaa"), c: h("#272727"), ch: h("#272727") }
    } else {
        Th { bg: h("#ffffff"), t: h("#0f0f0f"), m: h("#606060"), c: h("#e5e5e5"), ch: h("#f2f2f2") }
    }
}

const REG: &str = "Inter 400";
const MED: &str = "Inter 600";
const BOLD: &str = "Inter";

fn wrap(font: &str, size: f32, s: &str, maxw: f32, max_lines: usize) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    let mut cur = String::new();
    let mut words = s.split_whitespace().peekable();
    while let Some(w) = words.next() {
        let t = if cur.is_empty() { w.to_string() } else { format!("{cur} {w}") };
        if text::measure(font, size, &t, 0.0) <= maxw || cur.is_empty() {
            cur = t;
        } else {
            lines.push(std::mem::take(&mut cur));
            if lines.len() == max_lines {
                break;
            }
            cur = w.to_string();
        }
        if words.peek().is_none() {
            lines.push(std::mem::take(&mut cur));
        }
    }
    if lines.len() > max_lines || (lines.len() == max_lines && !cur.is_empty()) {
        lines.truncate(max_lines);
    }
    // More text than fits: end the last line with an ellipsis.
    let used: usize = lines.iter().map(|l| l.split_whitespace().count()).sum();
    if max_lines > 0 && lines.len() == max_lines && used < s.split_whitespace().count() {
        let mut l = lines.pop().unwrap();
        while !l.is_empty() && text::measure(font, size, &format!("{l}…"), 0.0) > maxw {
            l.pop();
        }
        lines.push(format!("{}…", l.trim_end()));
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// A drawing surface in page units; with no pixmap it only measures.
struct Cv {
    pm: Option<Pixmap>,
    s: f32,
    th: Th,
}

fn solid(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(c);
    p.anti_alias = true;
    p
}

impl Cv {
    fn tf(&self) -> Transform {
        Transform::from_scale(self.s, self.s)
    }
    fn fill_path(&mut self, p: &Path, c: Color) {
        let tf = self.tf();
        if let Some(pm) = &mut self.pm {
            pm.fill_path(p, &solid(c), FillRule::Winding, tf, None);
        }
    }
    fn rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
        if self.pm.is_none() {
            return;
        }
        if let Some(p) = rrect(x, y, w, h, r) {
            self.fill_path(&p, c);
        }
    }
    fn rrect_line(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, lw: f32, c: Color) {
        let tf = self.tf();
        if let (Some(pm), Some(p)) = (&mut self.pm, rrect(x, y, w, h, r)) {
            pm.stroke_path(&p, &solid(c), &Stroke { width: lw, ..Default::default() }, tf, None);
        }
    }
    fn circle(&mut self, cx: f32, cy: f32, r: f32, c: Color) {
        if let Some(p) = PathBuilder::from_circle(cx, cy, r) {
            self.fill_path(&p, c);
        }
    }
    /// Draws one line of text in a line box of height `lh` whose top is `top`. Returns its width.
    fn text(&mut self, x: f32, top: f32, lh: f32, font: &str, size: f32, c: Color, s: &str) -> f32 {
        let l = text::line(font, size, s, 0.0);
        let f = text::face(font);
        let u = f.units_per_em() as f32;
        let (asc, desc) = (f.ascender() as f32 / u * size, f.descender() as f32 / u * size);
        let base = top + (lh - (asc - desc)) / 2.0 + asc;
        let tf = self.tf().pre_translate(x, base);
        if let (Some(pm), Some(p)) = (&mut self.pm, &l.path) {
            pm.fill_path(p, &solid(c), FillRule::Winding, tf, None);
        }
        l.width
    }
    /// Wrapped text (at most `max` lines); returns the height used.
    fn para(&mut self, x: f32, y: f32, w: f32, lh: f32, font: &str, size: f32, c: Color, s: &str, max: usize) -> f32 {
        let lines = wrap(font, size, s, w, max);
        for (i, l) in lines.iter().enumerate() {
            self.text(x, y + i as f32 * lh, lh, font, size, c, l);
        }
        lines.len() as f32 * lh
    }
    fn lines(font: &str, size: f32, s: &str, w: f32, max: usize) -> usize {
        wrap(font, size, s, w, max).len()
    }
    /// A picture covering a rounded box, with the squint and greyscale tests applied.
    fn picture(&mut self, im: Option<&Arc<Pixmap>>, x: f32, y: f32, w: f32, h: f32, r: f32, o: &Opts) {
        let s = self.s;
        let bg = self.th.c;
        self.rrect(x, y, w, h, r, bg);
        let (Some(pm), Some(im)) = (&mut self.pm, im) else { return };
        let (pw, ph) = ((w * s).ceil().max(1.0), (h * s).ceil().max(1.0));
        let Some(mut tmp) = Pixmap::new(pw as u32, ph as u32) else { return };
        let k = (pw / im.width() as f32).max(ph / im.height() as f32);
        let (dw, dh) = (im.width() as f32 * k, im.height() as f32 * k);
        tmp.draw_pixmap(0, 0, Pixmap::as_ref(im), &PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() }, Transform::from_translate((pw - dw) / 2.0, (ph - dh) / 2.0).pre_scale(k, k), None);
        if o.grey {
            for p in tmp.data_mut().chunks_exact_mut(4) {
                let g = (p[0] as f32 * 0.2126 + p[1] as f32 * 0.7152 + p[2] as f32 * 0.0722).round() as u8;
                p[0] = g;
                p[1] = g;
                p[2] = g;
            }
        }
        if o.blur {
            text::blur(&mut tmp, 2.5 * s);
        }
        if let Some(path) = rrect(0.0, 0.0, pw, ph, r * s) {
            let paint = Paint { shader: Pattern::new(tmp.as_ref(), SpreadMode::Pad, FilterQuality::Nearest, 1.0, Transform::identity()), anti_alias: true, ..Default::default() };
            pm.fill_path(&path, &paint, FillRule::Winding, Transform::from_translate(x * s, y * s), None);
        }
    }
    fn avatar(&mut self, x: f32, y: f32, d: f32, c: &Card) {
        let s = self.s;
        let r = d / 2.0;
        if let Some(im) = &c.avatar {
            self.circle(x + r, y + r, r, self.th.c);
            if let (Some(pm), Some(path)) = (&mut self.pm, PathBuilder::from_circle(r * s, r * s, r * s)) {
                let k = d * s / im.width().min(im.height()) as f32;
                let paint = Paint { shader: Pattern::new(Pixmap::as_ref(im), SpreadMode::Pad, FilterQuality::Bilinear, 1.0, Transform::from_scale(k, k)), anti_alias: true, ..Default::default() };
                pm.fill_path(&path, &paint, FillRule::Winding, Transform::from_translate(x * s, y * s), None);
            }
            return;
        }
        self.circle(x + r, y + r, r, text::color(&c.avc, 1.0));
        let letter = c.channel.trim().chars().next().map(|ch| ch.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
        let size = (d * 0.45).round();
        let w = text::measure(MED, size, &letter, 0.0);
        self.text(x + r - w / 2.0, y, d, MED, size, text::color(&c.avt, 1.0), &letter);
    }
    /// A 16:9 thumbnail with its time stamp; outlined when it is yours and "Highlight mine" is on.
    fn thumb_h(&mut self, c: &Card, x: f32, y: f32, w: f32, r: f32, o: &Opts) -> f32 {
        let h = w * 9.0 / 16.0;
        self.picture(c.thumb.as_ref(), x, y, w, h, r, o);
        if !c.dur.is_empty() {
            let tw = text::measure(MED, 12.0, &c.dur, 0.0);
            let (bw, bh) = (tw + 8.0, 18.0);
            let (bx, by) = (x + w - 6.0 - bw, y + h - 6.0 - bh);
            self.rrect(bx, by, bw, bh, 4.0, Color::from_rgba(0.0, 0.0, 0.0, 0.8).unwrap());
            self.text(bx + 4.0, by, bh, MED, 12.0, Color::WHITE, &c.dur);
        }
        if c.me && o.hl {
            self.rrect_line(x - 4.5, y - 4.5, w + 9.0, h + 9.0, r + 4.5, 3.0, text::color("#ffd23f", 1.0));
        }
        h
    }
    fn thumb_v(&mut self, c: &Card, x: f32, y: f32, w: f32, o: &Opts) -> f32 {
        let h = w * 16.0 / 9.0;
        self.picture(c.thumb.as_ref(), x, y, w, h, 12.0, o);
        if c.me && o.hl {
            self.rrect_line(x - 4.5, y - 4.5, w + 9.0, h + 9.0, 16.5, 3.0, text::color("#ffd23f", 1.0));
        }
        h
    }
    fn chips(&mut self, x: f32, y: f32, w: f32, items: &[&str]) {
        let mut cx = x;
        for (i, t) in items.iter().enumerate() {
            let tw = text::measure(MED, 14.0, t, 0.0);
            if cx + tw + 24.0 > x + w + 0.5 {
                break;
            }
            let (bg, fg) = if i == 0 { (self.th.t, self.th.bg) } else { (self.th.ch, self.th.t) };
            self.rrect(cx, y, tw + 24.0, 32.0, 8.0, bg);
            self.text(cx + 12.0, y + 6.0, 20.0, MED, 14.0, fg, t);
            cx += tw + 24.0 + 12.0;
        }
    }
    /// The top bar: menu, search box, account. Returns its height.
    fn ybar(&mut self, x: f32, y: f32, w: f32, q: Option<&str>, phone: bool) -> f32 {
        let (h, pad) = if phone { (48.0, 12.0) } else { (56.0, 16.0) };
        let cy = y + h / 2.0;
        let t = self.th.t;
        let ink = |cv: &mut Cv, yy: f32| cv.rrect(x + pad, yy, 22.0, 2.0, 0.0, t);
        ink(self, cy - 7.0);
        ink(self, cy - 1.0);
        ink(self, cy + 5.0);
        let avail = w - 2.0 * pad - 22.0 - 32.0 - 32.0;
        let sbw = avail.min(560.0);
        let sx = x + pad + 22.0 + 16.0 + (avail - sbw) / 2.0;
        let (c, m) = (self.th.c, self.th.m);
        self.rrect_line(sx + 0.5, cy - 19.5, sbw - 1.0, 39.0, 19.5, 1.0, c);
        let label = q.filter(|s| !s.is_empty()).unwrap_or("Search");
        let shown = wrap(REG, 14.0, label, sbw - 32.0, 1).remove(0);
        self.text(sx + 16.0, cy - 10.0, 20.0, REG, 14.0, m, &shown);
        self.circle(x + w - pad - 16.0, cy, 16.0, c);
        h
    }
}

fn text_of(c: &Card, o: &Opts) -> (String, String) {
    let _ = o;
    (c.title.clone(), c.meta())
}

/* ---------- the pages: each draws into `cv` and returns its height ---------- */

fn home_card(cv: &mut Cv, c: &Card, x: f32, y: f32, w: f32, o: &Opts) -> f32 {
    let h = cv.thumb_h(c, x, y, w, 12.0, o);
    let iy = y + h + 12.0;
    cv.avatar(x, iy, 36.0, c);
    let tx = x + 48.0;
    let tw = w - 48.0;
    let (t, m) = (cv.th.t, cv.th.m);
    let th = cv.para(tx, iy, tw, 22.0, MED, 16.0, t, &c.title, 2);
    cv.text(tx, iy + th + 4.0, 20.0, REG, 14.0, m, &c.channel);
    cv.text(tx, iy + th + 24.0, 20.0, REG, 14.0, m, &c.meta());
    h + 12.0 + (th + 44.0).max(36.0)
}
fn home_card_h(c: &Card, w: f32) -> f32 {
    let th = Cv::lines(MED, 16.0, &c.title, w - 48.0, 2) as f32 * 22.0;
    w * 9.0 / 16.0 + 12.0 + (th + 44.0).max(36.0)
}

fn grid(cv: &mut Cv, cards: &[&Card], x: f32, y: f32, w: f32, o: &Opts) -> f32 {
    let col = (w - 48.0) / 4.0;
    let mut cy = y;
    for row in cards.chunks(4) {
        let rh = row.iter().map(|c| home_card_h(c, col)).fold(0.0, f32::max);
        for (i, c) in row.iter().enumerate() {
            home_card(cv, c, x + i as f32 * (col + 16.0), cy, col, o);
        }
        cy += rh + 40.0;
    }
    cy - 40.0 - y
}

const CHIPS_HOME: [&str; 8] = ["All", "Music", "AI", "Podcasts", "Technology", "Mixes", "Live", "Recently uploaded"];

fn page_home(cv: &mut Cv, l: &[Card], o: &Opts) -> (f32, f32) {
    let w = 1400.0;
    let mut y = cv.ybar(0.0, 0.0, w, None, false);
    y += 12.0;
    cv.chips(24.0, y, w - 48.0, &CHIPS_HOME);
    y += 32.0 + 24.0;
    let refs: Vec<&Card> = l.iter().collect();
    y += grid(cv, &refs, 24.0, y, w - 48.0 + 0.0, o);
    (w, y + 32.0)
}

fn page_search(cv: &mut Cv, l: &[Card], o: &Opts) -> (f32, f32) {
    let w = 1280.0;
    let mut y = cv.ybar(0.0, 0.0, w, Some(&o.title), false);
    y += 12.0;
    cv.chips(24.0, y, w - 48.0, &["All", "Videos", "Shorts", "Unwatched", "Recently uploaded"]);
    y += 32.0 + 24.0;
    let (t, m) = (cv.th.t, cv.th.m);
    let tx = 24.0 + 360.0 + 16.0;
    let tw = w - 24.0 - tx;
    for c in l {
        let th = cv.thumb_h(c, 24.0, y, 360.0, 12.0, o);
        let mut ty = y;
        ty += cv.para(tx, ty, tw, 26.0, REG, 18.0, t, &c.title, 2);
        cv.text(tx, ty, 18.0, REG, 12.0, m, &c.meta());
        ty += 18.0 + 12.0;
        cv.avatar(tx, ty, 24.0, c);
        cv.text(tx + 32.0, ty, 24.0, REG, 12.0, m, &c.channel);
        ty += 24.0 + 12.0;
        if !c.desc.is_empty() {
            ty += cv.para(tx, ty, tw, 18.0, REG, 12.0, m, &c.desc, 3);
        }
        y += th.max(ty - y) + 16.0;
    }
    (w, y + 32.0 - 16.0)
}

fn page_upnext(cv: &mut Cv, l: &[Card], o: &Opts) -> (f32, f32) {
    let w = 1280.0;
    let a = l.iter().find(|c| !c.me).or(l.first());
    let Some(a) = a.cloned() else { return (w, 100.0) };
    let rest: Vec<&Card> = l.iter().filter(|c| !(c.title == a.title && c.channel == a.channel && c.me == a.me)).collect();
    let (t, m) = (cv.th.t, cv.th.m);
    let lw = w - 48.0 - 402.0 - 24.0;
    let ph = lw * 9.0 / 16.0;
    cv.rrect(24.0, 24.0, lw, ph, 12.0, Color::BLACK);
    let tw = text::measure(REG, 14.0, "Video playing", 0.0);
    cv.text(24.0 + (lw - tw) / 2.0, 24.0 + ph / 2.0 - 10.0, 20.0, REG, 14.0, text::color("#666666", 1.0), "Video playing");
    let mut y = 24.0 + ph + 12.0;
    y += cv.para(24.0, y, lw, 28.0, MED, 20.0, t, &a.title, 2);
    y += 12.0;
    cv.avatar(24.0, y, 40.0, &a);
    cv.text(24.0 + 52.0, y, 40.0, MED, 14.0, t, &a.channel);
    y += 40.0;
    let mut ry = 24.0;
    let rx = 24.0 + lw + 24.0;
    for c in rest {
        let h = cv.thumb_h(c, rx, ry, 168.0, 8.0, o);
        let tx = rx + 168.0 + 8.0;
        let tw = 402.0 - 176.0;
        let mut ty = ry;
        ty += cv.para(tx, ty, tw, 20.0, MED, 14.0, t, &c.title, 2);
        cv.text(tx, ty, 18.0, REG, 12.0, m, &c.channel);
        cv.text(tx, ty + 18.0, 18.0, REG, 12.0, m, &c.meta());
        ty += 36.0;
        ry += h.max(ty - ry) + 8.0;
    }
    (w, y.max(ry - 8.0) + 24.0)
}

fn page_sizes(cv: &mut Cv, me: &Card, o: &Opts, vertical: bool) -> (f32, f32) {
    let items: Vec<(f32, &str)> = if vertical {
        vec![(210.0, "Shorts shelf on the desktop home page"), (180.0, "Shorts shelf in the phone app"), (120.0, "Shorts in search results"), (72.0, "Small: channel page grid on a phone")]
    } else {
        vec![(500.0, "Search results on a wide screen"), (360.0, "Home page on a laptop"), (246.0, "Search on a laptop (narrow window)"), (168.0, "Up next sidebar"), (120.0, "Playlists and end screens")]
    };
    let (t, m) = (cv.th.t, cv.th.m);
    let mut y = 24.0;
    let mut me = me.clone();
    me.me = true;
    for (w, label) in items {
        let h = if vertical { cv.thumb_v(&me, 24.0 + 4.5, y + 4.5, w, o) } else { cv.thumb_h(&me, 24.0 + 4.5, y + 4.5, w, 12.0, o) };
        let tx = 24.0 + 4.5 + w + 16.0 + 4.5;
        let mut ty = y + 4.5;
        ty += cv.para(tx, ty, 300.0, 20.0, MED, 14.0, t, &me.title, 2);
        cv.text(tx, ty + 6.0, 20.0, REG, 12.0, m, &format!("{w} px wide · {label}"));
        ty += 6.0 + 20.0;
        y += h.max(ty - y - 4.5) + 9.0 + 22.0;
    }
    (24.0 + 4.5 + 210.0_f32.max(if vertical { 210.0 } else { 500.0 }) + 16.0 + 300.0 + 24.0, y - 22.0 + 24.0)
}

/// The phone frame: a 390 px wide device with a 10 px bezel; `body` draws the screen (370 px wide).
fn phone(cv: &mut Cv, body: impl Fn(&mut Cv) -> f32) -> (f32, f32) {
    let w = 390.0;
    // Measure the screen first.
    let mut dry = Cv { pm: None, s: cv.s, th: Th { ..theme(true) } };
    dry.th = Th { bg: cv.th.bg, t: cv.th.t, m: cv.th.m, c: cv.th.c, ch: cv.th.ch };
    let sh = body(&mut dry);
    let h = sh + 20.0;
    if cv.pm.is_some() {
        let s = cv.s;
        let (pw, ph) = ((370.0 * s).ceil().max(1.0), (sh * s).ceil().max(1.0));
        if let Some(mut inner) = Pixmap::new(pw as u32, ph as u32) {
            inner.fill(cv.th.bg);
            let mut ic = Cv { pm: Some(inner), s, th: Th { bg: cv.th.bg, t: cv.th.t, m: cv.th.m, c: cv.th.c, ch: cv.th.ch } };
            body(&mut ic);
            cv.rrect(0.0, 0.0, w, h, 40.0, text::color("#222222", 1.0));
            if let (Some(pm), Some(im), Some(path)) = (&mut cv.pm, &ic.pm, rrect(0.0, 0.0, pw, ph, 30.0 * s)) {
                let paint = Paint { shader: Pattern::new(im.as_ref(), SpreadMode::Pad, FilterQuality::Nearest, 1.0, Transform::identity()), anti_alias: true, ..Default::default() };
                pm.fill_path(&path, &paint, FillRule::Winding, Transform::from_translate(10.0 * s, 10.0 * s), None);
            }
        }
    }
    (w, h)
}

fn status_bar(cv: &mut Cv) -> f32 {
    let t = cv.th.t;
    cv.text(24.0, 0.0, 34.0, MED, 13.0, t, "9:41");
    let w = text::measure(MED, 13.0, "5G", 0.0);
    cv.text(370.0 - 24.0 - w, 0.0, 34.0, MED, 13.0, t, "5G");
    34.0
}

fn phone_card(cv: &mut Cv, c: &Card, y: f32, o: &Opts) -> f32 {
    let h = cv.thumb_h(c, 0.0, y, 370.0, 0.0, o);
    let iy = y + h + 12.0;
    cv.avatar(12.0, iy, 36.0, c);
    let (t, m) = (cv.th.t, cv.th.m);
    let th = cv.para(60.0, iy, 298.0, 20.0, MED, 14.0, t, &c.title, 2);
    cv.text(60.0, iy + th, 16.0, REG, 12.0, m, &format!("{} • {}", c.channel, c.meta()));
    h + 24.0 + (th + 16.0).max(36.0) + 16.0
}

fn page_mobile(cv: &mut Cv, l: &[Card], o: &Opts) -> (f32, f32) {
    let o = o.clone();
    phone(cv, |c| {
        let mut y = status_bar(c);
        y += c.ybar(0.0, y, 370.0, None, true);
        y += 4.0;
        c.chips(12.0, y, 346.0, &["All", "Music", "AI", "Podcasts"]);
        y += 32.0 + 12.0;
        for card in l {
            y += phone_card(c, card, y, &o);
        }
        y
    })
}

fn page_msearch(cv: &mut Cv, l: &[Card], o: &Opts) -> (f32, f32) {
    let o = o.clone();
    phone(cv, |c| {
        let mut y = status_bar(c);
        y += c.ybar(0.0, y, 370.0, Some(&o.title), true);
        let (t, m) = (c.th.t, c.th.m);
        for (i, card) in l.iter().enumerate() {
            if i < 2 || card.me {
                y += phone_card(c, card, y, &o);
            } else {
                let h = c.thumb_h(card, 12.0, y, 160.0, 8.0, &o);
                let tx = 12.0 + 160.0 + 12.0;
                let mut ty = y + c.para(tx, y, 174.0, 20.0, MED, 14.0, t, &card.title, 2);
                c.text(tx, ty, 16.0, REG, 12.0, m, &card.channel);
                c.text(tx, ty + 16.0, 16.0, REG, 12.0, m, &card.meta());
                ty += 32.0;
                y += h.max(ty - y) + 12.0;
            }
        }
        y
    })
}

fn shelf_header(cv: &mut Cv, x: f32, y: f32) -> f32 {
    let t = cv.th.t;
    cv.rrect(x, y, 20.0, 24.0, 6.0, Color::from_rgba8(255, 0, 0, 255));
    cv.text(x + 30.0, y, 24.0, BOLD, 20.0, t, "Shorts");
    24.0 + 16.0
}

fn page_shelf(cv: &mut Cv, l: &[Card], wide: &[Card], o: &Opts) -> (f32, f32) {
    let w = 1400.0;
    let mut y = cv.ybar(0.0, 0.0, w, None, false);
    y += 12.0;
    cv.chips(24.0, y, w - 48.0, &CHIPS_HOME[..6]);
    y += 32.0 + 24.0;
    let top: Vec<&Card> = wide.iter().take(4).collect();
    y += grid(cv, &top, 24.0, y, w - 48.0, o);
    y += 28.0;
    y += shelf_header(cv, 24.0, y);
    let col = (w - 48.0 - 60.0) / 6.0;
    let (t, m) = (cv.th.t, cv.th.m);
    let mut rh = 0.0f32;
    for (i, c) in l.iter().take(6).enumerate() {
        let x = 24.0 + i as f32 * (col + 12.0);
        let h = cv.thumb_v(c, x, y, col, o);
        let th = cv.para(x, y + h + 10.0, col, 22.0, MED, 16.0, t, &c.title, 2);
        cv.text(x, y + h + 10.0 + th + 4.0, 20.0, REG, 14.0, m, &c.views);
        rh = rh.max(h + 10.0 + th + 4.0 + 20.0);
    }
    (w, y + rh + 8.0 + 32.0)
}

fn page_mshelf(cv: &mut Cv, l: &[Card], wide: &[Card], o: &Opts) -> (f32, f32) {
    let o = o.clone();
    phone(cv, |c| {
        let mut y = status_bar(c);
        y += c.ybar(0.0, y, 370.0, None, true);
        if let Some(a) = wide.first() {
            y += phone_card(c, a, y, &o);
        }
        y += 8.0;
        y += shelf_header(c, 12.0, y);
        let col = (370.0 - 24.0 - 8.0) / 2.0;
        let (t, m) = (c.th.t, c.th.m);
        for row in l.iter().take(4).collect::<Vec<_>>().chunks(2) {
            let mut rh = 0.0f32;
            for (i, card) in row.iter().enumerate() {
                let x = 12.0 + i as f32 * (col + 8.0);
                let h = c.thumb_v(card, x, y, col, &o);
                let th = c.para(x, y + h + 6.0, col, 20.0, MED, 14.0, t, &card.title, 2);
                c.text(x, y + h + 6.0 + th + 2.0, 20.0, REG, 12.0, m, &card.views);
                rh = rh.max(h + 6.0 + th + 2.0 + 20.0);
            }
            y += rh + 8.0;
        }
        y + 8.0
    })
}

/// How wide the page is at 1:1, in px.
pub fn page_width(layout: &str) -> f32 {
    match layout {
        "home" | "shelf" => 1400.0,
        "search" | "upnext" => 1280.0,
        "mobile" | "msearch" | "mshelf" => 390.0,
        "vsizes" => 574.0,
        _ => 864.0,
    }
}

/// Draws a page at `scale`; `me` is your card, `l` the list with you in it, `wide` the landscape samples.
pub fn render(l: &[Card], me: &Card, wide: &[Card], o: &Opts, scale: f32) -> Option<Pixmap> {
    let th = theme(o.dark);
    let run = |cv: &mut Cv| match o.layout.as_str() {
        "search" => page_search(cv, l, o),
        "upnext" => page_upnext(cv, l, o),
        "mobile" => page_mobile(cv, l, o),
        "msearch" => page_msearch(cv, l, o),
        "sizes" => page_sizes(cv, me, o, false),
        "vsizes" => page_sizes(cv, me, o, true),
        "shelf" => page_shelf(cv, l, wide, o),
        "mshelf" => page_mshelf(cv, l, wide, o),
        _ => page_home(cv, l, o),
    };
    let mut dry = Cv { pm: None, s: scale, th: theme(o.dark) };
    let (w, h) = run(&mut dry);
    let mut pm = Pixmap::new(((w * scale).ceil() as u32).max(1), ((h * scale).ceil() as u32).max(1))?;
    pm.fill(th.bg);
    let mut cv = Cv { pm: Some(pm), s: scale, th };
    let _ = Rect::from_xywh(0.0, 0.0, 1.0, 1.0);
    run(&mut cv);
    let _ = text_of;
    cv.pm
}

/* ---------- the made-up neighbours ---------- */

pub const SAMPLE: [(&str, &str, &str, &str, &str, &str, &str); 12] = [
    ("I Let AI Write My Album for 30 Days", "Signal Path", "412K", "3 weeks ago", "18:24", "#1fa2ff", "AI ALBUM"),
    ("The Chip War Nobody Is Talking About", "Byte Sized", "1.2M", "5 days ago", "22:10", "#ff7a00", "CHIPS"),
    ("Why Every Pop Song Sounds the Same Now", "Tone Theory", "860K", "1 month ago", "14:02", "#a259ff", "SAME?"),
    ("This AI Video Tool Is Scary Good", "Frame Rate", "233K", "2 days ago", "11:47", "#2ee86b", "WOW"),
    ("Making a Hit Song in One Hour", "Studio Hours", "95K", "6 days ago", "26:31", "#ff4fa3", "1 HOUR"),
    ("The $100B Bet on Data Centres", "Ledger Lines", "640K", "2 weeks ago", "19:55", "#00b8d4", "$100B"),
    ("I Tested Every AI Music App", "Loop Lab", "1.8M", "4 months ago", "31:08", "#e6b800", "TESTED"),
    ("What Happens When AI Runs Out of Data?", "Deep Field", "377K", "1 week ago", "16:40", "#e53935", "EMPTY"),
    ("Robots Are Coming for Warehouse Jobs", "Next Shift", "154K", "3 days ago", "13:15", "#43a047", "JOBS?"),
    ("The Strangest AI Song on the Internet", "Odd Signal", "2.4M", "8 months ago", "9:58", "#8e8e8e", "WEIRD"),
    ("Inside a 1GW Data Centre", "Grid Notes", "520K", "1 month ago", "24:12", "#fb8c00", "1GW"),
    ("Can AI Make a Better Music Video?", "Render Club", "88K", "4 days ago", "12:30", "#5c6bc0", "BETTER?"),
];
const AVC: [&str; 10] = ["#e53935", "#8e24aa", "#3949ab", "#039be5", "#00897b", "#7cb342", "#fb8c00", "#6d4c41", "#546e7a", "#d81b60"];

fn shade(hex: &str, f: f32) -> Color {
    let (r, g, b) = cr_core::util::parse_hex(hex);
    let m = |v: u8| ((v as f32 * (1.0 + f)).round().clamp(0.0, 255.0)) as u8;
    Color::from_rgba8(m(r), m(g), m(b), 255)
}

fn gradient(pm: &mut Pixmap, a: (f32, f32), b: (f32, f32), c0: &str) {
    use tiny_skia::{GradientStop, LinearGradient, Point};
    let stops = vec![GradientStop::new(0.0, text::color(c0, 1.0)), GradientStop::new(1.0, shade(c0, -0.6))];
    let Some(sh) = LinearGradient::new(Point::from_xy(a.0, a.1), Point::from_xy(b.0, b.1), stops, SpreadMode::Pad, Transform::identity()) else { return };
    let paint = Paint { shader: sh, ..Default::default() };
    if let Some(r) = Rect::from_xywh(0.0, 0.0, pm.width() as f32, pm.height() as f32) {
        pm.fill_rect(r, &paint, Transform::identity(), None);
    }
}

fn word(pm: &mut Pixmap, wd: &str, size: f32, lw: f32, x: f32, mid_y: f32, right: bool, fill: &str) {
    let l = text::line("Anton", size, wd, 0.0);
    let Some(p) = &l.path else { return };
    let x = if right { x - l.width } else { x };
    let tf = Transform::from_translate(x, mid_y + text::middle_offset("Anton", size));
    pm.stroke_path(p, &text::paint("#000000", 1.0), &Stroke { width: lw, line_join: tiny_skia::LineJoin::Round, ..Default::default() }, tf, None);
    pm.fill_path(p, &text::paint(fill, 1.0), FillRule::Winding, tf, None);
}

/// A made-up landscape thumbnail (480x270).
pub fn sample_h(c0: &str, wd: &str, i: usize) -> Option<Pixmap> {
    let mut pm = Pixmap::new(480, 270)?;
    gradient(&mut pm, (0.0, 0.0), (480.0, 270.0), c0);
    let px = if i % 2 == 1 { 130.0 } else { 350.0 };
    let dim = text::paint("#000000", 0.38);
    if let Some(p) = PathBuilder::from_circle(px, 118.0, 54.0) {
        pm.fill_path(&p, &dim, FillRule::Winding, Transform::identity(), None);
    }
    if let Some(p) = PathBuilder::from_oval(Rect::from_xywh(px - 118.0, 285.0 - 92.0, 236.0, 184.0)?) {
        pm.fill_path(&p, &dim, FillRule::Winding, Transform::identity(), None);
    }
    word(&mut pm, wd, 70.0, 10.0, if i % 2 == 1 { 455.0 } else { 25.0 }, 135.0, i % 2 == 1, if i % 3 != 0 { "#ffffff" } else { "#ffd23f" });
    Some(pm)
}

/// A made-up vertical thumbnail (270x480).
pub fn sample_v(c0: &str, wd: &str, i: usize) -> Option<Pixmap> {
    let mut pm = Pixmap::new(270, 480)?;
    gradient(&mut pm, (0.0, 0.0), (0.0, 480.0), c0);
    let dim = text::paint("#000000", 0.35);
    if let Some(p) = PathBuilder::from_circle(135.0, 300.0, 60.0) {
        pm.fill_path(&p, &dim, FillRule::Winding, Transform::identity(), None);
    }
    if let Some(p) = PathBuilder::from_oval(Rect::from_xywh(15.0, 500.0 - 110.0, 240.0, 220.0)?) {
        pm.fill_path(&p, &dim, FillRule::Winding, Transform::identity(), None);
    }
    let w = text::measure("Anton", 54.0, wd, 0.0);
    word(&mut pm, wd, 54.0, 9.0, 135.0 - w / 2.0, 150.0, false, if i % 3 != 0 { "#ffffff" } else { "#ffd23f" });
    Some(pm)
}

/// The twelve sample cards, landscape or vertical.
pub fn samples(vertical: bool) -> Vec<Card> {
    SAMPLE
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let thumb = if vertical { sample_v(s.5, s.6, i) } else { sample_h(s.5, s.6, i) }?;
            let sum: u32 = s.1.chars().map(|c| c as u32).sum();
            Some(Card {
                me: false,
                title: s.0.into(),
                channel: s.1.into(),
                views: format!("{} views", s.2),
                age: if vertical { String::new() } else { s.3.into() },
                dur: if vertical { String::new() } else { s.4.into() },
                thumb: Some(Arc::new(thumb)),
                avatar: None,
                avc: AVC[(sum as usize) % AVC.len()].into(),
                avt: "#ffffff".into(),
                desc: String::new(),
            })
        })
        .collect()
}
