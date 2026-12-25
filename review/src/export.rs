//! The review pack: a folder with notes.md, notes.json, every marked-up frame, optionally a clip of each
//! marked section and a .zip of it all. A pure function of its arguments, so it runs on any thread.

use crate::notes::{clip_name, frame_name, notes_json, notes_md_with};
use crate::raster;
use cr_core::ffmpeg::{self, CutOpts, Info};
use cr_core::project::{self, Project};
use cr_core::review::{NoteFrame, Review};
use cr_core::util::{date_stamp, make_zip, now_ms, safe_name};
use cr_ui::gfx::Frame;
use cr_ui::video::{self, Framing};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The widest a saved frame is (the old MAXW).
pub const MAXW: u32 = 1280;

#[derive(Debug, Clone)]
pub struct ExportedReview {
    pub dir: PathBuf,
    pub zip: Option<PathBuf>,
    /// Files in the pack (and the zip).
    pub files: usize,
    /// Clips that could not be cut.
    pub missed: usize,
}

/// Width and height from a JPEG or PNG header.
pub fn image_size(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() > 24 && b[..8] == [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a] {
        return Some((u32::from_be_bytes(b[16..20].try_into().ok()?), u32::from_be_bytes(b[20..24].try_into().ok()?)));
    }
    if b.len() < 4 || b[0] != 0xff || b[1] != 0xd8 {
        return None;
    }
    let mut i = 2;
    while i + 9 < b.len() {
        if b[i] != 0xff {
            i += 1;
            continue;
        }
        let m = b[i + 1];
        if m == 0xff {
            i += 1;
            continue;
        }
        if (0xd0..=0xd9).contains(&m) || m == 0x01 {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if matches!(m, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            let h = u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32;
            let w = u16::from_be_bytes([b[i + 7], b[i + 8]]) as u32;
            return Some((w, h));
        }
        i += 2 + len;
    }
    None
}

/// The size a frame of a w×h video is saved at: at most MAXW wide, even sides.
pub fn saved_size(w: u32, h: u32) -> (u32, u32) {
    let w = w.max(2);
    let tw = w.min(MAXW);
    let th = ((tw as f64 * h as f64 / w as f64).round() as u32).max(2);
    ((tw + 1) & !1, (th + 1) & !1)
}

/// The clean picture of a note frame: its saved image, else the video at that time, else black.
fn load_base(info: &Info, project_dir: &Path, src_path: &str, f: &NoteFrame) -> Frame {
    let ffm = info.ffmpeg.as_deref().unwrap_or("ffmpeg");
    if let Some(img) = f.img.as_deref().filter(|s| !s.is_empty()) {
        let p = project::abs(project_dir, img);
        if let Some((w, h)) = std::fs::read(&p).ok().and_then(|b| image_size(&b)) {
            if let Ok(fr) = video::still(ffm, &p.to_string_lossy(), 0.0, w, h, &Framing::none()) {
                return fr;
            }
        }
    }
    if let Some(fp) = info.ffprobe.as_deref() {
        let j = ffmpeg::probe(fp, src_path);
        let (w, h) = (j["width"].as_f64().unwrap_or(0.0) as u32, j["height"].as_f64().unwrap_or(0.0) as u32);
        if w > 0 && h > 0 {
            let (w, h) = saved_size(w, h);
            if let Ok(fr) = video::still(ffm, src_path, f.t, w, h, &Framing::none()) {
                return fr;
            }
        }
    }
    Frame::black(1280, 720)
}

/// The frame with its marks and label burnt in.
pub fn marked(base: &Frame, f: &NoteFrame, idx: usize) -> Result<Frame, String> {
    let mut pm = base.to_pixmap().ok_or("empty picture")?;
    raster::paint_marks(&mut pm, &f.strokes, Some(&raster::frame_label(idx, &f.role, f.t)));
    Ok(Frame::from_pixmap(&pm, [0, 0, 0]))
}

fn io<T>(r: std::io::Result<T>, what: &str) -> Result<T, String> {
    r.map_err(|e| format!("{what}: {e}"))
}

pub fn export_review(ff: &Info, project_dir: &Path, p: &Project, r: &Review, clips: bool, zip: bool) -> Result<ExportedReview, String> {
    export_review_with(ff, project_dir, p, r, clips, zip, &mut |_, _| {})
}

/// As [`export_review`], reporting progress (0..1 and a message) as it goes.
pub fn export_review_with(ff: &Info, project_dir: &Path, p: &Project, r: &Review, clips: bool, zip: bool, on_step: &mut dyn FnMut(f32, &str)) -> Result<ExportedReview, String> {
    let dir = project_dir.join("exports").join("reviews").join(format!("{} {}", safe_name(if r.title.is_empty() { "review" } else { &r.title }), date_stamp(now_ms())));
    let list = r.ordered();
    let secs: Vec<usize> = if clips { list.iter().enumerate().filter(|(_, n)| n.end.is_some()).map(|(i, _)| i).collect() } else { vec![] };
    let steps = (list.len() + secs.len() + 1) as f32;
    let mut done = 0.0f32;
    let ffm = ff.ffmpeg.as_deref().ok_or("FFmpeg not found. Set its location in Settings.")?;
    io(std::fs::create_dir_all(dir.join("frames")), "Could not create the folder")?;
    let mut files: Vec<(String, Vec<u8>)> = vec![];
    for (i, n) in list.iter().enumerate() {
        for f in &n.frames {
            let base = load_base(ff, project_dir, &r.source.path, f);
            let name = frame_name(i + 1, f);
            let bytes = video::encode_jpeg(ffm, &marked(&base, f, i + 1)?, 3)?;
            io(std::fs::write(dir.join(name.replace('/', std::path::MAIN_SEPARATOR_STR)), &bytes), "Could not write a frame")?;
            files.push((name, bytes));
        }
        done += 1.0;
        on_step(done / steps, &format!("Frames {}/{}", i + 1, list.len()));
    }
    let (mut missed, mut clip_ok, mut clip_files): (usize, HashSet<u32>, Vec<(String, PathBuf)>) = (0, HashSet::new(), vec![]);
    for &i in &secs {
        let n = list[i];
        let name = clip_name(i + 1, n);
        let out = dir.join(name.replace('/', std::path::MAIN_SEPARATOR_STR));
        on_step(done / steps, &format!("Cutting clip for note {:02}…", i + 1));
        let res = ffmpeg::cut_clip(ff, &CutOpts { src: r.source.path.clone(), start: n.start, end: n.end.unwrap_or(n.start), out: out.to_string_lossy().into_owned(), max_width: None });
        if res["ok"].as_bool().unwrap_or(false) {
            clip_ok.insert(n.n);
            clip_files.push((name, out));
        } else {
            missed += 1;
        }
        done += 1.0;
        on_step(done / steps, "");
    }
    let md = notes_md_with(p, r, &clip_ok);
    let js = serde_json::to_string_pretty(&notes_json(p, r)).map_err(|e| e.to_string())?;
    io(std::fs::write(dir.join("notes.md"), &md), "Could not write notes.md")?;
    io(std::fs::write(dir.join("notes.json"), &js), "Could not write notes.json")?;
    files.insert(0, ("notes.json".into(), js.into_bytes()));
    files.insert(0, ("notes.md".into(), md.into_bytes()));
    let mut zip_path = None;
    if zip {
        on_step(done / steps, "Zipping…");
        for (name, path) in clip_files {
            files.push((name, io(std::fs::read(&path), "Could not read a clip for the zip")?));
        }
        let zp = PathBuf::from(format!("{}.zip", dir.display()));
        io(std::fs::write(&zp, make_zip(&files)), "Could not write the zip")?;
        zip_path = Some(zp);
    }
    on_step(1.0, "Done");
    let n_files = files.len() + if zip { 0 } else { clip_ok.len() };
    Ok(ExportedReview { dir, zip: zip_path, files: n_files, missed })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notes::tests::sample;

    fn locate() -> Option<Info> {
        let i = ffmpeg::locate(None);
        i.ok.then_some(i)
    }

    #[test]
    fn reads_image_sizes() {
        let png = tiny_skia::Pixmap::new(7, 5).unwrap().encode_png().unwrap();
        assert_eq!(image_size(&png), Some((7, 5)));
        assert_eq!(image_size(b"not an image"), None);
        assert_eq!(saved_size(1920, 1080), (1280, 720));
        assert_eq!(saved_size(640, 360), (640, 360));
        assert_eq!(saved_size(1080, 1920), (1080, 1920));
        assert_eq!(saved_size(2160, 3840), (1280, 2276));
    }

    #[test]
    fn exports_a_pack() {
        let Some(info) = locate() else {
            eprintln!("no ffmpeg: skipped");
            return;
        };
        let tmp = std::env::temp_dir().join(format!("cr-review-test-{}", cr_core::util::uid()));
        std::fs::create_dir_all(&tmp).unwrap();
        let video_path = tmp.join("src.mp4");
        let st = ffmpeg::run(info.ffmpeg.as_deref().unwrap(), &["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=320x180:rate=15:duration=4", "-f", "lavfi", "-i", "sine=frequency=440:duration=4", "-shortest", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", video_path.to_str().unwrap()]);
        assert_eq!(st.code, 0, "{}", st.err);
        let (mut p, mut r) = sample();
        r.source.path = video_path.to_string_lossy().into_owned();
        r.source.render_id = None;
        p.renders.clear();
        r.title = "My: test/review".into();
        // Sample times run to 40 s; move them inside the 4 s test video.
        for (n, (s, e)) in r.notes.iter_mut().zip([(2.0, Some(3.0)), (1.0, None), (3.5, None)]) {
            n.start = s;
            n.end = e;
            n.frames.truncate(if e.is_some() { 2 } else { 1 });
            for (f, t) in n.frames.iter_mut().zip([s, e.unwrap_or(s)]) {
                f.t = t;
            }
        }
        r.notes[0].frames[1].strokes.push(cr_core::review::Stroke { k: "circle".into(), c: "#ff3b30".into(), p: vec![[0.2, 0.2], [0.6, 0.7]], ..Default::default() });
        // One note has its clean frame saved in the project folder (as the screen does); the others come from the video.
        let img_rel = "review/abc/01_at_00m01s00.jpg";
        std::fs::create_dir_all(tmp.join("review").join("abc")).unwrap();
        let still = video::still(info.ffmpeg.as_deref().unwrap(), &r.source.path, 1.0, 320, 180, &Framing::none()).unwrap();
        std::fs::write(tmp.join("review").join("abc").join("01_at_00m01s00.jpg"), video::encode_jpeg(info.ffmpeg.as_deref().unwrap(), &still, 3).unwrap()).unwrap();
        r.notes[1].frames[0].img = Some(img_rel.into());

        let mut steps = vec![];
        let out = export_review_with(&info, &tmp, &p, &r, true, true, &mut |f, m| steps.push((f, m.to_string()))).unwrap();
        assert!(out.dir.starts_with(tmp.join("exports").join("reviews")), "{:?}", out.dir);
        assert!(out.dir.file_name().unwrap().to_string_lossy().starts_with("My test review "), "{:?}", out.dir);
        let md = std::fs::read_to_string(out.dir.join("notes.md")).unwrap();
        assert!(md.contains("# Review: My: test/review"), "{md}");
        assert!(md.contains("- Clip: clips/02_00m02s00_to_00m03s00.mp4"), "{md}");
        let js: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(out.dir.join("notes.json")).unwrap()).unwrap();
        assert_eq!(js["notes"].as_array().unwrap().len(), 3);
        for f in ["01_00m01s00.jpg", "02_in_00m02s00.jpg", "02_out_00m03s00.jpg", "03_00m03s50.jpg"] {
            let b = std::fs::read(out.dir.join("frames").join(f)).unwrap_or_else(|e| panic!("{f}: {e}"));
            assert_eq!(image_size(&b), Some((320, 180)), "{f}");
        }
        // The marked-up frame differs from a clean one: the circle is red where it was not.
        let clean = std::fs::read(out.dir.join("frames").join("02_in_00m02s00.jpg")).unwrap();
        let drawn = std::fs::read(out.dir.join("frames").join("02_out_00m03s00.jpg")).unwrap();
        assert_ne!(clean, drawn);
        let clip = out.dir.join("clips").join("02_00m02s00_to_00m03s00.mp4");
        assert!(std::fs::metadata(&clip).unwrap().len() > 1000);
        let zip = out.zip.clone().unwrap();
        let zb = std::fs::read(&zip).unwrap();
        assert_eq!(&zb[..4], &[0x50, 0x4b, 3, 4]);
        assert!(zb.windows(8).any(|w| w == b"notes.md"));
        assert!(zb.windows(12).any(|w| w == b"clips/02_00m"));
        assert_eq!(out.missed, 0);
        assert_eq!(out.files, 2 + 4 + 1);
        assert!(steps.last().unwrap().0 >= 0.999);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
