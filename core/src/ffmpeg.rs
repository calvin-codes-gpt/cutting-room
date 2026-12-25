//! FFmpeg helpers: find the binaries, probe media, build and run renders, cut clips.
//! No Tauri types in here, so it is tested with plain `cargo test`.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff"];
pub const AUDIO_EXT: &[&str] = &["mp3", "wav", "m4a", "aac", "flac", "ogg", "opus", "wma"];

/// A command that opens no console window on Windows.
pub fn command(bin: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut c = Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

pub struct RunOut {
    pub code: i32,
    pub out: String,
    pub err: String,
}

/// Runs a program to the end and collects its output.
pub fn run<S: AsRef<std::ffi::OsStr>>(bin: impl AsRef<std::ffi::OsStr>, args: &[S]) -> RunOut {
    match command(bin).args(args).stdin(Stdio::null()).output() {
        Ok(o) => RunOut {
            code: o.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&o.stdout).into_owned(),
            err: tail(&String::from_utf8_lossy(&o.stderr), 20000).to_string(),
        },
        Err(e) => RunOut { code: -1, out: String::new(), err: e.to_string() },
    }
}

fn tail(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut i = s.len() - max;
    while !s.is_char_boundary(i) {
        i += 1;
    }
    &s[i..]
}

/* ---------- locating FFmpeg ---------- */

#[derive(Debug, Clone, Serialize)]
pub struct Info {
    pub ok: bool,
    pub ffmpeg: Option<String>,
    pub ffprobe: Option<String>,
    pub version: Option<String>,
    pub major: u32,
}

fn exe(bin: &str) -> String {
    if cfg!(windows) { format!("{bin}.exe") } else { bin.to_string() }
}

fn which(bin: &str) -> Option<String> {
    let finder = if cfg!(windows) { "where" } else { "which" };
    let r = run(finder, &[bin]);
    if r.code != 0 {
        return None;
    }
    r.out.lines().map(str::trim).find(|l| !l.is_empty()).map(String::from)
}

/// Common install spots that are often missing from PATH for desktop apps.
fn guess_paths(bin: &str) -> Vec<String> {
    let e = exe(bin);
    let mut out: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        let la = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default());
        let wg = la.join("Microsoft").join("WinGet").join("Packages");
        if let Ok(rd) = std::fs::read_dir(&wg) {
            for d in rd.flatten() {
                if !d.file_name().to_string_lossy().to_lowercase().contains("ffmpeg") {
                    continue;
                }
                if let Ok(subs) = std::fs::read_dir(d.path()) {
                    for s in subs.flatten() {
                        out.push(s.path().join("bin").join(&e));
                    }
                }
            }
        }
        out.push(la.join("Microsoft").join("WinGet").join("Links").join(&e));
        out.push(PathBuf::from(format!("C:\\ffmpeg\\bin\\{e}")));
        let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".into());
        out.push(PathBuf::from(pf).join("ffmpeg").join("bin").join(&e));
        if let Some(h) = home() {
            out.push(h.join("scoop").join("shims").join(&e));
        }
        out.push(PathBuf::from(format!("C:\\ProgramData\\chocolatey\\bin\\{e}")));
    } else {
        for d in ["/opt/homebrew/bin/", "/usr/local/bin/", "/usr/bin/"] {
            out.push(PathBuf::from(format!("{d}{bin}")));
        }
    }
    out.into_iter().filter(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned()).collect()
}

pub fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

