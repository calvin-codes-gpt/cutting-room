//! The notes as text: the markdown and JSON of a review pack (same content as the old notesMd / notesJson),
//! and the names of the files a pack holds.

use cr_core::project::Project;
use cr_core::review::{Note, NoteFrame, Review};
use cr_core::util::{fmt, fmt_file, time_stamp};
use serde_json::{json, Map, Value};
use std::collections::HashSet;

pub const VERDICTS: [(&str, &str); 3] = [("fix", "Fix"), ("think", "Consider"), ("keep", "Keep")];

/// The word for a verdict; anything unknown reads as the first one, like the old vname().
pub fn vname(v: &str) -> &'static str {
    VERDICTS.iter().find(|x| x.0 == v).unwrap_or(&VERDICTS[0]).1
}

pub fn note_count(r: &Review) -> usize {
    r.notes.len()
}

pub fn pad2(n: u32) -> String {
    format!("{n:02}")
}

/// The last part of a path, with either kind of separator.
pub fn base_name(p: &str) -> String {
    p.rsplit(['/', '\\']).next().unwrap_or(p).to_string()
}

/// A file name without its extension.
pub fn stem(p: &str) -> String {
    let b = base_name(p);
    match b.rfind('.') {
        Some(i) if i > 0 => b[..i].to_string(),
        _ => b,
    }
}

/// frames/01_in_00m12s50.jpg: `i` is the note's position (from 1).
pub fn frame_name(i: usize, f: &NoteFrame) -> String {
    format!("frames/{:02}{}_{}.jpg", i, if f.role == "at" { String::new() } else { format!("_{}", f.role) }, fmt_file(f.t))
}
pub fn clip_name(i: usize, n: &Note) -> String {
    format!("clips/{:02}_{}_to_{}.mp4", i, fmt_file(n.start), fmt_file(n.end.unwrap_or(n.start)))
}

/// The clean frame's project-relative path, saved when the note is made.
pub fn img_path(review_id: &str, n: u32, f: &NoteFrame) -> String {
    format!("review/{}/{}_{}_{}.jpg", review_id, pad2(n), f.role, fmt_file(f.t))
}

/// The review as markdown (what "Copy as text" copies and notes.md holds).
pub fn notes_md(p: &Project, r: &Review) -> String {
    notes_md_with(p, r, &HashSet::new())
}

/// As [`notes_md`], also listing the clip of each note number in `clip_ok`.
pub fn notes_md_with(p: &Project, r: &Review, clip_ok: &HashSet<u32>) -> String {
    let list = r.ordered();
    let cnt = |v: &str| list.iter().filter(|n| n.verdict == v).count();
    let rd = r.source.render_id.as_ref().and_then(|id| p.renders.iter().find(|x| &x.id == id));
    let file = base_name(&r.source.path);
    let mut s = format!("# Review: {}\n\n", if r.title.is_empty() { &file } else { &r.title });
    s += &format!("- Project: {}\n- Video file: {}", p.name, file);
    if let Some(rd) = rd {
        s += &format!(" (render from {}, {})", time_stamp(rd.created), fmt(rd.duration));
    }
    s += &format!("\n- Reviewed: {}\n", time_stamp(r.updated.filter(|u| *u > 0.0).unwrap_or(r.created)));
    s += &format!("- Notes: {} ({} fix, {} consider, {} keep)\n- Timestamps are minutes:seconds.hundredths from the start of the file.\n\n", list.len(), cnt("fix"), cnt("think"), cnt("keep"));
    for (i, n) in list.iter().enumerate() {
        let k = i + 1;
        s += &format!("## {} | {}", pad2(k as u32), fmt(n.start));
        if let Some(e) = n.end {
            s += &format!(" to {}", fmt(e));
        }
        s += &format!(" | {}", vname(&n.verdict).to_uppercase());
        if !n.tags.is_empty() {
            s += &format!(" | {}", n.tags.join(", "));
        }
        s += &format!("\n\n{}\n\n", if n.text.is_empty() { "(no text)" } else { &n.text });
        for f in &n.frames {
            s += &format!("- Frame{} at {}: {}{}\n", if f.role == "at" { String::new() } else { format!(" ({})", f.role) }, fmt(f.t), frame_name(k, f), if f.strokes.is_empty() { "" } else { " (drawn on)" });
        }
        if n.end.is_some() && clip_ok.contains(&n.n) {
            s += &format!("- Clip: {}\n", clip_name(k, n));
        }
        s.push('\n');
    }
    s
}

/// A number as JSON.stringify writes it: whole numbers without ".0".
fn num(x: f64) -> Value {
    if x.fract() == 0.0 && x.abs() < 1e15 {
        Value::from(x as i64)
    } else {
        Value::from(x)
    }
}
/// +x.toFixed(3)
fn r3(x: f64) -> Value {
    num((x * 1000.0).round() / 1000.0)
}

