//! Small helpers shared by every screen: ids, time and size labels, file names, frame sizes,
//! and a JSON writer that matches JavaScript's JSON.stringify (so edit hashes match the old app).

use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};

/// Milliseconds since 1970, like JavaScript's Date.now().
pub fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

fn base36(mut n: u64) -> String {
    const D: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if n == 0 {
        return "0".into();
    }
    let mut v = Vec::new();
    while n > 0 {
        v.push(D[(n % 36) as usize]);
        n /= 36;
    }
    v.reverse();
    String::from_utf8(v).unwrap()
}

/// A short unique id: 6 random-ish base-36 characters and the last 5 of the time, like the old uid().
pub fn uid() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let t = now_ms() as u64;
    let mut x = t ^ SEQ.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed) ^ (std::process::id() as u64) << 32;
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    let r = base36(x % 2_176_782_336); // 36^6
    let ts = base36(t);
    format!("{:0>6}{}", r, &ts[ts.len().saturating_sub(5)..])
}

/// FNV-1a over UTF-16 code units, written in base 36: the old hash().
pub fn hash(s: &str) -> String {
    let mut h: u32 = 2_166_136_261;
    for c in s.encode_utf16() {
        h ^= c as u32;
        h = h.wrapping_mul(16_777_619);
    }
    base36(h as u64)
}

fn pad2(n: u64) -> String {
    format!("{n:02}")
}

/// mm:ss.cc, with hours when needed.
pub fn fmt(t: f64) -> String {
    let h = (t.max(0.0) * 100.0).round() as u64;
    let (hr, m, s, c) = (h / 360_000, (h / 6000) % 60, (h / 100) % 60, h % 100);
    let head = if hr > 0 { format!("{hr}:{}", pad2(m)) } else { pad2(m) };
    format!("{head}:{}.{}", pad2(s), pad2(c))
}
/// m:ss (h:mm:ss over an hour).
pub fn fmt_short(t: f64) -> String {
    let s = t.max(0.0).round() as u64;
    let (h, m) = (s / 3600, (s / 60) % 60);
    let head = if h > 0 { format!("{h}:{}", pad2(m)) } else { m.to_string() };
    format!("{head}:{}", pad2(s % 60))
}
/// fmt() made safe for file names: 01:02.50 -> 01m02s50.
pub fn fmt_file(t: f64) -> String {
    fmt(t).replace(':', "m").replacen('.', "s", 1)
}
pub fn fmt_bytes(b: f64) -> String {
    if b > 1_073_741_824.0 {
        format!("{:.2} GB", b / 1_073_741_824.0)
    } else if b > 1_048_576.0 {
        format!("{:.1} MB", b / 1_048_576.0)
    } else {
        format!("{} KB", (b / 1024.0).round().max(1.0))
    }
}

/// Local date and time parts for a millisecond timestamp.
pub fn local(ms: f64) -> (i32, u32, u32, u32, u32) {
    use chrono::{Datelike, TimeZone, Timelike};
    let d = chrono::Local.timestamp_millis_opt(ms as i64).single().unwrap_or_else(chrono::Local::now);
    (d.year(), d.month(), d.day(), d.hour(), d.minute())
}
pub fn date_stamp(ms: f64) -> String {
    let (y, m, d, _, _) = local(ms);
    format!("{y}-{m:02}-{d:02}")
}
pub fn time_stamp(ms: f64) -> String {
    let (_, _, _, h, mi) = local(ms);
    format!("{} {h:02}:{mi:02}", date_stamp(ms))
}

/// A name that is safe as a file or folder name (at most 80 characters).
pub fn safe_name(n: &str) -> String {
    let mut out = String::new();
    let mut last_space = false;
    for c in n.chars() {
        let bad = matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 0x20;
        let c = if bad || c.is_whitespace() { ' ' } else { c };
        if c == ' ' {
            if !last_space {
                out.push(' ');
            }
            last_space = true;
        } else {
            out.push(c);
            last_space = false;
        }
    }
    let s: String = out.trim().chars().take(80).collect();
    if s.is_empty() { "untitled".into() } else { s }
}

