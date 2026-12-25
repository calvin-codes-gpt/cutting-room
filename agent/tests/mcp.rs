//! Talks to the real program over MCP: makes a project, cuts the silences, adds a title and music,
//! looks at frames, renders, undoes. Needs FFmpeg; skips quietly without it.

use cr_core::ffmpeg;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Server {
    child: Child,
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
    n: u64,
}
impl Server {
    fn start(data: &Path) -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_cutting-room-agent")).arg("mcp").env("CUTTING_ROOM_USERDATA", data).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        Server { to: child.stdin.take(), from: BufReader::new(child.stdout.take().unwrap()), child, n: 0 }
    }
    fn send(&mut self, method: &str, params: Value) -> u64 {
        self.n += 1;
        writeln!(self.to.as_mut().unwrap(), "{}", json!({ "jsonrpc": "2.0", "id": self.n, "method": method, "params": params })).unwrap();
        self.n
    }
    fn read(&mut self) -> Value {
        let mut l = String::new();
        self.from.read_line(&mut l).unwrap();
        serde_json::from_str(&l).unwrap()
    }
    fn ask(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params);
        let r = self.read();
        assert_eq!(r["id"], id);
        r
    }
    fn raw(&mut self, tool: &str, args: Value) -> Value {
        self.ask("tools/call", json!({ "name": tool, "arguments": args }))["result"].clone()
    }
    fn ok(&mut self, tool: &str, args: Value) -> Value {
        let r = self.raw(tool, args);
        assert!(r["isError"].is_null(), "{tool}: {r}");
        serde_json::from_str(r["content"][0]["text"].as_str().unwrap()).unwrap()
    }
    fn err(&mut self, tool: &str, args: Value) -> String {
        let r = self.raw(tool, args);
        assert_eq!(r["isError"], true, "{tool}: {r}");
        r["content"][0]["text"].as_str().unwrap().into()
    }
    /// Closes stdin, as a client that has finished does.
    fn finish(mut self) {
        self.to = None;
        assert!(self.child.wait().unwrap().success());
    }
}

fn near(a: &Value, b: f64, by: f64) {
    assert!((a.as_f64().unwrap() - b).abs() <= by, "{a} is not near {b}");
}

