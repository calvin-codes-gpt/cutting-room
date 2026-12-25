//! Looking at projects and changing the edit.

use crate::tools::{self, find_dir, Ctx, Res};
use cr_core::ffmpeg;
use cr_core::job;
use cr_core::project::{self, layout, Clip, Edit, Media, MusicItem, Project, TextLayer};
use cr_core::settings::Settings;
use cr_core::util::{js_stringify, nearest_tier, now_ms, shape_of, size_for, uid};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The shortest piece of video worth having.
const MIN: f64 = 0.05;

pub fn r3(n: f64) -> f64 {
    (n * 1000.0).round() / 1000.0 + 0.0 // never "-0.0"
}
fn n(a: &Value, k: &str) -> Option<f64> {
    a[k].as_f64()
}
fn st<'a>(a: &'a Value, k: &str) -> Option<&'a str> {
    a[k].as_str()
}

/// Names the edit as it is now; any change to clips, titles, music or canvas gives another.
pub fn revision(e: &Edit) -> String {
    cr_core::util::hash(&js_stringify(&serde_json::to_value(e).unwrap_or(Value::Null)))
}

/* ---------- changing a project ---------- */

fn undo_file(dir: &Path) -> PathBuf {
    dir.join(".cache").join("agent-undo.json")
}
fn undo_list(dir: &Path) -> Vec<Value> {
    std::fs::read_to_string(undo_file(dir)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}
fn save_undo(dir: &Path, l: &[Value]) -> Result<(), String> {
    let f = undo_file(dir);
    let _ = std::fs::create_dir_all(f.parent().unwrap());
    std::fs::write(f, json!(l).to_string()).map_err(|e| format!("Could not save the undo step: {e}"))
}

/// Reads, changes and saves a project in one go, with the project locked and an undo step kept.
/// If `f` fails nothing is saved.
fn change(a: &Value, what: &str, f: impl FnOnce(&mut Project) -> Result<Value, String>) -> Res {
    let dir = find_dir(a)?;
    let _l = project::lock(&dir)?;
    let mut p = tools::open(&dir)?;
    let was = revision(&p.edit);
    if let Some(r) = st(a, "if_revision").filter(|r| *r != was) {
        return Err(format!("The edit has changed since revision {r} (it is now {was}), so nothing was done. Call get_project again."));
    }
    let before = p.edit.clone();
    let mut out = f(&mut p)?;
    project::normalise(&mut p, &dir);
    let now = revision(&p.edit);
    if now != was {
        let mut u = undo_list(&dir);
        u.push(json!({ "what": what, "at": now_ms(), "before": before, "after": now }));
        let skip = u.len().saturating_sub(30);
        save_undo(&dir, &u[skip..])?;
    }
    p.updated = now_ms();
    project::save(&dir, &p)?;
    out["revision"] = json!(now);
    out["duration"] = json!(r3(p.total()));
    Ok(out.into())
}

pub fn undo(_: &Ctx, a: &Value) -> Res {
    let dir = find_dir(a)?;
    let _l = project::lock(&dir)?;
    let mut p = tools::open(&dir)?;
    let mut u = undo_list(&dir);
    let Some(last) = u.pop() else { return Err("There is nothing to undo.".into()) };
    if last["after"] != json!(revision(&p.edit)) {
        return Err("The edit was changed in the app after the last change made here, so undoing could lose that work. Nothing was done.".into());
    }
    p.edit = serde_json::from_value(last["before"].clone()).map_err(|e| e.to_string())?;
    p.updated = now_ms();
    project::save(&dir, &p)?;
    save_undo(&dir, &u)?;
    Ok(json!({ "undone": last["what"], "more": u.len(), "revision": revision(&p.edit), "duration": r3(p.total()) }).into())
}

/// Adds a finished render to the project's list, as the app does.
pub fn add_render(dir: &Path, rec: project::RenderRec) -> Result<(), String> {
    let _l = project::lock(dir)?;
    let mut p = tools::open(dir)?;
    p.renders.retain(|x| x.path != rec.path);
    p.renders.push(rec);
    p.updated = now_ms();
    project::save(dir, &p)
}

/* ---------- looking ---------- */

pub fn list_projects(_: &Ctx, _: &Value) -> Res {
    let mut v: Vec<(f64, Value)> = tools::known()
        .iter()
        .filter_map(|d| {
            let j: Value = serde_json::from_str(&std::fs::read_to_string(d.join("project.json")).ok()?).ok()?;
            let at = j["updated"].as_f64().unwrap_or(0.0);
            let when = cr_core::util::time_stamp(at);
            Some((at, json!({ "name": j["name"], "folder": d.to_string_lossy(), "changed": when, "clips": j["edit"]["clips"].as_array().map_or(0, Vec::len) })))
        })
        .collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok(json!({ "projects": v.into_iter().map(|x| x.1).collect::<Vec<_>>() }).into())
}

pub fn create_project(_: &Ctx, a: &Value) -> Res {
    let name = st(a, "name").unwrap_or("").trim();
    if name.is_empty() {
        return Err("Give the project a name.".into());
    }
    let dir = project::create(name, &Settings::load().projects_dir())?;
    Ok(json!({ "project": dir.to_string_lossy(), "name": name }).into())
}

fn show_clip(p: &Project, i: usize, start: f64) -> Value {
    let c = &p.edit.clips[i];
    let m = p.media(&c.media_id);
    let mut v = json!({ "id": c.id, "media": m.map(|m| m.name.clone()), "start": r3(start), "end": r3(start + c.dur()), "from": r3(c.in_), "to": r3(c.out) });
    // Only what differs from a plain clip, to keep long timelines short.
    for (k, on, x) in [
        ("volume", c.volume != 1.0, json!(c.volume)),
        ("mute", c.mute, json!(true)),
        ("fade_in", c.fade_in > 0.0, json!(c.fade_in)),
        ("fade_out", c.fade_out > 0.0, json!(c.fade_out)),
        ("framing", c.frame.is_some(), json!(c.frame)),
        ("pan_x", c.pan_x.is_some(), json!(c.pan_x)),
        ("pan_y", c.pan_y.is_some(), json!(c.pan_y)),
        ("missing", m.is_none_or(|m| m.missing), json!(true)),
    ] {
        if on {
            v[k] = x;
        }
    }
    v
}
fn show_text(t: &TextLayer) -> Value {
    json!({
        "id": t.id, "text": t.text, "start": r3(t.start), "end": r3(t.end), "font": t.font, "size": t.size, "color": t.color,
        "x": r3(t.x), "y": r3(t.y), "align": t.align, "upper": t.upper, "outline": if t.st.on { t.st.w } else { 0.0 },
        "box": t.box_.on, "fade_in": t.fade_in, "fade_out": t.fade_out,
    })
}
fn show_music(p: &Project, x: &MusicItem) -> Value {
    json!({
        "id": x.id, "media": p.media(&x.media_id).map(|m| m.name.clone()), "start": r3(x.start), "end": r3(x.start + x.len()),
        "from": r3(x.in_), "to": r3(x.out), "volume": x.volume, "fade_in": x.fade_in, "fade_out": x.fade_out,
    })
}
fn show_media(m: &Media) -> Value {
    let mut v = json!({ "id": m.id, "name": m.name, "kind": m.kind, "path": m.path });
    if m.kind != "image" {
        v["duration"] = json!(r3(m.duration));
        v["has_audio"] = json!(m.has_audio);
    }
    if m.width > 0.0 {
        v["size"] = json!(format!("{}x{}", m.width, m.height));
    }
    if m.missing {
        v["missing"] = json!(true);
    }
    v
}
fn canvas(p: &Project) -> Value {
    let s = &p.edit.settings;
    json!({ "width": s.w, "height": s.h, "fps": s.fps, "framing": s.frame.as_deref().unwrap_or("fit") })
}

pub fn get_project(_: &Ctx, a: &Value) -> Res {
    let (dir, p) = tools::read(a)?;
    let hash = p.edit_hash();
    Ok(json!({
        "name": p.name, "folder": dir.to_string_lossy(), "revision": revision(&p.edit), "duration": r3(p.total()),
        "canvas": canvas(&p),
        "media": p.media.iter().map(show_media).collect::<Vec<_>>(),
        "clips": layout(&p.edit.clips).iter().map(|o| show_clip(&p, o.index, o.start)).collect::<Vec<_>>(),
        "titles": p.edit.texts.iter().map(show_text).collect::<Vec<_>>(),
        "music": p.edit.music.iter().map(|x| show_music(&p, x)).collect::<Vec<_>>(),
        "renders": p.renders.iter().map(|r| json!({ "name": r.name, "path": r.path, "same_as_edit": r.edit_hash.as_deref() == Some(&hash) })).collect::<Vec<_>>(),
        "review_notes": p.reviews.iter().map(|r| r.notes.len()).sum::<usize>(),
    })
    .into())
}

pub fn get_notes(_: &Ctx, a: &Value) -> Res {
    let (_, p) = tools::read(a)?;
    let hash = p.edit_hash();
    let l = layout(&p.edit.clips);
    let mut reviews = vec![];
    for r in p.reviews.iter().filter(|r| !r.notes.is_empty()) {
        let render = p.renders.iter().find(|x| Some(&x.id) == r.source.render_id.as_ref());
        let same = render.is_some_and(|x| x.edit_hash.as_deref() == Some(&hash));
        let media = r.source.media_id.as_deref();
        // A time in what was reviewed, as times on the timeline.
        let place = |t: f64| -> Vec<f64> {
            if same {
                return vec![r3(t)];
            }
            l.iter()
                .map(|o| (o.start, &p.edit.clips[o.index]))
                .filter(|(_, c)| Some(c.media_id.as_str()) == media && t >= c.in_ && t < c.out)
                .map(|(start, c)| r3(start + t - c.in_))
                .collect()
        };
        let notes: Vec<Value> = r
            .ordered()
            .iter()
            .map(|n| {
                json!({
                    "time": r3(n.start), "end": n.end.map(r3), "verdict": n.verdict, "tags": n.tags, "text": n.text,
                    "has_drawing": n.frames.iter().any(|f| !f.strokes.is_empty()), "on_timeline": place(n.start),
                })
            })
            .collect();
        let about = if same {
            "A render of the edit as it is now: note times are timeline times."
        } else if media.is_some() {
            "A source file: note times are in that file; on_timeline says where they fall in the edit, if anywhere."
        } else {
            "A render of an older version of the edit: times may no longer match the timeline. Check with get_frames."
        };
        reviews.push(json!({ "review": r.title, "of": r.source.path, "about": about, "notes": notes }));
    }
    Ok(json!({ "revision": revision(&p.edit), "reviews": reviews }).into())
}

/* ---------- media and canvas ---------- */

/// A media item by id, or by file name when only one has it.
pub fn find_media<'a>(p: &'a Project, want: &str) -> Result<&'a Media, String> {
    if let Some(m) = p.media(want) {
        return Ok(m);
    }
    let v: Vec<&Media> = p.media.iter().filter(|m| m.name.eq_ignore_ascii_case(want)).collect();
    match v[..] {
        [m] => Ok(m),
        [] => Err(format!("There is no media \"{want}\" in this project. It has: {}.", p.media.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", "))),
        _ => Err(format!("More than one file is called \"{want}\". Use its media id.")),
    }
}

