//! Looking and listening: pictures of the timeline or a source file, and quiet stretches.

use crate::edit::{find_media, r3, revision};
use crate::tools::{self, Ctx, Reply, Res};
use cr_core::ffmpeg::{self, Info, Job, Out};
use cr_core::project::{gain_at, layout, Project};
use serde_json::{json, Value};
use std::io::Write;
use std::process::Stdio;
use tiny_skia::{IntSize, Pixmap};

/// Runs FFmpeg with bytes going in and coming out. Gives its output and its log.
fn pipe(info: &Info, args: &[String], input: Option<&[u8]>) -> Result<(Vec<u8>, String), String> {
    let mut c = ffmpeg::command(info.ffmpeg.as_deref().unwrap_or("ffmpeg"));
    c.args(["-hide_banner", "-nostats"]).args(args).stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut ch = c.spawn().map_err(|e| format!("Could not start FFmpeg: {e}"))?;
    if let Some(b) = input {
        let _ = ch.stdin.take().unwrap().write_all(b); // one picture: it reads all of it before writing any
    }
    let o = ch.wait_with_output().map_err(|e| e.to_string())?;
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    if !o.status.success() {
        return Err(format!("FFmpeg failed: {}", err.trim().lines().last().unwrap_or("")));
    }
    Ok((o.stdout, err))
}
fn strs(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}
/// Runs `f` for every item, four at a time, keeping the order.
fn few<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let mut out = vec![];
    for group in items.chunks(4) {
        std::thread::scope(|s| {
            let hs: Vec<_> = group.iter().map(|x| s.spawn(|| f(x))).collect();
            out.extend(hs.into_iter().map(|h| h.join().expect("worker")));
        });
    }
    out
}

/* ---------- pictures ---------- */

fn scaled(w: f64, h: f64, long: f64) -> (u32, u32) {
    let k = long / w.max(h).max(1.0);
    let e = |n: f64| ((n * k / 2.0).round() as u32 * 2).max(2);
    (e(w), e(h))
}
fn jpeg(info: &Info, pm: &Pixmap) -> Result<Vec<u8>, String> {
    let size = format!("{}x{}", pm.width(), pm.height());
    pipe(info, &strs(&["-f", "rawvideo", "-pix_fmt", "rgba", "-s", &size, "-i", "-", "-frames:v", "1", "-q:v", "4", "-f", "mjpeg", "-"]), Some(pm.data())).map(|r| r.0)
}
/// The latest time a picture can surely be read from a file.
fn last_picture(duration: f64, fps: f64) -> f64 {
    (duration - 2.0 / fps.max(10.0)).max(0.0)
}