pub fn locate(preferred: Option<&str>) -> Info {
    let mut ffmpeg = preferred.filter(|p| !p.is_empty() && Path::new(p).exists()).map(String::from);
    if ffmpeg.is_none() {
        ffmpeg = which("ffmpeg").or_else(|| guess_paths("ffmpeg").into_iter().next());
    }
    let mut ffprobe = None;
    if let Some(f) = &ffmpeg {
        let p = Path::new(f);
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let sib = p.with_file_name(replace_ci(&name, "ffmpeg", "ffprobe"));
        if sib.exists() {
            ffprobe = Some(sib.to_string_lossy().into_owned());
        }
    }
    if ffprobe.is_none() {
        ffprobe = which("ffprobe").or_else(|| guess_paths("ffprobe").into_iter().next());
    }
    let (mut version, mut major) = (None, 0);
    if let Some(f) = &ffmpeg {
        let r = run(f, &["-hide_banner", "-version"]);
        if r.code == -1 {
            ffmpeg = None;
        } else if let Some(rest) = r.out.split("ffmpeg version ").nth(1) {
            let v = rest.split_whitespace().next().unwrap_or("").to_string();
            major = ffmpeg_major(&v);
            version = Some(v);
        }
    }
    Info { ok: ffmpeg.is_some() && ffprobe.is_some(), ffmpeg, ffprobe, version, major }
}

/// "9.0.2" -> 9, "n7.1" -> 7; anything else (e.g. "N-12345-g...", git builds) -> 0.
pub fn ffmpeg_major(v: &str) -> u32 {
    let v = v.strip_prefix('n').unwrap_or(v);
    let digits: String = v.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || !v[digits.len()..].starts_with('.') {
        return 0;
    }
    digits.parse().unwrap_or(0)
}

fn replace_ci(s: &str, from: &str, to: &str) -> String {
    match s.to_lowercase().find(from) {
        Some(i) => format!("{}{}{}", &s[..i], to, &s[i + from.len()..]),
        None => s.to_string(),
    }
}

/* ---------- probing ---------- */

fn parse_rate(r: Option<&str>) -> f64 {
    let r = match r {
        Some(r) if r != "0/0" => r,
        _ => return 0.0,
    };
    let mut it = r.split('/').map(|x| x.parse::<f64>().unwrap_or(0.0));
    let a = it.next().unwrap_or(0.0);
    match it.next() {
        Some(b) if b != 0.0 => a / b,
        _ => a,
    }
}