/* ---------- frame sizes: one ladder per shape, 480p up to 4K ---------- */

pub const SHAPES: [(&str, &str); 3] = [("h", "Landscape 16:9"), ("v", "Vertical 9:16 (Shorts)"), ("s", "Square 1:1")];
const TIERS: [(u32, &str); 7] = [(480, "480p"), (540, "540p"), (720, "720p"), (900, "900p"), (1080, "1080p"), (1440, "1440p (2K)"), (2160, "2160p (4K)")];

pub fn shape_of(w: f64, h: f64) -> &'static str {
    if (w - h).abs() <= w.min(h) * 0.05 {
        "s"
    } else if h > w {
        "v"
    } else {
        "h"
    }
}
pub fn size_for(shape: &str, p: u32) -> (u32, u32) {
    let long = ((p as f64 * 16.0 / 9.0) / 2.0).round() as u32 * 2;
    match shape {
        "v" => (p, long),
        "s" => (p, p),
        _ => (long, p),
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct Rung {
    pub w: u32,
    pub h: u32,
    pub p: u32,
    pub label: String,
}
pub fn size_ladder(shape: &str) -> Vec<Rung> {
    TIERS
        .iter()
        .filter(|(p, _)| shape != "s" || ![540, 900].contains(p))
        .map(|&(p, l)| {
            let (w, h) = size_for(shape, p);
            Rung { w, h, p, label: format!("{l} · {w} × {h}") }
        })
        .collect()
}
pub fn nearest_tier(p: f64, shape: &str) -> u32 {
    size_ladder(shape).into_iter().fold(None::<Rung>, |a, b| match a {
        Some(a) if (a.p as f64 - p).abs() <= (b.p as f64 - p).abs() => Some(a),
        _ => Some(b),
    }).map(|r| r.p).unwrap_or(1080)
}

/* ---------- JSON as JavaScript writes it ---------- */

/// A number as JavaScript's String(n) writes it.
pub fn js_num(n: f64) -> String {
    crate::ffmpeg::js_num(n)
}
fn js_str(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}
/// JSON.stringify(v) with no spacing.
pub fn js_stringify(v: &Value) -> String {
    let mut s = String::new();
    write_js(v, &mut s);
    s
}
fn write_js(v: &Value, o: &mut String) {
    match v {
        Value::Null => o.push_str("null"),
        Value::Bool(b) => o.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => o.push_str(&js_num(n.as_f64().unwrap_or(0.0))),
        Value::String(s) => js_str(s, o),
        Value::Array(a) => {
            o.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    o.push(',');
                }
                write_js(x, o);
            }
            o.push(']');
        }
        Value::Object(m) => {
            o.push('{');
            let mut first = true;
            for (k, x) in m {
                if !first {
                    o.push(',');
                }
                first = false;
                js_str(k, o);
                o.push(':');
                write_js(x, o);
            }
            o.push('}');
        }
    }
}