/// The finished video at time `t`, by the same filters as a render, then titles as the render draws them.
fn timeline_frame(info: &Info, p: &Project, t: f64, long: f64) -> Result<Vec<u8>, String> {
    let l = layout(&p.edit.clips);
    let fps = p.edit.settings.fps;
    let o = l.iter().find(|o| t < o.end - 1e-6).or(l.last()).ok_or("The timeline is empty.")?;
    let c = &p.edit.clips[o.index];
    let m = p.media(&c.media_id).filter(|m| !m.missing).ok_or("The footage for this moment is missing. Relink it in Cutting Room.")?;
    let local = (t - o.start).clamp(0.0, (o.dur - 1.0 / fps).max(0.0));
    let (w, h) = scaled(p.edit.settings.w as f64, p.edit.settings.h as f64, long);
    let mut at = c.in_ + local;
    if m.duration > 0.0 {
        at = at.min(last_picture(m.duration, m.fps));
    }
    let clip = ffmpeg::Clip {
        path: m.path.clone(),
        kind: if m.kind == "image" { "image".into() } else { "video".into() },
        in_: at,
        dur: 0.25,
        frame: Some(p.frame_of(c).into()),
        pan_x: c.pan_x,
        pan_y: c.pan_y,
        ..Default::default()
    };
    let job = Job { out: Out { w: w as f64, h: h as f64, fps: Some(fps), ..Default::default() }, clips: vec![clip], ..Default::default() };
    let b = ffmpeg::build_render(&job, info.major)?;
    let mut args = b.args;
    args.extend(strs(&["-filter_complex", &b.script, "-map", "[vout]", "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1", "-map", "[aout]", "-f", "null", "-"]));
    let (mut px, _) = pipe(info, &args, None)?;
    if px.len() != (w * h * 4) as usize {
        return Err(format!("No picture could be read from {} at {}.", m.name, r3(at)));
    }
    let g = gain_at(c.fade_in, c.fade_out, local, o.dur);
    for q in px.chunks_exact_mut(4) {
        for v in &mut q[..3] {
            *v = (*v as f64 * g) as u8;
        }
        q[3] = 255;
    }
    let mut pm = Pixmap::from_vec(px, IntSize::from_wh(w, h).unwrap()).ok_or("bad picture")?;
    for x in p.edit.texts.iter().filter(|x| t >= x.start && t <= x.end && !x.text.trim().is_empty()) {
        cr_core::text::draw_text_layer(&mut pm.as_mut(), x, gain_at(x.fade_in, x.fade_out, t - x.start, x.end - x.start) as f32);
    }
    jpeg(info, &pm)
}

pub fn get_frames(ctx: &Ctx, a: &Value) -> Res {
    let info = ctx.ff()?;
    let (_, p) = tools::read(a)?;
    let times: Vec<f64> = a["times"].as_array().unwrap().iter().filter_map(Value::as_f64).collect();
    if times.len() > 12 {
        return Err("Ask for up to 12 times in one call.".into());
    }
    let long = a["width"].as_f64().unwrap_or(768.0);
    let mut reply = json!({ "revision": revision(&p.edit) });
    let pics = if let Some(m) = a["media"].as_str() {
        let m = find_media(&p, m)?;
        if m.kind == "audio" || m.missing {
            return Err(format!("{} {}.", m.name, if m.missing { "is missing" } else { "is sound only" }));
        }
        if let Some(t) = times.iter().find(|t| m.kind == "video" && m.duration > 0.0 && **t > m.duration) {
            return Err(format!("{t} is past the end of {} ({}).", m.name, r3(m.duration)));
        }
        let (w, h) = scaled(m.width, m.height, long.min(m.width.max(m.height)));
        reply["of"] = json!(m.name);
        few(&times, |t| {
            let at = if m.kind == "image" { 0.0 } else { t.min(last_picture(m.duration, m.fps)) };
            let r = pipe(info, &strs(&["-ss", &ffmpeg::f3(at), "-i", &m.path, "-frames:v", "1", "-vf", &format!("scale={w}:{h}"), "-q:v", "4", "-f", "mjpeg", "-"]), None)?.0;
            if r.is_empty() {
                return Err(format!("No picture could be read from {} at {}.", m.name, r3(at)));
            }
            Ok(r)
        })
    } else {
        if let Some(t) = times.iter().find(|t| **t > p.total() + 0.01) {
            return Err(format!("{t} is past the end of the video ({}).", r3(p.total())));
        }
        reply["of"] = json!("timeline");
        reply["duration"] = json!(r3(p.total()));
        few(&times, |t| timeline_frame(info, &p, *t, long))
    };
    let mut images = vec![];
    for (t, r) in times.iter().zip(pics) {
        images.push((format!("{} s", r3(*t)), r?));
    }
    Ok(Reply { json: reply, images })
}

/* ---------- silence ---------- */

