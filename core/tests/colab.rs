//! Colab pack test: builds a pack from sample media, then renders it with the pack's own
//! render.py (needs Python 3) exactly as Colab would, and checks the result.
mod common;
use common::*;
use cr_core::colab::{self, DriveRoot, PackOpts};
use cr_core::ffmpeg::Job;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn python() -> Option<(String, Vec<String>)> {
    for (bin, pre) in [("python3", vec![]), ("py", vec!["-3".to_string()]), ("python", vec![])] {
        let r = cr_core::ffmpeg::run(bin, &[pre.clone(), vec!["--version".into()]].concat());
        if r.code == 0 && (r.out.clone() + &r.err).contains("Python 3") {
            return Some((bin.into(), pre));
        }
    }
    None
}
fn run_py(py: &(String, Vec<String>), script: &Path, args: &[&str]) -> (i32, String) {
    let mut a = py.1.clone();
    a.push(script.to_string_lossy().into_owned());
    a.extend(args.iter().map(|s| s.to_string()));
    let o = cr_core::ffmpeg::command(&py.0).args(&a).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr))
}

#[test]
fn drive_mapping() {
    let root = std::path::absolute("/gd/My Drive").unwrap();
    let fake = [DriveRoot { root: root.to_string_lossy().into_owned(), colab: "/content/drive/MyDrive".into() }];
    let inside = root.join("Cutting Room Colab").join("X colab");
    assert_eq!(colab::colab_path_for(&inside, &fake).as_deref(), Some("/content/drive/MyDrive/Cutting Room Colab/X colab"));
    assert_eq!(colab::colab_path_for(&root, &fake).as_deref(), Some("/content/drive/MyDrive"));
    assert_eq!(colab::colab_path_for(&std::path::absolute("/elsewhere/X colab").unwrap(), &fake), None);
    assert_eq!(colab::colab_path_for(&std::path::absolute("/gd/My Drive2/x").unwrap(), &fake), None, "a sibling folder is not inside");
    println!("drive mapping ok; Google Drive folders here: {:?}", colab::drive_roots().iter().map(|r| &r.root).collect::<Vec<_>>());
}