/* ---------- zip (stored, no compression), like the old makeZip ---------- */

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    c ^ 0xFFFF_FFFF
}
/// A zip file with every entry stored as is; names use / for folders.
pub fn make_zip(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let (y, mo, d, h, mi) = local(now_ms());
    let dt = ((h << 11) | (mi << 5)) as u16;
    let dd = ((((y - 1980).max(0) as u32) << 9) | (mo << 5) | d) as u16;
    let (mut out, mut cen) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let (crc, n, nb, off) = (crc32(data), data.len() as u32, name.as_bytes(), out.len() as u32);
        let mut h = vec![0u8; 30];
        h[0..4].copy_from_slice(&0x0403_4b50u32.to_le_bytes());
        h[4..6].copy_from_slice(&20u16.to_le_bytes());
        h[6..8].copy_from_slice(&0x0800u16.to_le_bytes());
        h[10..12].copy_from_slice(&dt.to_le_bytes());
        h[12..14].copy_from_slice(&dd.to_le_bytes());
        h[14..18].copy_from_slice(&crc.to_le_bytes());
        h[18..22].copy_from_slice(&n.to_le_bytes());
        h[22..26].copy_from_slice(&n.to_le_bytes());
        h[26..28].copy_from_slice(&(nb.len() as u16).to_le_bytes());
        out.extend_from_slice(&h);
        out.extend_from_slice(nb);
        out.extend_from_slice(data);
        let mut c = vec![0u8; 46];
        c[0..4].copy_from_slice(&0x0201_4b50u32.to_le_bytes());
        c[4..6].copy_from_slice(&20u16.to_le_bytes());
        c[6..8].copy_from_slice(&20u16.to_le_bytes());
        c[8..10].copy_from_slice(&0x0800u16.to_le_bytes());
        c[12..14].copy_from_slice(&dt.to_le_bytes());
        c[14..16].copy_from_slice(&dd.to_le_bytes());
        c[16..20].copy_from_slice(&crc.to_le_bytes());
        c[20..24].copy_from_slice(&n.to_le_bytes());
        c[24..28].copy_from_slice(&n.to_le_bytes());
        c[28..30].copy_from_slice(&(nb.len() as u16).to_le_bytes());
        c[42..46].copy_from_slice(&off.to_le_bytes());
        cen.extend_from_slice(&c);
        cen.extend_from_slice(nb);
    }
    let (csize, coff) = (cen.len() as u32, out.len() as u32);
    out.extend_from_slice(&cen);
    let mut e = vec![0u8; 22];
    e[0..4].copy_from_slice(&0x0605_4b50u32.to_le_bytes());
    e[8..10].copy_from_slice(&(files.len() as u16).to_le_bytes());
    e[10..12].copy_from_slice(&(files.len() as u16).to_le_bytes());
    e[12..16].copy_from_slice(&csize.to_le_bytes());
    e[16..20].copy_from_slice(&coff.to_le_bytes());
    out.extend_from_slice(&e);
    out
}

/// Parses #rgb / #rrggbb into (r, g, b); anything else is white.
pub fn parse_hex(c: &str) -> (u8, u8, u8) {
    let h = c.trim().trim_start_matches('#');
    let v = |s: &str| u8::from_str_radix(s, 16).unwrap_or(255);
    match h.len() {
        3 => {
            let e: Vec<String> = h.chars().map(|c| format!("{c}{c}")).collect();
            (v(&e[0]), v(&e[1]), v(&e[2]))
        }
        6 | 8 => (v(&h[0..2]), v(&h[2..4]), v(&h[4..6])),
        _ => (255, 255, 255),
    }
}
pub fn to_hex(r: u8, g: u8, b: u8) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formats_like_the_old_app() {
        assert_eq!(fmt(0.0), "00:00.00");
        assert_eq!(fmt(62.5), "01:02.50");
        assert_eq!(fmt(3723.456), "1:02:03.46");
        assert_eq!(fmt_short(62.5), "1:03");
        assert_eq!(fmt_file(62.5), "01m02s50");
        assert_eq!(safe_name("a:b/c  d"), "a b c d");
        assert_eq!(safe_name("  "), "untitled");
        // Math.imul FNV-1a of "abc" in JS: (0x1a47e90b).toString(36)
        assert_eq!(hash("abc"), base36(0x1a47_e90b));
        assert_eq!(js_stringify(&serde_json::json!({"a":[1.0,0.5,"x\n"],"b":true})), r#"{"a":[1,0.5,"x\n"],"b":true}"#);
    }
    #[test]
    fn ladders() {
        assert_eq!(size_for("h", 1080), (1920, 1080));
        assert_eq!(size_for("v", 720), (720, 1280));
        assert_eq!(size_ladder("s").len(), 5);
        assert_eq!(nearest_tier(1000.0, "h"), 1080);
        assert_eq!(shape_of(1080.0, 1920.0), "v");
    }
    #[test]
    fn zip_is_readable() {
        let z = make_zip(&[("a.txt".into(), b"hello".to_vec())]);
        assert_eq!(&z[0..4], &[0x50, 0x4b, 3, 4]);
        assert_eq!(crc32(b"hello"), 0x3610_a686);
    }
}