#[derive(Debug, PartialEq, Default)]
struct Heard {
    /// In seconds from the start of what was read.
    quiet: Vec<(f64, f64)>,
    mean: Option<f64>,
    peak: Option<f64>,
}
fn parse_log(log: &str, dur: f64) -> Heard {
    let after = |l: &str, k: &str| l.split_once(k).and_then(|(_, r)| r.split_whitespace().next()).and_then(|x| x.parse::<f64>().ok());
    let mut h = Heard::default();
    let mut open: Option<f64> = None;
    for l in log.lines() {
        if let Some(t) = after(l, "silence_start:") {
            open = Some(t.max(0.0));
        } else if let Some(t) = after(l, "silence_end:") {
            if let Some(s) = open.take() {
                h.quiet.push((s, t.min(dur)));
            }
        }
        h.mean = after(l, "mean_volume:").or(h.mean);
        h.peak = after(l, "max_volume:").or(h.peak);
    }
    if let Some(s) = open {
        h.quiet.push((s, dur));
    }
    h
}

pub fn find_silence(ctx: &Ctx, a: &Value) -> Res {
    let info = ctx.ff()?;
    let (_, p) = tools::read(a)?;
    let db = a["threshold_db"].as_f64().unwrap_or(-35.0);
    let min = a["min_seconds"].as_f64().unwrap_or(0.6);
    let keep = a["keep_seconds"].as_f64().unwrap_or(0.12);
    let only = a["clip"].as_str();
    let l: Vec<_> = layout(&p.edit.clips).into_iter().filter(|o| only.is_none_or(|id| p.edit.clips[o.index].id == id)).collect();
    if l.is_empty() {
        return Err(if only.is_some() { "There is no clip with that id.".into() } else { "The timeline is empty.".into() });
    }
    let heard = few(&l, |o| {
        let c = &p.edit.clips[o.index];
        let m = p.media(&c.media_id)?;
        if m.missing || !m.has_audio || c.mute || m.kind != "video" {
            return None;
        }
        let filter = format!("silencedetect=noise={db}dB:d={min},volumedetect");
        let args = strs(&["-ss", &ffmpeg::f3(c.in_), "-t", &ffmpeg::f3(o.dur), "-i", &m.path, "-vn", "-af", &filter, "-f", "null", "-"]);
        Some(pipe(info, &args, None).map(|(_, log)| parse_log(&log, o.dur)))
    });
    let total = p.total();
    let (mut ranges, mut clips) = (vec![], vec![]);
    let mut sum = 0.0;
    for (o, h) in l.iter().zip(heard) {
        let id = &p.edit.clips[o.index].id;
        let Some(h) = h else {
            clips.push(json!({ "clip": id, "skipped": "no sound of its own, muted, or missing" }));
            continue;
        };
        let h = h?;
        clips.push(json!({ "clip": id, "mean_db": h.mean, "peak_db": h.peak }));
        for (s, e) in h.quiet {
            // Quiet is kept beside speech, not at the very start or end of the video.
            let s = if o.start + s < 0.01 { 0.0 } else { o.start + s + keep };
            let e = if o.start + e > total - 0.01 { total } else { o.start + e - keep };
            if e - s >= 0.1 {
                sum += e - s;
                ranges.push(json!({ "start": r3(s), "end": r3(e) }));
            }
        }
    }
    Ok(json!({ "ranges": ranges, "total_seconds": r3(sum), "clips": clips, "duration": r3(total), "revision": revision(&p.edit) }).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn silence_log_is_read() {
        let log = "[silencedetect @ 0x1] silence_start: 1.5\n[silencedetect @ 0x1] silence_end: 2.75 | silence_duration: 1.25\n[silencedetect @ 0x1] silence_start: 4\n[Parsed_volumedetect_1 @ 0x2] mean_volume: -23.4 dB\n[Parsed_volumedetect_1 @ 0x2] max_volume: -3.0 dB\n";
        assert_eq!(parse_log(log, 6.0), Heard { quiet: vec![(1.5, 2.75), (4.0, 6.0)], mean: Some(-23.4), peak: Some(-3.0) });
    }
}