/// 12 s of video whose sound is on for two seconds, off for one, over and over.
fn media(dir: &Path, bin: &str) -> (PathBuf, PathBuf) {
    let (v, m) = (dir.join("talk.mp4"), dir.join("song.mp3"));
    for (args, out) in [
        (vec!["-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=30:duration=12", "-f", "lavfi", "-i", "aevalsrc='0.3*sin(2*PI*440*t)*lt(mod(t,3),2)':d=12:s=48000", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac"], &v),
        (vec!["-f", "lavfi", "-i", "sine=frequency=220:duration=20"], &m),
    ] {
        let mut a: Vec<String> = vec!["-hide_banner".into(), "-y".into()];
        a.extend(args.into_iter().map(String::from));
        a.push(out.to_string_lossy().into_owned());
        let r = ffmpeg::run(bin, &a);
        assert_eq!(r.code, 0, "{}", r.err);
    }
    (v, m)
}

#[test]
fn an_agent_makes_a_video() {
    let info = ffmpeg::locate(None);
    if !info.ok {
        return;
    }
    let dir = std::env::temp_dir().join(format!("cr-agent-{}", cr_core::util::uid()));
    let data = dir.join("data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("settings.json"), json!({ "projectsDir": dir.join("projects") }).to_string()).unwrap();
    let (video, song) = media(&dir, info.ffmpeg.as_ref().unwrap());

    let mut s = Server::start(&data);
    let r = s.ask("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }));
    assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
    assert!(s.ask("tools/list", json!({}))["result"]["tools"].as_array().unwrap().len() > 15);
    assert_eq!(s.ask("nope", json!({}))["error"]["code"], -32601);
    assert_eq!(s.ask("tools/call", json!({ "name": "nope" }))["error"]["code"], -32602);

    // A project, found by its name from then on.
    s.ok("create_project", json!({ "name": "My Talk" }));
    assert_eq!(s.ok("list_projects", json!({}))["projects"][0]["name"], "My Talk");
    let p = |v: Value| {
        let mut v = v;
        v["project"] = json!("my talk");
        v
    };
    let r = s.ok("import_media", p(json!({ "paths": [video, song, dir.join("gone.mp4")] })));
    assert_eq!((r["media"].as_array().unwrap().len(), r["failed"].as_array().unwrap().len()), (2, 1));
    assert!(s.err("add_clip", p(json!({ "media": "song.mp3" }))).contains("add_music"));
    assert!(s.err("add_clip", p(json!({ "media": "talk.mp4", "to": 99 }))).contains("12"));
    let r = s.ok("add_clip", p(json!({ "media": "talk.mp4" })));
    near(&r["duration"], 12.0, 0.05);
    s.ok("add_text", p(json!({ "text": "Part two", "start": 6.5, "end": 7.5, "size": 90 })));
    let r = s.ok("add_text", p(json!({ "text": "A line that is far too long to ever fit across the whole picture", "start": 1, "end": 2 })));
    assert!(r["warning"].as_str().unwrap().contains("run off"));
    s.ok("undo", p(json!({})));

    // Silences at 2-3, 5-6, 8-9 and 11-12, less what is kept beside speech.
    let q = s.ok("find_silence", p(json!({ "keep_seconds": 0.1 })));
    let r = q["ranges"].as_array().unwrap();
    assert_eq!(r.len(), 4, "{q}");
    near(&r[0]["start"], 2.1, 0.06);
    near(&r[0]["end"], 2.9, 0.06);
    near(&r[3]["end"], 12.0, 0.05);
    let c = s.ok("cut_ranges", p(json!({ "ranges": q["ranges"], "if_revision": q["revision"] })));
    assert_eq!(c["clips"], 4);
    near(&c["duration"], 12.0 - 3.0 * 0.8 - 0.9, 0.15);
    assert!(s.err("cut_ranges", p(json!({ "ranges": [{ "start": 0, "end": 1 }], "if_revision": q["revision"] }))).contains("changed since"));
    s.ok("add_music", p(json!({ "media": "song.mp3" })));
    let g = s.ok("get_project", p(json!({})));
    near(&g["titles"][0]["start"], 6.5 - 1.6, 0.1); // moved along with the footage under it
    near(&g["music"][0]["end"], g["duration"].as_f64().unwrap(), 0.001);
    assert_eq!(g["canvas"]["width"], 1280);

    // Pictures: the title shows only while it is up.
    let t = g["titles"][0]["start"].as_f64().unwrap() + 0.5;
    let r = s.raw("get_frames", p(json!({ "times": [t, 0.5, g["duration"]], "width": 320 })));
    let pics: Vec<&Value> = r["content"].as_array().unwrap().iter().filter(|c| c["type"] == "image").collect();
    assert_eq!(pics.len(), 3, "{r}");
    assert!(pics.iter().all(|c| c["mimeType"] == "image/jpeg" && c["data"].as_str().unwrap().starts_with("/9j/")));
    assert!(s.err("get_frames", p(json!({ "times": [500] }))).contains("past the end"));

    // A long wait does not hold up other requests.
    let id = s.send("tools/call", json!({ "name": "render", "arguments": p(json!({ "quality": "draft", "height_class": 480, "wait_seconds": 300 })) }));
    let ping = s.send("ping", json!({}));
    assert_eq!(s.read()["id"], ping);
    let r = s.read();
    assert_eq!(r["id"], id);
    let r: Value = serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(r["state"], "done", "{r}");
    let out = ffmpeg::probe(info.ffprobe.as_ref().unwrap(), r["path"].as_str().unwrap());
    near(&out["duration"], g["duration"].as_f64().unwrap(), 0.07);
    assert_eq!((&out["height"], &out["hasAudio"]), (&json!(480), &json!(true)));
    assert_eq!(s.ok("get_project", p(json!({})))["renders"][0]["same_as_edit"], true);
    assert!(s.err("render", p(json!({ "name": "My Talk v1" }))).contains("already exists"));

    // Undo goes back step by step, and stops where someone else changed the edit.
    assert_eq!(s.ok("undo", p(json!({})))["undone"], "add music");
    near(&s.ok("undo", p(json!({})))["duration"], 12.0, 0.05);
    s.ok("set_canvas", p(json!({ "shape": "vertical", "height_class": 1080 })));
    let pj = PathBuf::from(g["folder"].as_str().unwrap());
    let mut proj = cr_core::project::load(&pj).unwrap().project;
    assert_eq!((proj.edit.settings.w, proj.edit.settings.frame.as_deref()), (1080, Some("blur")));
    proj.edit.clips[0].volume = 0.5;
    cr_core::project::save(&pj, &proj).unwrap();
    assert!(s.err("undo", p(json!({}))).contains("changed in the app"));

    // Leaving in the middle of a render leaves nothing half-made behind.
    let r = s.ok("render", p(json!({ "quality": "maximum", "height_class": 2160, "name": "Big", "wait_seconds": 0 })));
    assert_eq!(r["state"], "running");
    s.finish();
    let left: Vec<String> = std::fs::read_dir(pj.join("exports")).unwrap().flatten().map(|f| f.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("Big")).collect();
    assert!(left.is_empty(), "{left:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Many cuts must not drift: the render is as long as the timeline says.
#[test]
fn many_cuts_stay_in_step() {
    let info = ffmpeg::locate(None);
    if !info.ok {
        return;
    }
    let dir = std::env::temp_dir().join(format!("cr-agent-{}", cr_core::util::uid()));
    let data = dir.join("data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("settings.json"), json!({ "projectsDir": dir.join("projects") }).to_string()).unwrap();
    let (video, _) = media(&dir, info.ffmpeg.as_ref().unwrap());
    let mut s = Server::start(&data);
    s.ok("create_project", json!({ "name": "Cuts" }));
    s.ok("import_media", json!({ "project": "Cuts", "paths": [video] }));
    s.ok("add_clip", json!({ "project": "Cuts", "media": "talk.mp4" }));
    let ranges: Vec<Value> = (0..30).map(|i| json!({ "start": 0.2 + i as f64 * 0.39, "end": 0.2 + i as f64 * 0.39 + 0.137 })).collect();
    let c = s.ok("cut_ranges", json!({ "project": "Cuts", "ranges": ranges }));
    assert_eq!(c["cuts"], 30);
    let r = s.ok("render", json!({ "project": "Cuts", "quality": "draft", "height_class": 480, "wait_seconds": 600 }));
    let out = ffmpeg::probe(info.ffprobe.as_ref().unwrap(), r["path"].as_str().unwrap());
    near(&out["duration"], c["duration"].as_f64().unwrap(), 0.05);
    s.finish();
    let _ = std::fs::remove_dir_all(&dir);
}
