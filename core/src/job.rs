//! From a project to an FFmpeg job, and from probed files to project media: shared by the app and the agent tools.

use crate::ffmpeg::{self, Job, Out};
use crate::project::{self, Media, Project};
use serde_json::Value;
use std::path::Path;

/// The render job for the current edit: clips, music, and each title drawn once into a PNG at the output size.
pub fn build(p: &Project, dir: &Path, out: Out) -> Result<Job, String> {
    let mut missing = Vec::new();
    let clips = p
        .edit
        .clips
        .iter()
        .map(|c| {
            let m = p.media(&c.media_id);
            if m.is_none_or(|m| m.missing) {
                missing.push(m.map(|m| m.name.clone()).unwrap_or_else(|| "unknown".into()));
            }
            ffmpeg::Clip {
                path: m.map(|m| m.path.clone()).unwrap_or_default(),
                kind: if m.is_some_and(|m| m.kind == "image") { "image".into() } else { "video".into() },
                in_: c.in_,
                dur: c.dur(),
                has_audio: m.is_some_and(|m| m.has_audio),
                volume: Some(c.volume),
                mute: c.mute,
                fade_in: c.fade_in,
                fade_out: c.fade_out,
                frame: Some(p.frame_of(c).to_string()),
                pan_x: Some(c.pan_x.unwrap_or(0.5)),
                pan_y: Some(c.pan_y.unwrap_or(0.5)),
            }
        })
        .collect();
    let music = p
        .edit
        .music
        .iter()
        .map(|x| {
            let m = p.media(&x.media_id);
            if m.is_none_or(|m| m.missing) {
                missing.push(m.map(|m| m.name.clone()).unwrap_or_else(|| "music".into()));
            }
            ffmpeg::Music { path: m.map(|m| m.path.clone()).unwrap_or_default(), start: x.start, in_: x.in_, dur: x.len(), volume: Some(x.volume), fade_in: x.fade_in, fade_out: x.fade_out }
        })
        .collect();
    if !missing.is_empty() {
        return Err(format!("Missing media: {}. Relink it first.", missing.join(", ")));
    }
    let (w, h) = (out.w as u32, out.h as u32);
    let mut overlays = Vec::new();
    for t in &p.edit.texts {
        if t.text.trim().is_empty() {
            continue;
        }
        // The name follows the look: FFmpeg keeps rereading these files, so one that a running
        // render is using must never be written over.
        let look = crate::util::hash(&crate::util::js_stringify(&serde_json::to_value(t).unwrap_or_default()));
        let rel = format!(".cache/text_{}_{}x{}_{look}.png", t.id, w, h);
        let path = project::abs(dir, &rel);
        if !path.exists() {
            if let Some(d) = path.parent() {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            let tmp = path.with_extension(format!("{}.tmp", crate::util::uid()));
            std::fs::write(&tmp, crate::text::overlay_png(t, w, h)?).map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
        }
        overlays.push(ffmpeg::Overlay { png: path.to_string_lossy().into_owned(), start: t.start, end: t.end, fade_in: t.fade_in, fade_out: t.fade_out });
    }
    Ok(Job { out, clips, overlays, music })
}

/// Adds probed files (`ffmpeg::probe`) to the project. The first video sets the canvas, unless there
/// are clips already or the size was chosen by hand.
pub fn add_media(p: &mut Project, good: &[Value]) {
    for i in good {
        p.media.push(Media {
            id: crate::util::uid(),
            path: i["path"].as_str().unwrap_or("").into(),
            name: i["name"].as_str().unwrap_or("").into(),
            kind: i["kind"].as_str().unwrap_or("video").into(),
            duration: i["duration"].as_f64().unwrap_or(0.0),
            width: i["width"].as_f64().unwrap_or(0.0),
            height: i["height"].as_f64().unwrap_or(0.0),
            fps: i["fps"].as_f64().unwrap_or(0.0),
            has_audio: i["hasAudio"].as_bool().unwrap_or(false),
            size: i["size"].as_f64().unwrap_or(0.0),
            ..Default::default()
        });
    }
    if let Some(v) = good.iter().find(|i| i["kind"] == "video") {
        if p.edit.clips.is_empty() && !p.edit.settings.locked {
            let f = v["fps"].as_f64().unwrap_or(30.0);
            let fps = [24.0, 25.0, 30.0, 50.0, 60.0].into_iter().fold(30.0, |a: f64, b: f64| if (b - f).abs() < (a - f).abs() { b } else { a });
            p.edit.settings.w = (v["width"].as_f64().unwrap_or(1920.0) as u32) & !1;
            p.edit.settings.h = (v["height"].as_f64().unwrap_or(1080.0) as u32) & !1;
            p.edit.settings.fps = fps;
        }
    }
}
