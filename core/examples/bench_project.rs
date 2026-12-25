//! Makes a test project from the sample media (see `npm run test:rust`):
//!   cargo run -p cr-core --example bench_project -- <parent folder> [media folder]
use cr_core::{ffmpeg, project};
use std::path::PathBuf;

fn main() {
    let mut a = std::env::args().skip(1);
    let parent = PathBuf::from(a.next().expect("parent folder"));
    let media = a.next().map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("cutting-room-test"));
    let info = ffmpeg::locate(None);
    let probe = info.ffprobe.clone().expect("ffprobe");
    std::fs::create_dir_all(&parent).unwrap();
    let dir = project::create("Bench", &parent).unwrap();
    let mut l = project::load(&dir).unwrap();
    let p = &mut l.project;
    for f in ["a.mp4", "b_noaudio.mp4", "music.mp3", "still.png", "portrait.mp4"] {
        let i = ffmpeg::probe(&probe, &media.join(f).to_string_lossy());
        assert_eq!(i["ok"], true, "{f}: {i}");
        p.media.push(project::Media {
            id: cr_core::util::uid(),
            path: i["path"].as_str().unwrap().into(),
            name: i["name"].as_str().unwrap().into(),
            kind: i["kind"].as_str().unwrap().into(),
            duration: i["duration"].as_f64().unwrap_or(0.0),
            width: i["width"].as_f64().unwrap_or(0.0),
            height: i["height"].as_f64().unwrap_or(0.0),
            fps: i["fps"].as_f64().unwrap_or(0.0),
            has_audio: i["hasAudio"].as_bool().unwrap_or(false),
            size: i["size"].as_f64().unwrap_or(0.0),
            ..Default::default()
        });
    }
    let m = p.media.clone();
    for i in [0, 1, 4, 3] {
        let x = &m[i];
        p.edit.clips.push(project::Clip { id: cr_core::util::uid(), media_id: x.id.clone(), in_: 0.0, out: if x.kind == "image" { 3.0 } else { x.duration }, ..Default::default() });
    }
    p.edit.clips[0].fade_in = 0.5;
    p.edit.music.push(project::MusicItem { id: cr_core::util::uid(), media_id: m[2].id.clone(), start: 0.0, in_: 0.0, out: m[2].duration, volume: 0.35, fade_in: 1.0, fade_out: 2.0, extra: Default::default() });
    p.edit.texts.push(project::TextLayer { start: 0.5, end: 4.0, text: "Native preview".into(), ..Default::default() });
    p.edit.settings.w = m[0].width as u32;
    p.edit.settings.h = m[0].height as u32;
    project::save(&l.dir, &l.project).unwrap();
    println!("{}", dir.display());
}
