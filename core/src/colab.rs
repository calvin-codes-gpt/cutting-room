//! Colab packs: a folder holding everything one render needs (the footage, the filter graph,
//! a Python render script and a Colab notebook), so a long render can run on Google's GPUs.
//! No Tauri types in here, so it is tested with plain `cargo test`.

use crate::ffmpeg::{build_render, Job};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The render script that goes into every pack (it runs on Colab, so it stays Python).
pub const RENDER_PY: &str = include_str!("../colab/render.py");
const MARK: &str = "cuttingRoomColab";

/// A file or folder name with the characters Windows refuses taken out.
pub fn safe(n: &str) -> String {
    let cleaned: String = n.chars().map(|c| if "<>:\"/\\|?*".contains(c) || (c as u32) < 0x20 { ' ' } else { c }).collect();
    let s: String = cleaned.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
    let s = s.trim().to_string();
    if s.is_empty() { "Untitled".into() } else { s }
}

#[derive(Debug, Clone, Serialize)]
pub struct DriveRoot {
    pub root: String,
    pub colab: String,
}

/// Google Drive for desktop folders on this machine, with the matching path inside a
/// Colab runtime once Drive is mounted at /content/drive.
pub fn drive_roots() -> Vec<DriveRoot> {
    let mut out = Vec::new();
    let mut add = |root: PathBuf, colab: &str| {
        if root.is_dir() {
            out.push(DriveRoot { root: root.to_string_lossy().into_owned(), colab: colab.into() });
        }
    };
    if cfg!(windows) {
        for c in b'D'..=b'Z' {
            let l = format!("{}:\\", c as char);
            add(PathBuf::from(format!("{l}My Drive")), "/content/drive/MyDrive");
            add(PathBuf::from(format!("{l}Shared drives")), "/content/drive/Shareddrives");
        }
    } else if cfg!(target_os = "macos") {
        if let Some(h) = crate::ffmpeg::home() {
            if let Ok(rd) = fs::read_dir(h.join("Library").join("CloudStorage")) {
                for d in rd.flatten() {
                    if d.file_name().to_string_lossy().to_lowercase().starts_with("googledrive") {
                        add(d.path().join("My Drive"), "/content/drive/MyDrive");
                        add(d.path().join("Shared drives"), "/content/drive/Shareddrives");
                    }
                }
            }
        }
    }
    if let Some(h) = crate::ffmpeg::home() {
        add(h.join("My Drive"), "/content/drive/MyDrive");
        add(h.join("Google Drive").join("My Drive"), "/content/drive/MyDrive");
    }
    out
}

fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

/// `dir` relative to `root`, as path parts, when it is inside it (case-insensitive on Windows).
fn rel_parts(root: &Path, dir: &Path) -> Option<Vec<String>> {
    let norm = |p: &Path| -> Vec<String> {
        absolute(p)
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .filter(|s| s != "\\" && s != "/")
            .collect()
    };
    let (r, d) = (norm(root), norm(dir));
    if d.len() < r.len() {
        return None;
    }
    let same = |a: &str, b: &str| if cfg!(windows) { a.eq_ignore_ascii_case(b) || a.to_lowercase() == b.to_lowercase() } else { a == b };
    if r.iter().zip(&d).all(|(a, b)| same(a, b)) {
        Some(d[r.len()..].to_vec())
    } else {
        None
    }
}

/// Where Colab will see `dir`, or None when it is not inside a synced Drive folder.
pub fn colab_path_for(dir: &Path, roots: &[DriveRoot]) -> Option<String> {
    for r in roots {
        if let Some(parts) = rel_parts(Path::new(&r.root), dir) {
            return Some(if parts.is_empty() { r.colab.clone() } else { format!("{}/{}", r.colab, parts.join("/")) });
        }
    }
    None
}

#[derive(Debug, Clone)]
pub struct PackFile {
    pub src: PathBuf,
    pub rel: String,
    pub bytes: u64,
}

pub struct Plan {
    pub files: Vec<PackFile>,
    pub bytes: u64,
    /// The job with every path pointing inside the pack.
    pub rel: Job,
}

