//! Render pipeline test: makes sample media with FFmpeg, renders edits, checks the output.
mod common;
use common::*;
use cr_core::ffmpeg::{self, Job};
use serde_json::json;
use std::sync::{Arc, Mutex};

fn job(v: serde_json::Value) -> Job {
    serde_json::from_value(v).unwrap()
}

#[test]
fn probe_media() {
    let i = info();
    make_media(&i);
    let a = probe(&i, &p("a.mp4"));
    assert_eq!(a["kind"], "video");
    assert_eq!(a["hasAudio"], true);
    assert!((a["duration"].as_f64().unwrap() - 6.0).abs() < 0.2);
    assert_eq!((a["width"].as_i64(), a["height"].as_i64()), (Some(1920), Some(1080)));
    let b = probe(&i, &p("b_noaudio.mp4"));
    assert_eq!(b["kind"], "video");
    assert_eq!(b["hasAudio"], false);
    assert_eq!(probe(&i, &p("still.png"))["kind"], "image");
    assert_eq!(probe(&i, &p("music.mp3"))["kind"], "audio");
    let pt = probe(&i, &p("portrait.mp4"));
    assert_eq!((pt["width"].as_i64(), pt["height"].as_i64()), (Some(720), Some(1280)));
    let bad = probe(&i, &p("does-not-exist.mp4"));
    assert_eq!(bad["ok"], false);
    println!("probe ok");
}

#[test]
fn render_landscape_cancel_and_cut() {
    let i = info();
    make_media(&i);
    let out = p("out-rs.mp4");
    let j = job(json!({
        "out": { "path": out, "w": 1920, "h": 1080, "fps": 30, "crf": 23, "preset": "veryfast", "abr": "160k" },
        "clips": [
            { "path": p("a.mp4"), "kind": "video", "in": 1, "dur": 3, "hasAudio": true, "volume": 1, "fadeIn": 0.5, "fadeOut": 0 },
            { "path": p("b_noaudio.mp4"), "kind": "video", "in": 0.5, "dur": 2, "hasAudio": false, "volume": 1 },
            { "path": p("portrait.mp4"), "kind": "video", "in": 0, "dur": 2, "hasAudio": true, "volume": 0.5, "mute": false },
            { "path": p("still.png"), "kind": "image", "in": 0, "dur": 1.5, "hasAudio": false, "fadeOut": 0.5 }
        ],
        "overlays": [{ "png": p("overlay.png"), "start": 1, "end": 4, "fadeIn": 0.3, "fadeOut": 0.3 }],
        "music": [{ "path": p("music.mp3"), "start": 2, "in": 3, "dur": 10, "volume": 0.3, "fadeIn": 1, "fadeOut": 1 }]
    }));
    let expect = 3.0 + 2.0 + 2.0 + 1.5;
    let last = Arc::new(Mutex::new(0.0));
    let l2 = last.clone();
    let r = ffmpeg::render(&i, &j, move |pr| *l2.lock().unwrap() = pr.pct).unwrap().wait();
    assert!(r.ok, "render ok: {:?}\n{}", r.error, r.log);
    let o = probe(&i, &r.path);
    let d = o["duration"].as_f64().unwrap();
    println!("render ok: {d} s, {}x{}, last progress {:.2}", o["width"], o["height"], *last.lock().unwrap());
    assert!((d - expect).abs() < 0.15, "duration {d} vs {expect}");
    assert_eq!((o["width"].as_i64(), o["height"].as_i64()), (Some(1920), Some(1080)));
    assert_eq!(o["hasAudio"], true);
    assert!(*last.lock().unwrap() > 0.9, "progress reached the end");

    // Audio and video lengths match.
    let st = ffmpeg::run(i.ffprobe.as_ref().unwrap(), &["-v", "error", "-show_entries", "stream=codec_type,duration", "-of", "json", &r.path]);
    let sj: serde_json::Value = serde_json::from_str(&st.out).unwrap();
    let ds: Vec<f64> = sj["streams"].as_array().unwrap().iter().map(|s| s["duration"].as_str().unwrap().parse().unwrap()).collect();
    assert!((ds[0] - ds[1]).abs() < 0.1, "audio and video lengths match: {ds:?}");

    // Cancelling removes the partial file.
    let mut cj = j.clone();
    cj.out.path = p("cancel-rs.mp4");
    std::fs::write(&cj.out.path, "an older video").unwrap();
    cj.out.preset = Some("slow".into());
    let h = ffmpeg::render(&i, &cj, |_| {}).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    h.cancel();
    let r2 = h.wait();
    assert!(r2.cancelled && !r2.ok && !std::path::Path::new(&p("cancel-rs.partial.mp4")).exists(), "cancel removes partial file");
    assert_eq!(std::fs::read_to_string(&cj.out.path).unwrap(), "an older video", "cancelling keeps the video that was there");
    let _ = std::fs::remove_file(&cj.out.path);
    println!("cancel ok");

    // Cutting a clip for a review pack.
    let c = ffmpeg::cut_clip(&i, &serde_json::from_value(json!({ "src": p("a.mp4"), "start": 2, "end": 3.5, "out": p("clip-rs.mp4") })).unwrap());
    assert_eq!(c["ok"], true, "{c}");
    let cp = probe(&i, &p("clip-rs.mp4"));
    assert!((cp["duration"].as_f64().unwrap() - 1.5).abs() < 0.1);
    assert_eq!(cp["width"].as_i64(), Some(1280));
    println!("cut ok");
}