pub fn import_media(ctx: &Ctx, a: &Value) -> Res {
    find_dir(a)?;
    let probe = ctx.ff()?.ffprobe.clone().unwrap_or_default();
    // Read the files first: that can take a while, and the project should not be locked meanwhile.
    let mut good: Vec<Value> = vec![];
    let mut bad: Vec<Value> = vec![];
    for path in a["paths"].as_array().unwrap().iter().filter_map(Value::as_str) {
        let f = Path::new(path);
        if !f.is_absolute() || !f.is_file() {
            bad.push(json!({ "path": path, "why": "There is no file with that full path." }));
            continue;
        }
        let path = if cfg!(windows) { path.replace('/', "\\") } else { path.to_string() };
        let i = ffmpeg::probe(&probe, &path);
        if i["ok"] == true {
            good.push(i);
        } else {
            bad.push(json!({ "path": path, "why": i["error"] }));
        }
    }
    if good.is_empty() {
        let l: Vec<String> = bad.iter().map(|b| format!("{}: {}", b["path"].as_str().unwrap_or(""), b["why"].as_str().unwrap_or("could not be read"))).collect();
        return Err(format!("Nothing was imported. {}", l.join(" ")));
    }
    change(a, "import media", |p| {
        let same = |i: &Value, path: &str| i["path"].as_str().is_some_and(|x| x.eq_ignore_ascii_case(path));
        let mut fresh: Vec<Value> = vec![];
        for i in &good {
            if !p.media.iter().any(|m| same(i, &m.path)) && !fresh.iter().any(|x| same(i, x["path"].as_str().unwrap_or(""))) {
                fresh.push(i.clone());
            }
        }
        job::add_media(p, &fresh);
        let media: Vec<Value> = p.media.iter().filter(|m| good.iter().any(|i| same(i, &m.path))).map(show_media).collect();
        Ok(json!({ "media": media, "failed": bad }))
    })
}