/// Which files a job needs and what they will be called inside the pack (each file once).
pub fn plan(job: &Job) -> Result<Plan, String> {
    let mut by_path: HashMap<PathBuf, usize> = HashMap::new();
    let mut files: Vec<PackFile> = Vec::new();
    let mut used: HashSet<String> = HashSet::new();
    let mut missing: Vec<String> = Vec::new();
    let mut map = |src: &str| -> String {
        let key = absolute(Path::new(src));
        let key_id = PathBuf::from(if cfg!(windows) { key.to_string_lossy().to_lowercase() } else { key.to_string_lossy().into_owned() });
        if let Some(&i) = by_path.get(&key_id) {
            return files[i].rel.clone();
        }
        let bytes = match fs::metadata(&key) {
            Ok(m) if m.is_file() => m.len(),
            _ => {
                missing.push(Path::new(src).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| src.into()));
                return src.into();
            }
        };
        let name = Path::new(src).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let base = safe(&name).split_whitespace().collect::<Vec<_>>().join("_");
        let mut rel = format!("media/{base}");
        let mut i = 2;
        while used.contains(&rel.to_lowercase()) {
            rel = format!("media/{i}_{base}");
            i += 1;
        }
        used.insert(rel.to_lowercase());
        by_path.insert(key_id, files.len());
        files.push(PackFile { src: key, rel: rel.clone(), bytes });
        rel
    };
    let mut rel = job.clone();
    for c in &mut rel.clips {
        c.path = map(&c.path);
    }
    for o in &mut rel.overlays {
        o.png = map(&o.png);
    }
    for m in &mut rel.music {
        m.path = map(&m.path);
    }
    if !missing.is_empty() {
        return Err(format!("These files are missing: {}", missing.join(", ")));
    }
    let bytes = files.iter().map(|f| f.bytes).sum();
    Ok(Plan { files, bytes, rel })
}

fn copy_with_progress(src: &Path, dst: &Path, mut on_bytes: impl FnMut(u64)) -> std::io::Result<()> {
    let part = PathBuf::from(format!("{}.part", dst.to_string_lossy()));
    {
        let mut r = fs::File::open(src)?;
        let mut w = std::io::BufWriter::new(fs::File::create(&part)?);
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 {
                break;
            }
            w.write_all(&buf[..n])?;
            on_bytes(n as u64);
        }
        w.flush()?;
    }
    fs::rename(&part, dst)
}

fn lines(s: &str) -> Value {
    let s = s.strip_prefix('\n').unwrap_or(s);
    let parts: Vec<&str> = s.split('\n').collect();
    let n = parts.len();
    Value::Array(parts.iter().enumerate().map(|(i, l)| Value::String(if i < n - 1 { format!("{l}\n") } else { l.to_string() })).collect())
}
fn md(s: &str) -> Value {
    json!({ "cell_type": "markdown", "metadata": {}, "source": lines(s) })
}
fn code(s: &str) -> Value {
    json!({ "cell_type": "code", "metadata": {}, "execution_count": null, "outputs": [], "source": lines(s) })
}

pub struct NotebookInfo<'a> {
    pub name: &'a str,
    pub colab_dir: Option<&'a str>,
    pub duration: f64,
    pub width: i64,
    pub height: i64,
    pub fps: f64,
}