fn top_band_luma(i: &ffmpeg::Info, file: &str, t: f64) -> f64 {
    let r = ffmpeg::run(i.ffmpeg.as_ref().unwrap(), &[
        "-v", "error", "-ss", &t.to_string(), "-i", file, "-frames:v", "1",
        "-vf", "crop=1080:200:0:40,signalstats,metadata=print:key=lavfi.signalstats.YAVG:file=-", "-f", "null", "-",
    ]);
    r.out.split("YAVG=").nth(1).and_then(|s| s.split_whitespace().next()).and_then(|s| s.parse().ok()).unwrap_or(-1.0)
}

#[test]
fn render_vertical_framing() {
    let i = info();
    make_media(&i);
    let j = job(json!({
        "out": { "path": p("vertical-rs.mp4"), "w": 1080, "h": 1920, "fps": 30, "crf": 28, "preset": "veryfast", "abr": "128k" },
        "clips": [
            { "path": p("a.mp4"), "kind": "video", "in": 0, "dur": 1.5, "hasAudio": true, "frame": "fit" },
            { "path": p("a.mp4"), "kind": "video", "in": 1.5, "dur": 1.5, "hasAudio": true, "frame": "blur" },
            { "path": p("a.mp4"), "kind": "video", "in": 3, "dur": 1.5, "hasAudio": true, "frame": "fill", "panX": 0.2, "panY": 0.5 },
            { "path": p("still.png"), "kind": "image", "in": 0, "dur": 1, "frame": "blur" }
        ]
    }));
    let r = ffmpeg::render(&i, &j, |_| {}).unwrap().wait();
    assert!(r.ok, "vertical render: {:?}\n{}", r.error, r.log);
    let o = probe(&i, &r.path);
    assert_eq!((o["width"].as_i64(), o["height"].as_i64()), (Some(1080), Some(1920)));
    assert!((o["duration"].as_f64().unwrap() - 5.5).abs() < 0.15);
    let lv = [top_band_luma(&i, &r.path, 0.7), top_band_luma(&i, &r.path, 2.2), top_band_luma(&i, &r.path, 3.7)];
    println!("vertical ok, top band luma {lv:?}");
    assert!(lv[0] >= 0.0 && lv[0] < 20.0, "fit leaves black bars");
    assert!(lv[1] > 20.0 && lv[2] > 20.0, "blur and fill cover the frame");
}

#[test]
fn render_errors_are_reported() {
    let i = info();
    make_media(&i);
    let j = job(json!({
        "out": { "path": p("broken-rs.mp4"), "w": 640, "h": 360, "fps": 30 },
        "clips": [{ "path": p("not-here.mp4"), "kind": "video", "in": 0, "dur": 1, "hasAudio": false }]
    }));
    let r = ffmpeg::render(&i, &j, |_| {}).unwrap().wait();
    assert!(!r.ok && !r.cancelled);
    assert!(r.error.unwrap_or_default().len() > 0);
    assert!(!std::path::Path::new(&p("broken-rs.mp4")).exists());
}