pub fn set_canvas(_: &Ctx, a: &Value) -> Res {
    change(a, "set canvas", |p| {
        let s = &mut p.edit.settings;
        let was = shape_of(s.w as f64, s.h as f64);
        let shape = match st(a, "shape") {
            Some("landscape") => "h",
            Some("vertical") => "v",
            Some("square") => "s",
            _ => was,
        };
        if st(a, "shape").is_some() || n(a, "height_class").is_some() {
            let short = n(a, "height_class").map(|h| h as u32).unwrap_or_else(|| nearest_tier(s.w.min(s.h) as f64, shape));
            (s.w, s.h) = size_for(shape, short);
            s.locked = true;
            if shape == "v" && was != "v" && !s.frame_set {
                s.frame = Some("blur".into());
            }
        }
        if let Some(f) = n(a, "fps") {
            s.fps = f;
            s.locked = true;
        }
        if let Some(f) = st(a, "framing") {
            s.frame = Some(f.into());
            s.frame_set = true;
        }
        Ok(json!({ "canvas": canvas(p) }))
    })
}

/* ---------- clips ---------- */

/// Reads from/to for a stretch of a source file.
fn span(a: &Value, m: &Media, was: (f64, f64)) -> Result<(f64, f64), String> {
    let (from, mut to) = (n(a, "from").unwrap_or(was.0), n(a, "to").unwrap_or(was.1));
    if m.kind != "image" && m.duration > 0.0 && n(a, "to").or(n(a, "from")).is_some() {
        if n(a, "to").is_some_and(|t| t > m.duration + 0.05) || from >= m.duration {
            return Err(format!("{} is only {} seconds long.", m.name, r3(m.duration)));
        }
        to = to.min(m.duration);
    }
    if to - from < MIN {
        return Err(format!("\"to\" ({}) must be after \"from\" ({}).", r3(to), r3(from)));
    }
    Ok((from, to))
}
fn clip_look(a: &Value, c: &mut Clip) {
    for (k, v) in [("volume", &mut c.volume), ("fade_in", &mut c.fade_in), ("fade_out", &mut c.fade_out)] {
        if let Some(x) = n(a, k) {
            *v = x;
        }
    }
    if let Some(m) = a["mute"].as_bool() {
        c.mute = m;
    }
    if let Some(f) = st(a, "framing") {
        c.frame = Some(f.into());
    }
    c.pan_x = n(a, "pan_x").or(c.pan_x);
    c.pan_y = n(a, "pan_y").or(c.pan_y);
}
fn clip_at(p: &Project, id: &str) -> Result<usize, String> {
    p.edit.clips.iter().position(|c| c.id == id).ok_or_else(|| format!("There is no clip with id \"{id}\". Use get_project for the ids."))
}
fn shown(p: &Project, id: &str) -> Value {
    layout(&p.edit.clips).iter().find(|o| p.edit.clips[o.index].id == id).map(|o| show_clip(p, o.index, o.start)).unwrap_or(Value::Null)
}