pub fn notebook(n: &NotebookInfo) -> Value {
    let mins = (n.duration / 60.0).floor() as i64;
    let secs = (n.duration % 60.0).round() as i64;
    let guess = format!("/content/drive/MyDrive/{} colab", safe(n.name));
    let pack = n.colab_dir.unwrap_or(&guess);
    let fps = crate::ffmpeg::js_num(n.fps);
    json!({
        "nbformat": 4, "nbformat_minor": 0,
        "metadata": { "colab": { "provenance": [], "gpuType": "T4" }, "accelerator": "GPU", "kernelspec": { "name": "python3", "display_name": "Python 3" }, "language_info": { "name": "python" } },
        "cells": [
            md(&format!(r#"# Render “{name}” on Colab
{mins}:{secs:02} long · {w} × {h} · {fps} fps. Made by Cutting Room.

1. **Runtime → Change runtime type → a GPU.** The GPU's video encoder is what makes Colab quick; without one the render still works, just slowly.
   - **Free:** T4.
   - **With compute units:** **L4** is the one to pick: a newer video encoder, and the script also decodes your footage on it. Turn on **High-RAM** if it's offered: it usually comes with more CPU cores, and those do the cutting, scaling and titles.
   - **Skip A100 / H100** for this: they're built for AI and have no video encoder, so they cost more and render no faster.
2. Check that `PACK_DIR` below is the folder this notebook sits in, in your Google Drive.
3. **Runtime → Run all**, and allow access to Google Drive when asked.

The finished MP4 is saved in the pack's `output` folder in Drive. Back in Cutting Room, use **Export → Colab packs → Bring it in** to add it to the project."#, name = n.name, w = n.width, h = n.height)),
            code(&format!(r#"PACK_DIR = {}  # the folder with job.json in it
ENCODER = "auto"  # "auto" uses the GPU when there is one; "gpu" or "cpu" to force one
COPY_TO_LOCAL_DISK = True  # copy footage off Drive first: faster and steadier for big files"#, serde_json::to_string(pack).unwrap())),
            code(r#"from google.colab import drive
drive.mount("/content/drive")
import json, os
assert os.path.exists(os.path.join(PACK_DIR, "job.json")), f"No job.json in {PACK_DIR}. Fix PACK_DIR in the cell above (look in the Files panel on the left)."
job = json.load(open(os.path.join(PACK_DIR, "job.json")))
print(f"{job['name']}: {job['duration']:.1f} s at {job['width']}x{job['height']} {job['fps']} fps, {len(job['media'])} media files")
!nvidia-smi -L || echo "No GPU on this runtime. Runtime > Change runtime type > T4 GPU makes the render much faster.""#),
            code(r#"args = f"--encoder {ENCODER}" + (' --work "/content/cutting-room-work"' if COPY_TO_LOCAL_DISK else "")
!python "{PACK_DIR}/render.py" {args}"#),
            code(r#"# Optional: also download the video straight to this computer.
# Google Drive will sync it back to your PC anyway, which is usually faster for big files.
DOWNLOAD_HERE = False
if DOWNLOAD_HERE:
    import glob
    from google.colab import files
    latest = max(glob.glob(os.path.join(PACK_DIR, "output", "*.mp4")), key=os.path.getmtime)
    files.download(latest)"#),
            code(r#"# Make sure everything has been written to Google Drive before the runtime shuts down.
drive.flush_and_unmount()
print("Saved to Google Drive. You can close this tab.")"#),
        ],
    })
}

fn readme(name: &str, colab_dir: Option<&str>) -> String {
    let where_ = if colab_dir.is_some() { " (it is already in your synced Drive folder: wait until Drive has finished uploading)" } else { ", at the top of My Drive" };
    format!(
        "Cutting Room Colab pack: {name}\n{}\n\nThis folder has everything needed to render the video somewhere other than your PC.\n\n\
On Google Colab\n  1. Put this whole folder in Google Drive{where_}.\n  2. In Google Drive, right-click \"Render on Colab.ipynb\" > Open with > Google Colaboratory.\n  \
3. Runtime > Change runtime type > L4 GPU (T4 on the free tier), then Runtime > Run all.\n  4. The video is saved in output/. In Cutting Room: Export > Colab packs > Bring it in.\n\n\
Anywhere else with Python 3 and FFmpeg 5 or newer\n  python render.py            (add --encoder gpu to use an NVIDIA GPU)\n\n\
What is in here\n  job.json      the render settings and the FFmpeg inputs\n  filter.txt    the FFmpeg filter graph (cuts, fades, titles, music mix)\n  \
media/        copies of the footage, pictures, music and title images used\n  render.py     the render script\n  output/       where finished videos go\n",
        "=".repeat(26 + name.chars().count())
    )
}

/// JSON written the way JavaScript's JSON.stringify(value, null, 1) writes it.
pub fn to_json_1(v: &Value) -> String {
    let mut buf = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, serde_json::ser::PrettyFormatter::with_indent(b" "));
    v.serialize(&mut ser).unwrap();
    String::from_utf8(buf).unwrap()
}

/// The current time as JavaScript's new Date().toISOString() writes it.
pub fn iso_now() -> String {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let (secs, ms) = (d.as_secs() as i64, d.subsec_millis());
    let (days, sod) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // civil-from-days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{ms:03}Z", sod / 3600, sod % 3600 / 60, sod % 60)
}

#[derive(Debug, Clone, Serialize)]
pub struct PackProgress {
    pub done: u64,
    pub total: u64,
    pub file: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackResult {
    pub dir: String,
    pub notebook: String,
    pub colab_dir: Option<String>,
    pub bytes: u64,
    pub copied: usize,
    pub skipped: usize,
    pub files: usize,
    pub duration: f64,
    pub output: String,
}

pub struct PackOpts<'a> {
    pub job: &'a Job,
    pub parent: &'a Path,
    pub name: &'a str,
    pub project: Option<&'a str>,
    pub edit_hash: Option<&'a str>,
    pub roots: &'a [DriveRoot],
}

/// Build (or refresh) a pack. Media already in the folder with the right size is not copied again.
pub fn make_pack(o: &PackOpts, mut on_progress: impl FnMut(PackProgress)) -> Result<PackResult, String> {
    let p = plan(o.job)?;
    let dir = o.parent.join(format!("{} colab", safe(o.name)));
    let media = dir.join("media");
    let io = |e: std::io::Error| e.to_string();
    fs::create_dir_all(&media).map_err(io)?;
    fs::create_dir_all(dir.join("output")).map_err(io)?;

    // Drop media left over from an older version of this pack, but only in a folder we made.
    let ours = fs::read_to_string(dir.join("job.json")).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).map(|j| !j[MARK].is_null() && j[MARK] != false && j[MARK] != 0).unwrap_or(false);
    if ours {
        let keep: HashSet<String> = p.files.iter().map(|f| f.rel.rsplit('/').next().unwrap().to_string()).collect();
        if let Ok(rd) = fs::read_dir(&media) {
            for f in rd.flatten() {
                if !keep.contains(&f.file_name().to_string_lossy().into_owned()) {
                    let _ = fs::remove_file(f.path());
                }
            }
        }
    }

    let (mut done, mut copied, mut skipped) = (0u64, 0usize, 0usize);
    let total = p.bytes;
    for f in &p.files {
        let dst = f.rel.split('/').fold(dir.clone(), |d, part| d.join(part));
        let have = fs::metadata(&dst).map(|m| m.len() as i64).unwrap_or(-1);
        let base = f.rel.rsplit('/').next().unwrap();
        if have == f.bytes as i64 && !base.starts_with("text_") {
            done += f.bytes;
            skipped += 1;
            on_progress(PackProgress { done, total, file: f.rel.clone() });
            continue;
        }
        let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
        copy_with_progress(&f.src, &dst, |n| {
            done += n;
            if last.elapsed().as_millis() > 120 {
                last = std::time::Instant::now();
                on_progress(PackProgress { done, total, file: f.rel.clone() });
            }
        })
        .map_err(|e| format!("Could not copy {}: {e}", f.rel))?;
        copied += 1;
        on_progress(PackProgress { done, total, file: f.rel.clone() });
    }

    let out_name = format!("{}.mp4", safe(o.name));
    let mut rel_job = p.rel.clone();
    rel_job.out.path = format!("output/{out_name}");
    let b = build_render(&rel_job, 7)?;
    let colab_dir = colab_path_for(&dir, o.roots);
    let mut meta = serde_json::Map::new();
    meta.insert(MARK.into(), json!(1));
    meta.insert("name".into(), json!(o.name));
    meta.insert("project".into(), json!(o.project));
    meta.insert("created".into(), json!(iso_now()));
    meta.insert("editHash".into(), json!(o.edit_hash));
    meta.insert("duration".into(), json!(b.total));
    meta.insert("width".into(), json!(b.w));
    meta.insert("height".into(), json!(b.h));
    meta.insert("fps".into(), json!(b.fps));
    meta.insert("video".into(), json!({ "crf": o.job.out.crf.unwrap_or(18.0), "preset": o.job.out.preset.clone().unwrap_or_else(|| "medium".into()) }));
    meta.insert("audio".into(), json!({ "bitrate": o.job.out.abr.clone().unwrap_or_else(|| "192k".into()) }));
    meta.insert("inputArgs".into(), json!(b.args.iter().filter(|a| *a != "-hide_banner" && *a != "-y").collect::<Vec<_>>()));
    meta.insert("filterScript".into(), json!("filter.txt"));
    meta.insert("output".into(), json!(format!("output/{out_name}")));
    meta.insert("media".into(), json!(p.files.iter().map(|f| json!({ "file": f.rel, "bytes": f.bytes })).collect::<Vec<_>>()));

    fs::write(dir.join("filter.txt"), &b.script).map_err(io)?;
    fs::write(dir.join("job.json"), to_json_1(&Value::Object(meta))).map_err(io)?;
    fs::write(dir.join("render.py"), RENDER_PY).map_err(io)?;
    let nb_path = dir.join("Render on Colab.ipynb");
    let nb = notebook(&NotebookInfo { name: o.name, colab_dir: colab_dir.as_deref(), duration: b.total, width: b.w, height: b.h, fps: b.fps });
    fs::write(&nb_path, to_json_1(&nb)).map_err(io)?;
    fs::write(dir.join("README.txt"), readme(o.name, colab_dir.as_deref())).map_err(io)?;
    let s = |p: &Path| p.to_string_lossy().into_owned();
    Ok(PackResult {
        dir: s(&dir),
        notebook: s(&nb_path),
        colab_dir,
        bytes: total,
        copied,
        skipped,
        files: p.files.len(),
        duration: b.total,
        output: s(&dir.join("output").join(&out_name)),
    })
}

fn read_meta(dir: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(dir.join("job.json")).ok()?).ok()
}

/// Finished videos in a pack's output folder, newest first, with the edit they were made from.
pub fn outputs(dir: &Path) -> Value {
    let meta = read_meta(dir).unwrap_or(Value::Null);
    let mut list: Vec<(f64, Value)> = Vec::new();
    if let Ok(rd) = fs::read_dir(dir.join("output")) {
        for f in rd.flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if !name.to_lowercase().ends_with(".mp4") {
                continue;
            }
            if let Ok(m) = f.metadata() {
                let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0);
                list.push((mtime, json!({ "path": f.path().to_string_lossy(), "name": name, "bytes": m.len(), "mtime": mtime })));
            }
        }
    }
    list.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    let or_null = |v: &Value| if v.is_null() || v == "" { Value::Null } else { v.clone() };
    json!({ "exists": dir.is_dir(), "editHash": or_null(&meta["editHash"]), "name": or_null(&meta["name"]), "files": list.into_iter().map(|x| x.1).collect::<Vec<_>>() })
}

/// The pack a rendered file came from (it sits in <pack>/output/), if any.
pub fn pack_for_file(file: &Path) -> Value {
    let Some(dir) = file.parent().and_then(|p| p.parent()) else { return Value::Null };
    match read_meta(dir) {
        Some(m) if !m[MARK].is_null() => json!({ "dir": dir.to_string_lossy(), "editHash": m["editHash"], "name": m["name"] }),
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe_names() {
        assert_eq!(safe("a/b:c?"), "a b c");
        assert_eq!(safe("  "), "Untitled");
    }
    #[test]
    fn iso_time_shape() {
        let t = iso_now();
        assert_eq!(t.len(), 24);
        assert!(t.ends_with('Z') && t.as_bytes()[10] == b'T');
    }
    #[test]
    fn json_like_javascript() {
        assert_eq!(to_json_1(&json!({ "a": [1, 2], "b": {} })), "{\n \"a\": [\n  1,\n  2\n ],\n \"b\": {}\n}");
    }
}
