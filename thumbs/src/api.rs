//! Rendering a thumbnail document without a window: full-size files for export, small pictures for lists.
//! Everything here is a pure function of its arguments, so it can run on any thread.

use crate::photos;
use crate::render;
use cr_core::ffmpeg::Info;
use cr_core::thumb::ThumbDoc;
use cr_ui::gfx::Frame;
use cr_ui::video::encode_jpeg;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tiny_skia::Pixmap;

/// YouTube refuses thumbnails over 2 MB.
pub const LIMIT: usize = 2_000_000;

/// An exported file and the JPEG quality (0..1) it ended up with (1 for PNG).
pub struct Exported {
    pub bytes: Vec<u8>,
    pub quality: f32,
}

/// Decodes every photo the document shows, each at the size scale `s` needs.
fn load_photos(ff: &Info, dir: &Path, doc: &ThumbDoc, s: f32) -> HashMap<String, Arc<Pixmap>> {
    let mut m = HashMap::new();
    for (src, long) in render::photo_needs(doc, s) {
        if let Ok(l) = photos::load(ff, &cr_core::project::abs(dir, &src), long) {
            m.insert(src, Arc::new(l.pm));
        }
    }
    m
}

fn paint(ff: &Info, dir: &Path, doc: &ThumbDoc, s: f32) -> Result<Pixmap, String> {
    let ph = load_photos(ff, dir, doc, s);
    render::render_doc(doc, s, &|k| ph.get(k).cloned(), None).ok_or_else(|| "The thumbnail is too big to draw.".to_string())
}

/// ffmpeg's -q:v for a canvas-style quality (0.95 best used, 0.5 worst).
fn qscale(q: f32) -> u32 {
    (1.5 + (1.0 - q) * 30.0).round().clamp(2.0, 31.0) as u32
}

/// The full-size file: JPG with quality stepped down from 95% until it is under 2 MB, or PNG.
pub fn render_export(ff: &Info, dir: &Path, doc: &ThumbDoc, format: &str) -> Result<Exported, String> {
    let pm = paint(ff, dir, doc, 1.0)?;
    if format.eq_ignore_ascii_case("png") {
        return Ok(Exported { bytes: pm.encode_png().map_err(|e| e.to_string())?, quality: 1.0 });
    }
    let bin = ff.ffmpeg.as_deref().ok_or("FFmpeg not found. Set its location in Settings.")?;
    let frame = Frame::from_pixmap(&pm, [0, 0, 0]);
    let mut q = 0.95f32;
    loop {
        let b = encode_jpeg(bin, &frame, qscale(q))?;
        q -= 0.05;
        if b.len() <= LIMIT || q <= 0.5 + 1e-4 {
            return Ok(Exported { bytes: b, quality: q + 0.05 });
        }
    }
}

/// The thumbnail at full size (1280x720 or 1080x1920) as "jpg" (kept under 2 MB) or "png" bytes.
pub fn render_thumb(ff: &Info, project_dir: &Path, doc: &ThumbDoc, format: &str) -> Result<Vec<u8>, String> {
    render_export(ff, project_dir, doc, format).map(|e| e.bytes)
}

/// A small render, `max_w` px wide, for lists and previews.
pub fn thumb_preview(ff: &Info, project_dir: &Path, doc: &ThumbDoc, max_w: u32) -> Result<Frame, String> {
    let s = max_w.max(8) as f32 / doc.size().0 as f32;
    let pm = paint(ff, project_dir, doc, s)?;
    Ok(Frame::from_pixmap(&pm, [0, 0, 0]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cr_core::thumb::{Layer, ThumbDoc};

    /// A project folder with one generated photo; None when FFmpeg is missing.
    fn setup(tag: &str) -> Option<(Info, std::path::PathBuf)> {
        let ff = cr_core::ffmpeg::locate(None);
        if !ff.ok {
            return None;
        }
        let dir = std::env::temp_dir().join(format!("cr_thumbs_test_{tag}_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        let st = cr_core::ffmpeg::command(ff.ffmpeg.as_deref().unwrap())
            .args(["-y", "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=1600x900:rate=1", "-frames:v", "1"])
            .arg(dir.join("assets/test_photo.png"))
            .status()
            .ok()?;
        st.success().then_some((ff, dir))
    }

    fn doc(vertical: bool) -> ThumbDoc {
        let mut d = ThumbDoc::default();
        d.fmt = Some(if vertical { "v" } else { "h" }.into());
        let (cw, ch) = d.sizef();
        let mut photo = Layer::new("image", cw, ch);
        photo.src = Some("assets/test_photo.png".into());
        photo.w = cw;
        photo.h = (cw * 9.0 / 16.0).round();
        let mut rect = Layer::new("rect", cw, ch);
        rect.x = cw / 2.0;
        rect.y = ch * 0.8;
        let mut text = Layer::new("text", cw, ch);
        text.text = "BIG\nTITLE".into();
        text.size = 160.0;
        crate::render::size_text(&mut text);
        d.layers = vec![photo, rect, text];
        d
    }

    fn png_size(b: &[u8]) -> (u32, u32) {
        assert_eq!(&b[..8], b"\x89PNG\r\n\x1a\n");
        (u32::from_be_bytes(b[16..20].try_into().unwrap()), u32::from_be_bytes(b[20..24].try_into().unwrap()))
    }

    #[test]
    fn exports_a_jpg_under_two_megabytes() {
        let Some((ff, dir)) = setup("jpg") else { return };
        let b = render_thumb(&ff, &dir, &doc(false), "jpg").unwrap();
        assert_eq!(&b[..2], &[0xff, 0xd8], "a JPEG starts with FFD8");
        assert!(b.len() < LIMIT && b.len() > 5_000, "{} bytes", b.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exports_pngs_at_the_right_size() {
        let Some((ff, dir)) = setup("png") else { return };
        assert_eq!(png_size(&render_thumb(&ff, &dir, &doc(false), "png").unwrap()), (1280, 720));
        assert_eq!(png_size(&render_thumb(&ff, &dir, &doc(true), "png").unwrap()), (1080, 1920));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn previews_have_the_asked_width() {
        let Some((ff, dir)) = setup("prev") else { return };
        let f = thumb_preview(&ff, &dir, &doc(false), 320).unwrap();
        assert_eq!((f.w, f.h), (320, 180));
        let v = thumb_preview(&ff, &dir, &doc(true), 270).unwrap();
        assert_eq!((v.w, v.h), (270, 480));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_photo_does_not_stop_the_render() {
        let Some((ff, dir)) = setup("miss") else { return };
        let mut d = doc(false);
        d.layers[0].src = Some("assets/nope.png".into());
        assert!(thumb_preview(&ff, &dir, &d, 160).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