/// The review as JSON (what notes.json holds).
pub fn notes_json(p: &Project, r: &Review) -> Value {
    let mut o = Map::new();
    o.insert("title".into(), json!(r.title));
    o.insert("project".into(), json!(p.name));
    o.insert("video".into(), json!(r.source.path));
    let notes: Vec<Value> = r
        .ordered()
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let mut m = Map::new();
            m.insert("number".into(), json!(i + 1));
            m.insert("start".into(), r3(n.start));
            m.insert("end".into(), n.end.map(r3).unwrap_or(Value::Null));
            m.insert("startLabel".into(), json!(fmt(n.start)));
            m.insert("endLabel".into(), n.end.map(|e| json!(fmt(e))).unwrap_or(Value::Null));
            m.insert("verdict".into(), json!(n.verdict));
            m.insert("tags".into(), json!(n.tags));
            m.insert("text".into(), json!(n.text));
            let frames: Vec<Value> = n.frames.iter().map(|f| json!({ "role": f.role, "time": r3(f.t), "file": frame_name(i + 1, f), "drawnOn": !f.strokes.is_empty() })).collect();
            m.insert("frames".into(), Value::Array(frames));
            Value::Object(m)
        })
        .collect();
    o.insert("notes".into(), Value::Array(notes));
    Value::Object(o)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use cr_core::project::RenderRec;

    pub fn sample() -> (Project, Review) {
        let mut p = Project::blank("The Chip War");
        p.renders.push(RenderRec { id: "r1".into(), path: "C:\\x\\Chip v1.mp4".into(), name: "Chip v1.mp4".into(), created: 1_700_000_000_000.0, duration: 62.5, ..Default::default() });
        let mut r: Review = serde_json::from_value(json!({
            "id": "abc", "title": "Chip review", "source": { "path": "C:\\x\\Chip v1.mp4", "renderId": "r1", "mediaId": null },
            "created": 1_700_000_000_000.0, "seq": 3,
            "notes": [
                { "n": 2, "start": 20.0, "end": 24.25, "text": "Cut is late", "verdict": "think", "tags": ["Pacing", "Sync"],
                  "frames": [ { "t": 20.0, "role": "in", "strokes": [] }, { "t": 24.25, "role": "out", "strokes": [ { "k": "pen", "c": "#fff", "p": [[0, 0], [1, 1]] } ] } ] },
                { "n": 1, "start": 12.5, "end": null, "text": "", "verdict": "fix", "tags": [],
                  "frames": [ { "t": 12.5, "role": "at", "strokes": [] } ] },
                { "n": 3, "start": 40.0, "end": null, "text": "Nice", "verdict": "keep", "tags": ["Story"], "frames": [ { "t": 40.0, "role": "at", "strokes": [] } ] }
            ]
        }))
        .unwrap();
        r.updated = None;
        (p, r)
    }

    #[test]
    fn markdown_matches_the_old_layout() {
        let (p, r) = sample();
        let md = notes_md(&p, &r);
        let (stamp_created, stamp_rev) = (time_stamp(1_700_000_000_000.0), time_stamp(1_700_000_000_000.0));
        assert!(md.starts_with("# Review: Chip review\n\n- Project: The Chip War\n- Video file: Chip v1.mp4 (render from "));
        assert!(md.contains(&format!("(render from {stamp_created}, 01:02.50)\n- Reviewed: {stamp_rev}\n")));
        assert!(md.contains("- Notes: 3 (1 fix, 1 consider, 1 keep)\n- Timestamps are minutes:seconds.hundredths from the start of the file.\n\n## 01 | 00:12.50 | FIX\n\n(no text)\n\n- Frame at 00:12.50: frames/01_00m12s50.jpg\n\n"));
        assert!(md.contains("## 02 | 00:20.00 to 00:24.25 | CONSIDER | Pacing, Sync\n\nCut is late\n\n- Frame (in) at 00:20.00: frames/02_in_00m20s00.jpg\n- Frame (out) at 00:24.25: frames/02_out_00m24s25.jpg (drawn on)\n\n"));
        assert!(!md.contains("- Clip:"));
        let md2 = notes_md_with(&p, &r, &[2].into_iter().collect());
        assert!(md2.contains("- Clip: clips/02_00m20s00_to_00m24s25.mp4\n"));
    }

    #[test]
    fn json_has_the_old_keys() {
        let (p, r) = sample();
        let j = notes_json(&p, &r);
        assert_eq!(j["title"], "Chip review");
        assert_eq!(j["project"], "The Chip War");
        assert_eq!(j["video"], "C:\\x\\Chip v1.mp4");
        let n = &j["notes"];
        assert_eq!(n.as_array().unwrap().len(), 3);
        assert_eq!(n[0]["number"], 1);
        assert_eq!(n[0]["start"], 12.5);
        assert_eq!(n[0]["end"], Value::Null);
        assert_eq!(n[1]["endLabel"], "00:24.25");
        assert_eq!(n[1]["verdict"], "think");
        assert_eq!(n[1]["frames"][1], json!({ "role": "out", "time": 24.25, "file": "frames/02_out_00m24s25.jpg", "drawnOn": true }));
        let text = serde_json::to_string_pretty(&j).unwrap();
        assert!(text.contains("\"start\": 20,\n"), "whole numbers are written like JavaScript does: {text}");
        let keys: Vec<&String> = n[0].as_object().unwrap().keys().collect();
        assert_eq!(keys, ["number", "start", "end", "startLabel", "endLabel", "verdict", "tags", "text", "frames"]);
    }

    #[test]
    fn names() {
        assert_eq!(base_name("C:\\a\\b.mp4"), "b.mp4");
        assert_eq!(stem("/a/b.final.mp4"), "b.final");
        assert_eq!(vname("nope"), "Fix");
        let f = NoteFrame { t: 62.5, role: "in".into(), ..Default::default() };
        assert_eq!(img_path("id1", 3, &f), "review/id1/03_in_01m02s50.jpg");
    }
}