/// Splits the clip under `at`; returns the new, second half's index. None when `at` is on a join.
fn split(p: &mut Project, at: f64) -> Option<usize> {
    let o = *layout(&p.edit.clips).iter().find(|o| at - o.start >= MIN && o.end - at >= MIN)?;
    let c = &mut p.edit.clips[o.index];
    let mut c2 = c.clone();
    c2.id = uid();
    c2.in_ = c.in_ + at - o.start;
    c2.fade_in = 0.0;
    c.out = c2.in_;
    c.fade_out = 0.0;
    p.edit.clips.insert(o.index + 1, c2);
    Some(o.index + 1)
}

pub fn add_clip(_: &Ctx, a: &Value) -> Res {
    change(a, "add clip", |p| {
        let m = find_media(p, st(a, "media").unwrap())?.clone();
        if m.kind == "audio" {
            return Err(format!("{} is sound only. Use add_music.", m.name));
        }
        if n(a, "at").is_some() && n(a, "index").is_some() {
            return Err("Give either \"at\" or \"index\", not both.".into());
        }
        let (in_, out) = span(a, &m, (0.0, if m.kind == "image" { n(a, "from").unwrap_or(0.0) + 5.0 } else { m.duration }))?;
        let mut c = Clip { id: uid(), media_id: m.id.clone(), in_, out, ..Default::default() };
        clip_look(a, &mut c);
        let len = p.edit.clips.len();
        let i = match (n(a, "at"), n(a, "index")) {
            (Some(t), _) if t < p.total() => split(p, t).unwrap_or_else(|| {
                // On or right beside a join: whichever end of the clip there is nearer.
                let l = layout(&p.edit.clips);
                l.iter().find(|o| t < o.end).map_or(len, |o| if t - o.start < o.end - t { o.index } else { o.index + 1 })
            }),
            (_, Some(i)) => (i as usize).min(len),
            _ => len,
        };
        let id = c.id.clone();
        p.edit.clips.insert(i, c);
        Ok(json!({ "clip": shown(p, &id) }))
    })
}
pub fn update_clip(_: &Ctx, a: &Value) -> Res {
    change(a, "update clip", |p| {
        let id = st(a, "clip").unwrap();
        let i = clip_at(p, id)?;
        if n(a, "from").is_some() || n(a, "to").is_some() {
            let m = p.media(&p.edit.clips[i].media_id).cloned().unwrap_or_default();
            let c = &mut p.edit.clips[i];
            (c.in_, c.out) = span(a, &m, (c.in_, c.out))?;
        }
        clip_look(a, &mut p.edit.clips[i]);
        Ok(json!({ "clip": shown(p, id) }))
    })
}
pub fn split_clip(_: &Ctx, a: &Value) -> Res {
    change(a, "split clip", |p| {
        let at = n(a, "at").unwrap();
        let i = split(p, at).ok_or_else(|| format!("There is nothing to split at {at}: it is on a join, or past the end ({}).", r3(p.total())))?;
        Ok(json!({ "clips": [shown(p, &p.edit.clips[i - 1].id), shown(p, &p.edit.clips[i].id)] }))
    })
}
pub fn move_clip(_: &Ctx, a: &Value) -> Res {
    change(a, "move clip", |p| {
        let id = st(a, "clip").unwrap();
        let i = clip_at(p, id)?;
        let c = p.edit.clips.remove(i);
        let to = (n(a, "index").unwrap() as usize).min(p.edit.clips.len());
        p.edit.clips.insert(to, c);
        Ok(json!({ "clip": shown(p, id), "order": p.edit.clips.iter().map(|c| c.id.as_str()).collect::<Vec<_>>() }))
    })
}
pub fn remove_items(_: &Ctx, a: &Value) -> Res {
    change(a, "remove items", |p| {
        let ids: Vec<&str> = a["ids"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        let e = &mut p.edit;
        let have: Vec<&str> = e.clips.iter().map(|c| c.id.as_str()).chain(e.texts.iter().map(|c| c.id.as_str())).chain(e.music.iter().map(|c| c.id.as_str())).collect();
        if let Some(x) = ids.iter().find(|x| !have.contains(x)) {
            return Err(format!("There is no clip, title or music with id \"{x}\", so nothing was removed."));
        }
        e.clips.retain(|c| !ids.contains(&c.id.as_str()));
        e.texts.retain(|c| !ids.contains(&c.id.as_str()));
        e.music.retain(|c| !ids.contains(&c.id.as_str()));
        Ok(json!({ "removed": ids.len() }))
    })
}

/// Adds a stretch to a list kept in time order, joining it to the one before when they touch.
fn extend(l: &mut Vec<(f64, f64)>, a: f64, b: f64) {
    match l.last_mut() {
        Some(x) if a <= x.1 + 1e-9 => x.1 = x.1.max(b),
        _ => l.push((a, b)),
    }
}

/// Takes stretches of the timeline out and closes the gaps. Returns what was really removed:
/// slivers too short to be a clip go with the cut beside them.
pub fn cut(p: &mut Project, ranges: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let total = p.total();
    // Whole frames, so that many cuts never drift from the titles and music.
    let fps = if p.edit.settings.fps > 0.0 { p.edit.settings.fps } else { 30.0 };
    let snap = |t: f64| if t >= total - 0.5 / fps { total } else { (t * fps).round() / fps };
    let mut r: Vec<(f64, f64)> = ranges.iter().map(|(a, b)| (snap(a.max(0.0)), snap(b.min(total)))).filter(|(a, b)| b > a).collect();
    r.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut cuts = vec![];
    for (a, b) in r {
        extend(&mut cuts, a, b);
    }
    let mut gone = vec![];
    let mut clips = vec![];
    for o in layout(&p.edit.clips) {
        let c = &p.edit.clips[o.index];
        let mine: Vec<(f64, f64)> = cuts.iter().filter(|(a, b)| *b > o.start + 1e-9 && *a < o.end - 1e-9).map(|(a, b)| (a.max(o.start), b.min(o.end))).collect();
        if mine.is_empty() {
            clips.push(c.clone());
            continue;
        }
        let mut t = o.start;
        let mut first = true;
        for (a, b) in mine.into_iter().chain([(o.end, o.end)]) {
            if a - t >= MIN - 1e-9 {
                let mut k = c.clone();
                if !first {
                    k.id = uid();
                }
                first = false;
                k.in_ = c.in_ + t - o.start;
                k.out = c.in_ + a - o.start;
                k.fade_in = if t <= o.start { c.fade_in } else { 0.0 };
                k.fade_out = if a >= o.end { c.fade_out } else { 0.0 };
                clips.push(k);
            } else if a > t {
                extend(&mut gone, t, a);
            }
            if b > a {
                extend(&mut gone, a, b);
            }
            t = b;
        }
    }
    p.edit.clips = clips;
    // Where a time ends up: everything removed before it is taken off.
    let place = |t: f64| t - gone.iter().map(|(a, b)| (t.min(*b) - a).max(0.0)).sum::<f64>();
    for x in &mut p.edit.texts {
        (x.start, x.end) = (place(x.start), place(x.end));
    }
    p.edit.texts.retain(|x| x.end - x.start >= MIN);
    gone
}

pub fn cut_ranges(_: &Ctx, a: &Value) -> Res {
    change(a, "cut ranges", |p| {
        let mut v = vec![];
        for r in a["ranges"].as_array().unwrap() {
            let (s, e) = (n(r, "start").unwrap(), n(r, "end").unwrap());
            if e <= s {
                return Err(format!("A range must end after it starts ({s} to {e}). Nothing was cut."));
            }
            if s >= p.total() {
                return Err(format!("{s} is past the end of the video ({}). Nothing was cut.", r3(p.total())));
            }
            v.push((s, e));
        }
        let titles = p.edit.texts.len();
        let gone = cut(p, &v);
        Ok(json!({ "removed_seconds": r3(gone.iter().map(|(a, b)| b - a).sum()), "cuts": gone.len(), "clips": p.edit.clips.len(), "titles_removed": titles - p.edit.texts.len() }))
    })
}

/* ---------- titles and music ---------- */

fn hex(a: &Value, k: &str) -> Result<Option<String>, String> {
    match st(a, k) {
        None => Ok(None),
        Some(c) if c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit()) => Ok(Some(c.to_lowercase())),
        Some(c) => Err(format!("{k} must look like #ffcc00, not \"{c}\".")),
    }
}
fn title(a: &Value, t: &mut TextLayer) -> Result<(), String> {
    if let Some(s) = st(a, "text") {
        if s.trim().is_empty() {
            return Err("The title has no words. Use remove_items to take a title away.".into());
        }
        t.text = s.replace("\r\n", "\n");
    }
    for (k, v) in [("start", &mut t.start), ("end", &mut t.end), ("size", &mut t.size), ("x", &mut t.x), ("y", &mut t.y), ("fade_in", &mut t.fade_in), ("fade_out", &mut t.fade_out)] {
        if let Some(x) = n(a, k) {
            *v = x;
        }
    }
    if t.end - t.start < MIN {
        return Err(format!("The title must end ({}) after it starts ({}).", r3(t.end), r3(t.start)));
    }
    if let Some(f) = st(a, "font") {
        t.font = f.into();
    }
    if let Some(x) = st(a, "align") {
        t.align = x.into();
    }
    if let Some(c) = hex(a, "color")? {
        t.color = c;
    }
    if let Some(c) = hex(a, "outline_color")? {
        t.st.c = c;
    }
    if let Some(w) = n(a, "outline") {
        t.st.on = w > 0.0;
        if w > 0.0 {
            t.st.w = w;
        }
    }
    for (k, v) in [("upper", &mut t.upper), ("box", &mut t.box_.on), ("shadow", &mut t.sh.on)] {
        if let Some(x) = a[k].as_bool() {
            *v = x;
        }
    }
    Ok(())
}
/// The title, with a warning when it runs off the picture or past the video.
fn title_reply(p: &Project, t: &TextLayer) -> Value {
    let (w, h) = (p.edit.settings.w as f32, p.edit.settings.h as f32);
    let b = cr_core::text::text_bounds(t, w, h);
    let mut v = json!({ "title": show_text(t) });
    let mut warn = vec![];
    if b.x < 0.0 || b.y < 0.0 || b.x + b.w > w || b.y + b.h > h {
        warn.push(format!("The words run off the picture: they take {}% of its width and {}% of its height. Use a smaller size, a new line or another place.", (b.w / w * 100.0).round(), (b.h / h * 100.0).round()));
    }
    if t.end > p.total() + 0.01 {
        warn.push(format!("It ends after the video does ({}).", r3(p.total())));
    }
    if !warn.is_empty() {
        v["warning"] = json!(warn.join(" "));
    }
    v
}
pub fn add_text(_: &Ctx, a: &Value) -> Res {
    change(a, "add title", |p| {
        let mut t = TextLayer::default();
        title(a, &mut t)?;
        p.edit.texts.push(t.clone());
        Ok(title_reply(p, &t))
    })
}
pub fn update_text(_: &Ctx, a: &Value) -> Res {
    change(a, "update title", |p| {
        let id = st(a, "id").unwrap();
        let i = p.edit.texts.iter().position(|t| t.id == id).ok_or_else(|| format!("There is no title with id \"{id}\"."))?;
        title(a, &mut p.edit.texts[i])?;
        Ok(title_reply(p, &p.edit.texts[i]))
    })
}