#[test]
fn pack_and_render_py() {
    let i = info();
    make_media(&i);
    // a.mp4 is used twice: it must be copied once.
    let job: Job = serde_json::from_value(json!({
        "out": { "path": "ignored.mp4", "w": 1280, "h": 720, "fps": 30, "crf": 23, "preset": "veryfast", "abr": "160k" },
        "clips": [
            { "path": p("a.mp4"), "kind": "video", "in": 1, "dur": 2, "hasAudio": true, "volume": 1, "fadeIn": 0.3 },
            { "path": p("b_noaudio.mp4"), "kind": "video", "in": 0.5, "dur": 2, "hasAudio": false },
            { "path": p("a.mp4"), "kind": "video", "in": 4, "dur": 1.5, "hasAudio": true, "volume": 0.8 },
            { "path": p("still.png"), "kind": "image", "in": 0, "dur": 1, "hasAudio": false, "fadeOut": 0.4 }
        ],
        "overlays": [{ "png": p("overlay.png"), "start": 1, "end": 3, "fadeIn": 0.2, "fadeOut": 0.2 }],
        "music": [{ "path": p("music.mp3"), "start": 1, "in": 2, "dur": 8, "volume": 0.3, "fadeIn": 0.5, "fadeOut": 0.5 }]
    }))
    .unwrap();
    let expect = 2.0 + 2.0 + 1.5 + 1.0;
    let parent: PathBuf = dir().join("colab-parent-rs");
    let _ = std::fs::remove_dir_all(&parent);
    let opts = PackOpts { job: &job, parent: &parent, name: "Test Video", project: Some("Test"), edit_hash: Some("abc123"), roots: &[] };
    let mut ticks = 0;
    let pk = colab::make_pack(&opts, |_| ticks += 1).unwrap();
    assert_eq!(pk.files, 5, "five unique media files");
    let pd = PathBuf::from(&pk.dir);
    for f in ["job.json", "filter.txt", "render.py", "Render on Colab.ipynb", "README.txt"] {
        assert!(pd.join(f).exists(), "{f}");
    }
    let meta: Value = serde_json::from_str(&std::fs::read_to_string(pd.join("job.json")).unwrap()).unwrap();
    assert_eq!(meta["editHash"], "abc123");
    assert_eq!(meta["cuttingRoomColab"], 1);
    let args: Vec<&str> = meta["inputArgs"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(args.iter().all(|a| !a.contains('\\') && !a.contains(":/") && !a.contains(":\\")), "paths are portable: {args:?}");
    assert!(args.iter().filter(|a| a.starts_with("media/")).count() >= 5);
    let nb: Value = serde_json::from_str(&std::fs::read_to_string(&pk.notebook).unwrap()).unwrap();
    assert_eq!(nb["nbformat"], 4);
    assert!(nb["cells"].as_array().unwrap().len() >= 5);
    assert_eq!(nb["metadata"]["accelerator"], "GPU");
    let cell1: String = nb["cells"][1]["source"].as_array().unwrap().iter().map(|s| s.as_str().unwrap()).collect();
    assert!(cell1.contains("/content/drive/MyDrive/Test Video colab"), "PACK_DIR guess for a folder outside Drive");
    println!("pack ok: {} files, {} bytes, {ticks} progress ticks", pk.files, pk.bytes);

    let again = colab::make_pack(&opts, |_| {}).unwrap();
    assert!(again.skipped >= 4, "unchanged media is not copied again ({})", again.skipped);
    println!("refresh ok: skipped {} copied {}", again.skipped, again.copied);

    let Some(py) = python() else {
        println!("Python 3 not found: skipping render.py checks");
        return;
    };
    let script = pd.join("render.py");
    let ffm = i.ffmpeg.clone().unwrap();

    // 1. CPU render straight from the pack, with this machine's FFmpeg.
    let (code, out) = run_py(&py, &script, &["--encoder", "cpu", "--ffmpeg", &ffm]);
    assert_eq!(code, 0, "render.py cpu:\n{out}");
    let out1 = pd.join("output").join("Test Video.mp4");
    let o1 = probe(&i, &out1.to_string_lossy());
    let d1 = o1["duration"].as_f64().unwrap();
    assert!((d1 - expect).abs() < 0.15, "duration {d1}");
    assert_eq!(o1["width"].as_i64(), Some(1280));
    assert_eq!(o1["hasAudio"], true);
    println!("render.py cpu ok: {d1} s");

    // 2. Auto encoder (NVENC if there is an NVIDIA GPU), via a local work folder like Colab.
    let work = dir().join("colab-work-rs");
    let _ = std::fs::remove_dir_all(&work);
    let (code, out) = run_py(&py, &script, &["--encoder", "auto", "--ffmpeg", &ffm, "--work", &work.to_string_lossy()]);
    assert_eq!(code, 0, "render.py auto + work:\n{out}");
    let out2 = pd.join("output").join("Test Video (2).mp4");
    assert!(out2.exists(), "second render does not overwrite the first");
    let last: Value = serde_json::from_str(&std::fs::read_to_string(pd.join("output").join("last-render.json")).unwrap()).unwrap();
    println!("render.py auto ok: encoder {}", last["encoder"]);

    // 3. Outputs show up for "Bring it in", newest first, with the pack's edit hash.
    let outs = colab::outputs(&pd);
    assert_eq!(outs["files"].as_array().unwrap().len(), 2);
    assert_eq!(outs["editHash"], "abc123");
    assert_eq!(colab::pack_for_file(&out1)["editHash"], "abc123");
    assert_eq!(colab::pack_for_file(Path::new(&p("a.mp4"))), Value::Null);

    // 4. A half-synced file is caught before rendering.
    let victim = meta["media"][0]["file"].as_str().unwrap().split('/').fold(pd.clone(), |d, x| d.join(x));
    let keep = std::fs::read(&victim).unwrap();
    std::fs::write(&victim, &keep[..keep.len() / 2]).unwrap();
    let (code, out) = run_py(&py, &script, &["--encoder", "cpu", "--ffmpeg", &ffm]);
    std::fs::write(&victim, &keep).unwrap();
    assert_ne!(code, 0);
    assert!(out.contains("still be uploading"), "explains the incomplete file:\n{out}");
    println!("incomplete media caught ok");
}

#[test]
fn missing_media_is_named() {
    let job: Job = serde_json::from_value(json!({ "out": { "path": "x.mp4", "w": 640, "h": 360 }, "clips": [{ "path": p("nope.mp4"), "kind": "video", "dur": 1 }] })).unwrap();
    let e = colab::plan(&job).err().unwrap();
    assert!(e.contains("nope.mp4"), "{e}");
}
