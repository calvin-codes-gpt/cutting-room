//! Pictures for photo layers: found, measured and decoded with FFmpeg (so transparency of cut-out PNGs
//! survives), kept as premultiplied pixmaps no bigger than they are drawn.

use cr_core::ffmpeg::{self, Info};
use cr_ui::state::Task;
use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use tiny_skia::Pixmap;

/// A decoded picture and the size of the file it came from.
pub struct Loaded {
    pub pm: Pixmap,
    pub nat: (u32, u32),
}

/// The size of a picture file.
pub fn probe_dims(ff: &Info, path: &Path) -> Option<(u32, u32)> {
    let v = ffmpeg::probe(ff.ffprobe.as_deref()?, &path.to_string_lossy());
    let (w, h) = (v["width"].as_f64()?, v["height"].as_f64()?);
    (w >= 1.0 && h >= 1.0).then_some((w as u32, h as u32))
}

/// A picture scaled to w x h as a premultiplied pixmap.
pub fn decode(ff: &Info, path: &Path, w: u32, h: u32) -> Result<Pixmap, String> {
    let bin = ff.ffmpeg.as_deref().ok_or("FFmpeg not found.")?;
    let (w, h) = (w.clamp(1, 16384), h.clamp(1, 16384));
    let out = ffmpeg::command(bin)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-an", "-sn", "-frames:v", "1", "-vf", &format!("scale={w}:{h}:flags=bicubic"), "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("Could not start FFmpeg: {e}"))?;
    if out.stdout.len() != (w * h * 4) as usize {
        return Err("That picture could not be opened.".into());
    }
    let mut pm = Pixmap::new(w, h).ok_or("picture too large")?;
    for (d, s) in pm.data_mut().chunks_exact_mut(4).zip(out.stdout.chunks_exact(4)) {
        let a = s[3] as u32;
        let m = |c: u8| ((c as u32 * a + 127) / 255) as u8;
        d.copy_from_slice(&[m(s[0]), m(s[1]), m(s[2]), s[3]]);
    }
    Ok(pm)
}

/// A picture decoded with its long side near `want_long` px (never bigger than the file itself).
pub fn load(ff: &Info, path: &Path, want_long: u32) -> Result<Loaded, String> {
    let nat = probe_dims(ff, path).ok_or("That picture could not be opened.")?;
    let long = nat.0.max(nat.1);
    let tgt = want_long.clamp(16, 8192).min(long);
    let k = tgt as f64 / long as f64;
    let (w, h) = (((nat.0 as f64 * k).round() as u32).max(1), ((nat.1 as f64 * k).round() as u32).max(1));
    Ok(Loaded { pm: decode(ff, path, w, h)?, nat })
}

struct Ent {
    img: Option<Arc<Pixmap>>,
    have: u32,
    nat: Option<(u32, u32)>,
    task: Option<(Task<Result<Loaded, String>>, u32)>,
    failed: bool,
}

/// The decoded photos of the open thumbnail, loaded in the background as the canvas needs them.
#[derive(Default)]
pub struct Photos {
    ents: HashMap<String, Ent>,
    /// Something finished loading since the last time this was cleared.
    pub arrived: bool,
}

impl Photos {
    pub fn clear(&mut self) {
        self.ents.clear();
    }
    pub fn get(&self, src: &str) -> Option<Arc<Pixmap>> {
        self.ents.get(src).and_then(|e| e.img.clone())
    }
    pub fn nat(&self, src: &str) -> Option<(u32, u32)> {
        self.ents.get(src).and_then(|e| e.nat)
    }
    pub fn busy(&self) -> bool {
        self.ents.values().any(|e| e.task.is_some())
    }
    /// Remembers a picture that is already decoded (just added).
    pub fn put(&mut self, src: &str, pm: Pixmap, nat: (u32, u32)) {
        let have = pm.width().max(pm.height());
        self.ents.insert(src.to_string(), Ent { img: Some(Arc::new(pm)), have, nat: Some(nat), task: None, failed: false });
        self.arrived = true;
    }
    pub fn forget_except(&mut self, keep: &[String]) {
        self.ents.retain(|k, _| keep.contains(k));
    }
    /// Starts (or finishes) loading `src` so that its long side is about `want` px. While `settle` is false (a
    /// drag is going on) an existing picture is kept as it is.
    pub fn want(&mut self, ctx: &egui::Context, ff: &Info, dir: &Path, src: &str, want: u32, settle: bool) {
        let e = self.ents.entry(src.to_string()).or_insert(Ent { img: None, have: 0, nat: None, task: None, failed: false });
        if let Some((t, _)) = &e.task {
            if let Some(r) = t.poll() {
                e.task = None;
                match r {
                    Ok(l) => {
                        e.have = l.pm.width().max(l.pm.height());
                        e.nat = Some(l.nat);
                        e.img = Some(Arc::new(l.pm));
                        self.arrived = true;
                    }
                    Err(_) => e.failed = true,
                }
            }
        }
        let e = self.ents.get_mut(src).unwrap();
        if e.task.is_some() || e.failed {
            return;
        }
        let want = want.clamp(16, 8192);
        let long_nat = e.nat.map(|n| n.0.max(n.1)).unwrap_or(u32::MAX);
        let goal = want.min(long_nat);
        let need = match &e.img {
            None => true,
            Some(_) => settle && (goal as f32 > e.have as f32 * 1.2 || (goal as f32) < e.have as f32 * 0.55),
        };
        if need {
            let (ff, p) = (ff.clone(), cr_core::project::abs(dir, src));
            // Ask for a little more than needed so small nudges do not reload.
            let ask = ((goal as f32) * 1.1).ceil() as u32;
            e.task = Some((Task::spawn(ctx, move || load(&ff, &p, ask)), ask));
        }
    }
}

impl Photos {
    /// Notes a picture's file size without decoding it.
    pub fn note_nat(&mut self, src: &str, nat: (u32, u32)) {
        self.ents.entry(src.to_string()).or_insert(Ent { img: None, have: 0, nat: None, task: None, failed: false }).nat = Some(nat);
    }
}

/// Clipboard pixels (straight-alpha RGBA) as a pixmap. Some programs leave every
/// alpha byte at zero, which would paste as nothing: those are taken as solid.
pub fn rgba_to_pixmap(w: u32, h: u32, mut px: Vec<u8>) -> Option<Pixmap> {
    if px.len() != w as usize * h as usize * 4 {
        return None;
    }
    let blank = px.chunks_exact(4).all(|p| p[3] == 0);
    for p in px.chunks_exact_mut(4) {
        if blank {
            p[3] = 255;
        }
        let a = p[3] as u32;
        for c in &mut p[..3] {
            *c = ((*c as u32 * a + 127) / 255) as u8;
        }
    }
    Pixmap::from_vec(px, tiny_skia::IntSize::from_wh(w, h)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_pixels_keep_transparency() {
        let pm = rgba_to_pixmap(2, 1, vec![200, 100, 0, 255, 200, 100, 0, 0]).unwrap();
        assert_eq!(pm.data(), &[200, 100, 0, 255, 0, 0, 0, 0]);
    }
    #[test]
    fn all_zero_alpha_is_solid() {
        let pm = rgba_to_pixmap(1, 1, vec![9, 8, 7, 0]).unwrap();
        assert_eq!(pm.data(), &[9, 8, 7, 255]);
        assert!(rgba_to_pixmap(2, 2, vec![0; 4]).is_none());
    }
}
