//! Sample media for the tests, made with FFmpeg in <temp>/cutting-room-test (shared with the UI test).
#![allow(dead_code)]

use cr_core::ffmpeg::{self, Info};
use std::path::PathBuf;
use std::sync::Once;

pub fn dir() -> PathBuf {
    std::env::temp_dir().join("cutting-room-test")
}
pub fn p(name: &str) -> String {
    dir().join(name).to_string_lossy().into_owned()
}

pub fn info() -> Info {
    let i = ffmpeg::locate(None);
    assert!(i.ok, "ffmpeg + ffprobe found");
    i
}

static MAKE: Once = Once::new();

pub fn make_media(info: &Info) {
    MAKE.call_once(|| {
        std::fs::create_dir_all(dir()).unwrap();
        let gen: &[(&str, &[&str])] = &[
            ("a.mp4", &["-f", "lavfi", "-i", "testsrc2=size=1920x1080:rate=30:duration=6", "-f", "lavfi", "-i", "sine=frequency=440:duration=6", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"]),
            ("b_noaudio.mp4", &["-f", "lavfi", "-i", "mandelbrot=size=1280x720:rate=25", "-t", "5", "-c:v", "libx264", "-pix_fmt", "yuv420p"]),
            ("portrait.mp4", &["-f", "lavfi", "-i", "smptebars=size=720x1280:rate=30", "-f", "lavfi", "-i", "sine=frequency=660:duration=4", "-t", "4", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"]),
            ("still.png", &["-f", "lavfi", "-i", "color=c=0x2a6cff:s=1600x900", "-frames:v", "1"]),
            ("overlay.png", &["-f", "lavfi", "-i", "color=c=0xff3b3b@0.6:s=1920x1080,format=rgba", "-frames:v", "1"]),
            ("music.mp3", &["-f", "lavfi", "-i", "sine=frequency=220:duration=20", "-c:a", "libmp3lame"]),
        ];
        for (name, args) in gen {
            if dir().join(name).exists() {
                continue;
            }
            let mut a: Vec<String> = vec!["-hide_banner".into(), "-y".into()];
            a.extend(args.iter().map(|s| s.to_string()));
            a.push(p(name));
            let r = ffmpeg::run(info.ffmpeg.as_ref().unwrap(), &a);
            assert_eq!(r.code, 0, "make {name}: {}", r.err);
        }
    });
}

pub fn probe(info: &Info, f: &str) -> serde_json::Value {
    ffmpeg::probe(info.ffprobe.as_ref().unwrap(), f)
}
