//! Test render through the app's own Rust render pipeline: a landscape 1080p and a 1080x1920 Short
//! from the sample media (made by `npm run test:rust`).
//! cargo run --release --example test_render -- <output folder>
use cr_core::ffmpeg::{self, Job};
use serde_json::json;
use std::time::Instant;

fn main() {
    let out_dir = std::path::PathBuf::from(std::env::args().nth(1).expect("output folder"));
    std::fs::create_dir_all(&out_dir).unwrap();
    let src = std::env::temp_dir().join("cutting-room-test");
    let s = |n: &str| src.join(n).to_string_lossy().into_owned();
    let info = ffmpeg::locate(None);
    assert!(info.ok, "FFmpeg not found");
    for (name, w, h, frames) in [
        ("Test render 1080p.mp4", 1920, 1080, ["fit", "fit", "fit", "fit"]),
        ("Test render Shorts 1080x1920.mp4", 1080, 1920, ["blur", "fill", "fit", "blur"]),
    ] {
        let job: Job = serde_json::from_value(json!({
            "out": { "path": out_dir.join(name), "w": w, "h": h, "fps": 30, "crf": 18, "preset": "medium", "abr": "192k" },
            "clips": [
                { "path": s("a.mp4"), "kind": "video", "in": 0, "dur": 4, "hasAudio": true, "volume": 0.6, "fadeIn": 0.5, "frame": frames[0] },
                { "path": s("b_noaudio.mp4"), "kind": "video", "in": 0, "dur": 4, "hasAudio": false, "frame": frames[1], "panX": 0.5, "panY": 0.5 },
                { "path": s("portrait.mp4"), "kind": "video", "in": 0, "dur": 3, "hasAudio": true, "volume": 0.4, "frame": frames[2] },
                { "path": s("still.png"), "kind": "image", "in": 0, "dur": 3, "hasAudio": false, "fadeOut": 1, "frame": frames[3] }
            ],
            "music": [{ "path": s("music.mp3"), "start": 0, "in": 0, "dur": 14, "volume": 0.25, "fadeIn": 1, "fadeOut": 2 }]
        }))
        .unwrap();
        let t = Instant::now();
        let r = ffmpeg::render(&info, &job, |_| {}).unwrap().wait();
        assert!(r.ok, "{name}: {:?}\n{}", r.error, r.log);
        let o = ffmpeg::probe(info.ffprobe.as_ref().unwrap(), &r.path);
        println!(
            "{name}: {}x{}, {:.2} s, audio {}, rendered in {:.1} s, {:.1} MB",
            o["width"], o["height"], o["duration"].as_f64().unwrap(), o["hasAudio"],
            t.elapsed().as_secs_f64(), std::fs::metadata(&r.path).unwrap().len() as f64 / 1048576.0
        );
    }
}