fn num(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

pub fn ext_of(file: &str) -> String {
    Path::new(file).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Media info in the shape the editor expects.
pub fn probe(ffprobe: &str, file: &str) -> Value {
    let ext = ext_of(file);
    let name = Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let dot_ext = if ext.is_empty() { String::new() } else { format!(".{ext}") };
    let fail = |e: &str| json!({ "path": file, "name": name, "ext": dot_ext, "ok": false, "error": e });
    let r = run(ffprobe, &["-v", "error", "-print_format", "json", "-show_format", "-show_streams", file]);
    if r.code != 0 {
        let msg = r.err.trim().lines().last().unwrap_or("ffprobe failed").to_string();
        return fail(if msg.is_empty() { "ffprobe failed" } else { &msg });
    }
    let j: Value = match serde_json::from_str(&r.out) {
        Ok(j) => j,
        Err(_) => return fail("Could not read media info"),
    };
    let empty = vec![];
    let streams = j["streams"].as_array().unwrap_or(&empty);
    let v = streams.iter().find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"].as_i64().unwrap_or(0) == 0);
    let a = streams.iter().find(|s| s["codec_type"] == "audio");
    let fdur = num(&j["format"]["duration"]);
    let mut kind = if IMAGE_EXT.contains(&ext.as_str()) {
        "image"
    } else if (v.is_none() && a.is_some()) || AUDIO_EXT.contains(&ext.as_str()) {
        "audio"
    } else {
        "video"
    };
    if kind == "video" {
        if let Some(v) = v {
            let c = v["codec_name"].as_str().unwrap_or("");
            if (c == "png" || c == "mjpeg") && a.is_none() && fdur < 0.1 {
                kind = "image";
            }
        }
    }
    let (mut width, mut height, mut rot) = (0.0, 0.0, 0.0);
    if let Some(v) = v {
        width = num(&v["width"]);
        height = num(&v["height"]);
        let sd = v["side_data_list"].as_array().and_then(|l| l.iter().find(|s| !s["rotation"].is_null()));
        rot = match sd {
            Some(s) => num(&s["rotation"]),
            None => num(&v["tags"]["rotate"]),
        };
        if (rot.abs() as i64) % 180 == 90 {
            std::mem::swap(&mut width, &mut height);
        }
    }
    let duration = if kind == "image" {
        0.0
    } else if fdur > 0.0 {
        fdur
    } else {
        v.map(|v| num(&v["duration"])).filter(|d| *d > 0.0).or_else(|| a.map(|a| num(&a["duration"]))).unwrap_or(0.0)
    };
    let fps = v.map(|v| {
        let r = parse_rate(v["avg_frame_rate"].as_str());
        if r > 0.0 { r } else { parse_rate(v["r_frame_rate"].as_str()) }
    });
    json!({
        "path": file, "name": name, "ext": dot_ext, "ok": true, "kind": kind, "duration": duration,
        "width": width as i64, "height": height as i64, "fps": fps.unwrap_or(0.0),
        "hasAudio": a.is_some(), "vcodec": v.map(|v| v["codec_name"].clone()), "acodec": a.map(|a| a["codec_name"].clone()),
        "rotation": rot, "size": num(&j["format"]["size"]),
    })
}

/* ---------- the render job ---------- */

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Out {
    pub path: String,
    pub w: f64,
    pub h: f64,
    pub fps: Option<f64>,
    pub crf: Option<f64>,
    pub preset: Option<String>,
    pub abr: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Clip {
    pub path: String,
    pub kind: String,
    #[serde(rename = "in")]
    pub in_: f64,
    pub dur: f64,
    pub has_audio: bool,
    pub volume: Option<f64>,
    pub mute: bool,
    pub fade_in: f64,
    pub fade_out: f64,
    pub frame: Option<String>,
    pub pan_x: Option<f64>,
    pub pan_y: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Overlay {
    pub png: String,
    pub start: f64,
    pub end: f64,
    pub fade_in: f64,
    pub fade_out: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Music {
    pub path: String,
    pub start: f64,
    #[serde(rename = "in")]
    pub in_: f64,
    pub dur: f64,
    pub volume: Option<f64>,
    pub fade_in: f64,
    pub fade_out: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Job {
    pub out: Out,
    pub clips: Vec<Clip>,
    pub overlays: Vec<Overlay>,
    pub music: Vec<Music>,
}

/// JavaScript's (Math.round(n * 1000) / 1000).toFixed(3).
pub fn f3(n: f64) -> String {
    format!("{:.3}", (n * 1000.0).round() / 1000.0)
}
/// A number as JavaScript's String(n) writes it (30 -> "30", 29.97 -> "29.97").
pub fn js_num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 { format!("{}", n as i64) } else { format!("{n}") }
}
fn even(n: f64) -> i64 {
    ((n / 2.0).round() as i64 * 2).max(2)
}
fn clamp01(v: Option<f64>) -> f64 {
    match v {
        Some(v) if v.is_finite() => v.clamp(0.0, 1.0),
        _ => 0.5,
    }
}

pub struct Built {
    pub args: Vec<String>,
    pub script: String,
    pub total: f64,
    pub w: i64,
    pub h: i64,
    pub fps: f64,
    pub script_flag: &'static str,
}

const AF: &str = "aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo";

/// The FFmpeg inputs and filter graph for a job. File paths only ever appear in `args`.
pub fn build_render(job: &Job, major: u32) -> Result<Built, String> {
    let o = &job.out;
    let (w, h) = ((o.w / 2.0).round() as i64 * 2, (o.h / 2.0).round() as i64 * 2);
    let fps = o.fps.filter(|f| *f > 0.0).unwrap_or(30.0);
    let fps_s = js_num(fps);
    if job.clips.is_empty() {
        return Err("The timeline is empty.".into());
    }
    let total: f64 = job.clips.iter().map(|c| c.dur).sum();
    let mut args: Vec<String> = vec!["-hide_banner".into(), "-y".into()];
    let mut lines: Vec<String> = Vec::new();
    let mut idx = 0;
    let push = |args: &mut Vec<String>, a: &[&str]| args.extend(a.iter().map(|s| s.to_string()));

    for (i, c) in job.clips.iter().enumerate() {
        if c.kind == "image" {
            push(&mut args, &["-loop", "1", "-framerate", &fps_s, "-t", &f3(c.dur), "-i", &c.path]);
        } else {
            push(&mut args, &["-ss", &f3(c.in_), "-t", &f3(c.dur), "-i", &c.path]);
        }
        let n = idx;
        idx += 1;
        let rest = format!("setsar=1,fps={fps_s},format=yuv420p,tpad=stop_mode=clone:stop_duration=2,trim=duration={},setpts=PTS-STARTPTS", f3(c.dur));
        let mut vf = match c.frame.as_deref() {
            // Cover the frame and crop; panX/panY (0..1) choose which part stays.
            Some("fill") => format!(
                "[{n}:v]scale={w}:{h}:force_original_aspect_ratio=increase:flags=bicubic,crop={w}:{h}:(iw-ow)*{}:(ih-oh)*{},{rest}",
                f3(clamp01(c.pan_x)), f3(clamp01(c.pan_y))
            ),
            // Fit inside, over a blurred, darkened copy that fills the frame (blurred small, then scaled up: cheap).
            Some("blur") => {
                let (bw, bh) = (even(w as f64 / 8.0), even(h as f64 / 8.0));
                lines.push(format!("[{n}:v]split=2[bg{i}][fg{i}]"));
                lines.push(format!("[bg{i}]scale={bw}:{bh}:force_original_aspect_ratio=increase,crop={bw}:{bh},boxblur=4:2,lutyuv=y=val*0.82,scale={w}:{h},setsar=1[bb{i}]"));
                lines.push(format!("[fg{i}]scale={w}:{h}:force_original_aspect_ratio=decrease:flags=bicubic,setsar=1[fs{i}]"));
                format!("[bb{i}][fs{i}]overlay=(W-w)/2:(H-h)/2,{rest}")
            }
            _ => format!("[{n}:v]scale={w}:{h}:force_original_aspect_ratio=decrease:flags=bicubic,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=black,{rest}"),
        };
        if c.fade_in > 0.0 {
            vf += &format!(",fade=t=in:st=0:d={}", f3(c.fade_in));
        }
        if c.fade_out > 0.0 {
            vf += &format!(",fade=t=out:st={}:d={}", f3((c.dur - c.fade_out).max(0.0)), f3(c.fade_out));
        }
        lines.push(format!("{vf}[v{i}]"));
        if c.kind != "image" && c.has_audio && !c.mute {
            let mut af = format!("[{n}:a]{AF},apad,atrim=duration={},asetpts=PTS-STARTPTS,volume={}", f3(c.dur), f3(c.volume.unwrap_or(1.0)));
            if c.fade_in > 0.0 {
                af += &format!(",afade=t=in:st=0:d={}", f3(c.fade_in));
            }
            if c.fade_out > 0.0 {
                af += &format!(",afade=t=out:st={}:d={}", f3((c.dur - c.fade_out).max(0.0)), f3(c.fade_out));
            }
            lines.push(format!("{af}[a{i}]"));
        } else {
            lines.push(format!("anullsrc=r=48000:cl=stereo,atrim=duration={},{AF}[a{i}]", f3(c.dur)));
        }
    }
    let pads: String = (0..job.clips.len()).map(|i| format!("[v{i}][a{i}]")).collect();
    lines.push(format!("{pads}concat=n={}:v=1:a=1[vc][ac]", job.clips.len()));

    let mut vlast = "vc".to_string();
    for (j, ov) in job.overlays.iter().enumerate() {
        let (s, e) = (ov.start.max(0.0), ov.end.min(total));
        if e <= s {
            continue;
        }
        push(&mut args, &["-loop", "1", "-framerate", &fps_s, "-t", &f3(total), "-i", &ov.png]);
        let n = idx;
        idx += 1;
        let mut f = format!("[{n}:v]format=rgba");
        if ov.fade_in > 0.0 {
            f += &format!(",fade=t=in:st={}:d={}:alpha=1", f3(s), f3(ov.fade_in));
        }
        if ov.fade_out > 0.0 {
            f += &format!(",fade=t=out:st={}:d={}:alpha=1", f3((e - ov.fade_out).max(s)), f3(ov.fade_out));
        }
        lines.push(format!("{f}[o{j}]"));
        lines.push(format!("[{vlast}][o{j}]overlay=0:0:enable='between(t,{},{})'[vo{j}]", f3(s), f3(e)));
        vlast = format!("vo{j}");
    }
    lines.push(format!("[{vlast}]format=yuv420p[vout]"));

    let mut mus = Vec::new();
    for (j, m) in job.music.iter().enumerate() {
        if m.start >= total || m.dur <= 0.0 {
            continue;
        }
        let dur = m.dur.min(total - m.start);
        push(&mut args, &["-ss", &f3(m.in_), "-t", &f3(dur), "-i", &m.path]);
        let n = idx;
        idx += 1;
        let mut f = format!("[{n}:a]{AF},atrim=duration={},asetpts=PTS-STARTPTS,volume={}", f3(dur), f3(m.volume.unwrap_or(1.0)));
        if m.fade_in > 0.0 {
            f += &format!(",afade=t=in:st=0:d={}", f3(m.fade_in));
        }
        if m.fade_out > 0.0 {
            f += &format!(",afade=t=out:st={}:d={}", f3((dur - m.fade_out).max(0.0)), f3(m.fade_out));
        }
        let ms = (m.start * 1000.0).round() as i64;
        if ms > 0 {
            f += &format!(",adelay={ms}:all=1");
        }
        lines.push(format!("{f}[m{j}]"));
        mus.push(format!("[m{j}]"));
    }
    if mus.is_empty() {
        lines.push("[ac]anull[aout]".into());
    } else {
        lines.push(format!(
            "[ac]{}amix=inputs={}:duration=first:dropout_transition=0:normalize=0,atrim=duration={}[aout]",
            mus.concat(), mus.len() + 1, f3(total)
        ));
    }
    Ok(Built {
        args,
        script: lines.join(";\n"),
        total,
        w,
        h,
        fps,
        script_flag: if major >= 7 { "-/filter_complex" } else { "-filter_complex_script" },
    })
}

/// Where a render is written until it is finished: "Name.partial.mp4" beside "Name.mp4".
fn partial_path(out: &str) -> String {
    let p = Path::new(out);
    let ext = p.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_else(|| "mp4".into());
    p.with_extension(format!("partial.{ext}")).to_string_lossy().into_owned()
}

fn output_args(o: &Out, fps: f64) -> Vec<String> {
    let crf = o.crf.unwrap_or(18.0);
    [
        "-map", "[vout]", "-map", "[aout]",
        "-c:v", "libx264", "-preset", o.preset.as_deref().unwrap_or("medium"), "-crf", &js_num(crf), "-pix_fmt", "yuv420p", "-r", &js_num(fps),
        "-c:a", "aac", "-b:a", o.abr.as_deref().unwrap_or("192k"), "-ar", "48000", "-movflags", "+faststart",
        "-progress", "pipe:1", "-nostats", &o.path,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/* ---------- running a render ---------- */

#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub pct: f64,
    pub time: f64,
    pub total: f64,
    pub speed: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RenderResult {
    pub ok: bool,
    pub cancelled: bool,
    pub code: i32,
    pub path: String,
    pub total: f64,
    pub error: Option<String>,
    pub log: String,
}

/// A running render: cancel it, or wait for it.
pub struct RenderHandle {
    child: Arc<Mutex<Child>>,
    cancelled: Arc<Mutex<bool>>,
    waiter: Option<std::thread::JoinHandle<RenderResult>>,
    pub script: String,
    pub args: Vec<String>,
}

impl RenderHandle {
    pub fn cancel(&self) {
        *self.cancelled.lock().unwrap() = true;
        if let Ok(mut c) = self.child.lock() {
            if let Some(stdin) = c.stdin.as_mut() {
                let _ = stdin.write_all(b"q");
                let _ = stdin.flush();
            }
        }
        // FFmpeg normally stops on "q"; make sure it does.
        let child = self.child.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            if let Ok(mut c) = child.lock() {
                let _ = c.kill();
            }
        });
    }
    pub fn wait(mut self) -> RenderResult {
        self.waiter.take().unwrap().join().unwrap()
    }
    /// Wait on another thread and hand the result to `done`.
    pub fn on_done(mut self, done: impl FnOnce(RenderResult) + Send + 'static) -> RenderCanceller {
        let waiter = self.waiter.take().unwrap();
        std::thread::spawn(move || done(waiter.join().unwrap()));
        RenderCanceller { child: self.child.clone(), cancelled: self.cancelled.clone() }
    }
}

/// What is kept of a render once its result has been handed off: enough to cancel it.
#[derive(Clone)]
pub struct RenderCanceller {
    child: Arc<Mutex<Child>>,
    cancelled: Arc<Mutex<bool>>,
}
impl RenderCanceller {
    pub fn cancel(&self) {
        RenderHandle { child: self.child.clone(), cancelled: self.cancelled.clone(), waiter: None, script: String::new(), args: vec![] }.cancel();
    }
}

fn error_tail(err: &str) -> String {
    let skip = ["Stream", "Input", "Output", "Metadata", "Duration"];
    let lines: Vec<&str> = err
        .trim()
        .lines()
        .filter(|l| !l.starts_with("  ") && !skip.iter().any(|s| l.trim_start().starts_with(s)))
        .collect();
    lines[lines.len().saturating_sub(12)..].join("\n")
}

/// Starts a render. `on_progress` is called from a worker thread.
pub fn render(info: &Info, job: &Job, on_progress: impl Fn(Progress) + Send + 'static) -> Result<RenderHandle, String> {
    let b = build_render(job, info.major)?;
    let ffmpeg = info.ffmpeg.clone().ok_or("FFmpeg not found")?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("cutting-room-{}-{stamp}.ffscript", std::process::id()));
    std::fs::write(&tmp, &b.script).map_err(|e| e.to_string())?;
    let out_path = job.out.path.clone();
    if let Some(parent) = Path::new(&out_path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut args = b.args.clone();
    args.push(b.script_flag.into());
    args.push(tmp.to_string_lossy().into_owned());
    // Written beside the real name and renamed when it is finished, so cancelling or failing
    // never harms a video that was already there.
    let part = partial_path(&out_path);
    args.extend(output_args(&Out { path: part.clone(), ..job.out.clone() }, b.fps));

    let mut child = command(&ffmpeg)
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start FFmpeg: {e}"))?;
    let stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let child = Arc::new(Mutex::new(child));
    let cancelled = Arc::new(Mutex::new(false));

    let err_buf = Arc::new(Mutex::new(String::new()));
    let eb = err_buf.clone();
    let err_thread = std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        while let Ok(n) = stderr.read(&mut chunk) {
            if n == 0 {
                break;
            }
            let mut e = eb.lock().unwrap();
            e.push_str(&String::from_utf8_lossy(&chunk[..n]));
            if e.len() > 30000 {
                *e = tail(&e, 30000).to_string();
            }
        }
    });
    let total = b.total;
    let out_thread = std::thread::spawn(move || {
        let mut speed = String::new();
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let (k, v) = line.split_once('=').unwrap_or((&line, ""));
            if k == "speed" {
                speed = v.to_string();
            }
            if k == "out_time_us" || k == "out_time_ms" {
                if let Ok(us) = v.trim().parse::<f64>() {
                    let t = us / 1e6;
                    if t.is_finite() && t >= 0.0 {
                        on_progress(Progress { pct: (t / total).min(1.0), time: t, total, speed: speed.clone() });
                    }
                }
            }
        }
    });

    let (c2, k2) = (child.clone(), cancelled.clone());
    let waiter = std::thread::spawn(move || {
        let _ = out_thread.join();
        let _ = err_thread.join();
        let code = loop {
            if let Ok(mut c) = c2.lock() {
                if let Ok(Some(st)) = c.try_wait() {
                    break st.code().unwrap_or(-1);
                }
            }
            std::thread::sleep(Duration::from_millis(40));
        };
        let _ = std::fs::remove_file(&tmp);
        let was_cancelled = *k2.lock().unwrap();
        let mut moved = Ok(());
        if was_cancelled || code != 0 {
            let _ = std::fs::remove_file(&part);
        } else {
            moved = std::fs::rename(&part, &out_path);
        }
        if let Err(e) = moved {
            return RenderResult { ok: false, cancelled: false, code, path: part.clone(), total, error: Some(format!("The video is finished, but {out_path} could not be replaced ({e}). Is it open in another program? The new video was kept as {part}")), log: String::new() };
        }
        let err = err_buf.lock().unwrap().clone();
        let t = error_tail(&err);
        RenderResult {
            ok: code == 0 && !was_cancelled,
            cancelled: was_cancelled,
            code,
            path: out_path,
            total,
            error: if code == 0 { None } else if t.is_empty() { Some("FFmpeg failed".into()) } else { Some(t) },
            log: tail(&err, 8000).to_string(),
        }
    });
    Ok(RenderHandle { child, cancelled, waiter: Some(waiter), script: b.script, args })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutOpts {
    pub src: String,
    pub start: f64,
    pub end: f64,
    pub out: String,
    pub max_width: Option<i64>,
}

/// Cut [start, end] of `src` into an MP4 (re-encoded, so cuts are frame-accurate).
pub fn cut_clip(info: &Info, o: &CutOpts) -> Value {
    if let Some(p) = Path::new(&o.out).parent() {
        let _ = std::fs::create_dir_all(p);
    }
    let mw = o.max_width.unwrap_or(1280);
    let scale = format!("scale='min({mw},iw)':-2");
    let (ss, t) = (f3(o.start), f3((o.end - o.start).max(0.05)));
    let args = [
        "-hide_banner", "-y", "-ss", &ss, "-t", &t, "-i", &o.src,
        "-vf", &scale, "-c:v", "libx264", "-preset", "veryfast", "-crf", "21", "-pix_fmt", "yuv420p",
        "-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart", &o.out,
    ];
    let r = run(info.ffmpeg.as_deref().unwrap_or("ffmpeg"), &args);
    let error = if r.code == 0 {
        Value::Null
    } else {
        let ls: VecDeque<&str> = r.err.trim().lines().collect();
        Value::String(ls.iter().skip(ls.len().saturating_sub(4)).cloned().collect::<Vec<_>>().join("\n"))
    };
    json!({ "ok": r.code == 0, "path": o.out, "error": error })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers_match_javascript() {
        assert_eq!(f3(1.0), "1.000");
        assert_eq!(f3(2.0005), "2.001");
        assert_eq!(js_num(30.0), "30");
        assert_eq!(js_num(29.97), "29.97");
        assert_eq!(ffmpeg_major("9.0.2-full_build-www.gyan.dev"), 9);
        assert_eq!(ffmpeg_major("n7.1"), 7);
        assert_eq!(ffmpeg_major("N-118000-gabc"), 0);
    }
    #[test]
    fn empty_timeline_is_an_error() {
        assert!(build_render(&Job::default(), 7).is_err());
    }
    #[test]
    fn graph_shape() {
        let job: Job = serde_json::from_value(json!({
            "out": { "path": "o.mp4", "w": 1080, "h": 1920, "fps": 30 },
            "clips": [
                { "path": "a.mp4", "kind": "video", "in": 1, "dur": 2, "hasAudio": true, "frame": "blur" },
                { "path": "s.png", "kind": "image", "in": 0, "dur": 1, "frame": "fill", "panX": 0.2 }
            ],
            "music": [{ "path": "m.mp3", "start": 0.5, "in": 0, "dur": 9, "volume": 0.3 }]
        })).unwrap();
        let b = build_render(&job, 9).unwrap();
        assert_eq!(b.total, 3.0);
        assert!(b.script.contains("[0:v]split=2[bg0][fg0]"));
        assert!(b.script.contains("crop=1080:1920:(iw-ow)*0.200:(ih-oh)*0.500"));
        assert!(b.script.contains("adelay=500:all=1"));
        assert!(!b.script.contains("a.mp4"), "paths stay out of the filter script");
        assert_eq!(b.script_flag, "-/filter_complex");
    }
}