fn track(a: &Value, m: &Media, x: &mut MusicItem) -> Result<(), String> {
    (x.in_, x.out) = span(a, m, (x.in_, x.out))?;
    for (k, v) in [("start", &mut x.start), ("volume", &mut x.volume), ("fade_in", &mut x.fade_in), ("fade_out", &mut x.fade_out)] {
        if let Some(n) = n(a, k) {
            *v = n;
        }
    }
    Ok(())
}
pub fn add_music(_: &Ctx, a: &Value) -> Res {
    change(a, "add music", |p| {
        let m = find_media(p, st(a, "media").unwrap())?.clone();
        if !m.has_audio {
            return Err(format!("{} has no sound.", m.name));
        }
        let mut x = MusicItem { id: uid(), media_id: m.id.clone(), out: m.duration, ..Default::default() };
        track(a, &m, &mut x)?;
        // Ends with the video, so its fade out is heard, unless an end was asked for.
        let left = p.total() - x.start;
        if n(a, "to").is_none() && left > MIN {
            x.out = x.out.min(x.in_ + left);
        }
        let v = show_music(p, &x);
        p.edit.music.push(x);
        Ok(json!({ "music": v }))
    })
}
pub fn update_music(_: &Ctx, a: &Value) -> Res {
    change(a, "update music", |p| {
        let id = st(a, "id").unwrap();
        let i = p.edit.music.iter().position(|t| t.id == id).ok_or_else(|| format!("There is no music with id \"{id}\"."))?;
        let m = p.media(&p.edit.music[i].media_id).cloned().unwrap_or_default();
        track(a, &m, &mut p.edit.music[i])?;
        Ok(json!({ "music": show_music(p, &p.edit.music[i]) }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn clip(id: &str, a: f64, b: f64) -> Clip {
        Clip { id: id.into(), media_id: "m".into(), in_: a, out: b, fade_in: 0.5, fade_out: 0.5, ..Default::default() }
    }
    fn text(a: f64, b: f64) -> TextLayer {
        TextLayer { start: a, end: b, ..Default::default() }
    }
    #[test]
    fn cuts_close_the_gaps_and_carry_titles() {
        let mut p = Project::blank("x");
        p.edit.clips = vec![clip("a", 10.0, 20.0), clip("b", 0.0, 5.0)];
        p.edit.texts = vec![text(1.0, 2.0), text(3.0, 4.0), text(3.5, 8.0), text(12.0, 14.0)];
        // Overlapping and out of order; the first crosses the join at 10.
        let gone = cut(&mut p, &[(9.0, 11.0), (3.0, 4.0), (3.5, 5.0)]);
        assert_eq!(gone, vec![(3.0, 5.0), (9.0, 11.0)]);
        let c: Vec<_> = p.edit.clips.iter().map(|c| (c.in_, c.out, c.fade_in, c.fade_out)).collect();
        assert_eq!(c, vec![(10.0, 13.0, 0.5, 0.0), (15.0, 19.0, 0.0, 0.0), (1.0, 5.0, 0.0, 0.5)]);
        assert_eq!(p.edit.clips[0].id, "a");
        assert_ne!(p.edit.clips[1].id, "a");
        assert_eq!(p.total(), 11.0);
        let t: Vec<_> = p.edit.texts.iter().map(|t| (t.start, t.end)).collect();
        assert_eq!(t, vec![(1.0, 2.0), (3.0, 6.0), (8.0, 10.0)]);
    }
    #[test]
    fn slivers_go_with_the_cut_and_titles_stay_in_step() {
        let mut p = Project::blank("x");
        p.edit.clips = vec![clip("a", 0.0, 10.0)];
        p.edit.texts = vec![text(8.0, 9.0)];
        // One frame would be left at the start: too short to be a clip.
        let gone = cut(&mut p, &[(1.0 / 30.0, 2.0)]);
        assert_eq!(gone, vec![(0.0, 2.0)]);
        assert!((p.total() - 8.0).abs() < 1e-9 && (p.edit.texts[0].start - 6.0).abs() < 1e-9);
        // Everything can go.
        cut(&mut p, &[(0.0, 99.0)]);
        assert!(p.edit.clips.is_empty());
    }
}
