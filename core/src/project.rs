//! The project file (project.json) and its folder: assets/, review/, exports/.
//! Field names and order match the old web screens, so projects open in either version.
//! Every struct keeps keys it does not know in `extra`, so nothing is lost on save.

use crate::util::{js_stringify, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

fn yes() -> bool {
    true
}
fn one() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Media {
    pub id: String,
    pub path: String,
    pub name: String,
    /// video, audio or image
    pub kind: String,
    pub duration: f64,
    pub width: f64,
    pub height: f64,
    pub fps: f64,
    pub has_audio: bool,
    pub size: f64,
    /// Set after loading when the file is gone; never saved.
    #[serde(skip)]
    pub missing: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Clip {
    pub id: String,
    pub media_id: String,
    #[serde(rename = "in")]
    pub in_: f64,
    pub out: f64,
    #[serde(default = "one")]
    pub volume: f64,
    pub mute: bool,
    pub fade_in: f64,
    pub fade_out: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pan_x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pan_y: Option<f64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
impl Default for Clip {
    fn default() -> Self {
        Clip { id: String::new(), media_id: String::new(), in_: 0.0, out: 0.0, volume: 1.0, mute: false, fade_in: 0.0, fade_out: 0.0, frame: None, pan_x: None, pan_y: None, extra: Map::new() }
    }
}
impl Clip {
    pub fn dur(&self) -> f64 {
        (self.out - self.in_).max(0.05)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Stroke {
    pub on: bool,
    pub c: String,
    pub w: f64,
}
impl Default for Stroke {
    fn default() -> Self {
        Stroke { on: true, c: "#000000".into(), w: 8.0 }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TextBox {
    pub on: bool,
    pub c: String,
    pub a: f64,
    pub pad: f64,
}
impl Default for TextBox {
    fn default() -> Self {
        TextBox { on: false, c: "#000000".into(), a: 0.6, pad: 18.0 }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Shadow {
    pub on: bool,
}
impl Default for Shadow {
    fn default() -> Self {
        Shadow { on: true }
    }
}

/// A title over the video (the old textLayer()); sizes are authored for a 1080 px short side.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TextLayer {
    pub id: String,
    pub start: f64,
    pub end: f64,
    pub text: String,
    pub font: String,
    pub size: f64,
    pub color: String,
    #[serde(default = "yes")]
    pub upper: bool,
    pub align: String,
    pub x: f64,
    pub y: f64,
    pub lh: f64,
    pub st: Stroke,
    #[serde(rename = "box")]
    pub box_: TextBox,
    pub sh: Shadow,
    pub fade_in: f64,
    pub fade_out: f64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
impl Default for TextLayer {
    fn default() -> Self {
        TextLayer {
            id: crate::util::uid(),
            start: 0.0,
            end: 3.0,
            text: "YOUR TEXT".into(),
            font: "Anton".into(),
            size: 110.0,
            color: "#ffffff".into(),
            upper: true,
            align: "center".into(),
            x: 0.5,
            y: 0.82,
            lh: 1.05,
            st: Stroke::default(),
            box_: TextBox::default(),
            sh: Shadow::default(),
            fade_in: 0.2,
            fade_out: 0.2,
            extra: Map::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MusicItem {
    pub id: String,
    pub media_id: String,
    pub start: f64,
    #[serde(rename = "in")]
    pub in_: f64,
    pub out: f64,
    pub volume: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
impl Default for MusicItem {
    fn default() -> Self {
        MusicItem { id: String::new(), media_id: String::new(), start: 0.0, in_: 0.0, out: 5.0, volume: 0.35, fade_in: 1.0, fade_out: 2.0, extra: Map::new() }
    }
}
impl MusicItem {
    pub fn len(&self) -> f64 {
        self.out - self.in_
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EditSettings {
    pub w: u32,
    pub h: u32,
    pub fps: f64,
    pub crf: f64,
    pub preset: String,
    pub abr: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub frame_set: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
impl Default for EditSettings {
    fn default() -> Self {
        EditSettings { w: 1920, h: 1080, fps: 30.0, crf: 18.0, preset: "medium".into(), abr: "320k".into(), frame: None, frame_set: false, locked: false, extra: Map::new() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Edit {
    pub clips: Vec<Clip>,
    pub texts: Vec<TextLayer>,
    pub music: Vec<MusicItem>,
    pub settings: EditSettings,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RenderRec {
    pub id: String,
    pub path: String,
    pub name: String,
    pub created: f64,
    pub duration: f64,
    pub w: f64,
    pub h: f64,
    pub fps: f64,
    pub crf: Option<f64>,
    pub edit_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ColabPack {
    pub id: String,
    pub dir: String,
    pub name: String,
    pub created: f64,
    pub edit_hash: Option<String>,
    pub w: f64,
    pub h: f64,
    pub fps: f64,
    pub duration: f64,
    pub colab_dir: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Project {
    pub app: String,
    pub version: u32,
    pub name: String,
    pub created: f64,
    pub updated: f64,
    pub media: Vec<Media>,
    pub edit: Edit,
    pub thumbs: Vec<crate::thumb::ThumbDoc>,
    pub reviews: Vec<crate::review::Review>,
    pub renders: Vec<RenderRec>,
    pub colab_packs: Vec<ColabPack>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colab_dest: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
impl Default for Project {
    fn default() -> Self {
        Project::blank("Untitled")
    }
}

impl Project {
    pub fn blank(name: &str) -> Self {
        let now = now_ms();
        Project {
            app: "cutting-room".into(),
            version: 1,
            name: name.into(),
            created: now,
            updated: now,
            media: vec![],
            edit: Edit::default(),
            thumbs: vec![],
            reviews: vec![],
            renders: vec![],
            colab_packs: vec![],
            colab_dest: None,
            extra: Map::new(),
        }
    }
    pub fn media(&self, id: &str) -> Option<&Media> {
        self.media.iter().find(|m| m.id == id)
    }
    pub fn media_mut(&mut self, id: &str) -> Option<&mut Media> {
        self.media.iter_mut().find(|m| m.id == id)
    }
    /// The framing a clip uses: its own, else the project's, else fit.
    pub fn frame_of<'a>(&'a self, c: &'a Clip) -> &'a str {
        c.frame.as_deref().or(self.edit.settings.frame.as_deref()).unwrap_or("fit")
    }
    /// Length of the video track.
    pub fn total(&self) -> f64 {
        self.edit.clips.iter().map(Clip::dur).sum()
    }
    /// Where the last thing on any track ends.
    pub fn timeline_end(&self) -> f64 {
        let mut e = self.total();
        for t in &self.edit.texts {
            e = e.max(t.end);
        }
        for m in &self.edit.music {
            e = e.max(m.start + m.len());
        }
        e.max(0.0)
    }
    /// A fingerprint of everything that changes the rendered video; identical to the old editHash(),
    /// so renders made by the old screens still show as matching.
    pub fn edit_hash(&self) -> String {
        use serde_json::json;
        let c: Vec<Value> = self
            .edit
            .clips
            .iter()
            .map(|c| json!([c.media_id, c.in_, c.out, c.volume, c.mute, c.fade_in, c.fade_out, self.frame_of(c), c.pan_x.unwrap_or(0.5), c.pan_y.unwrap_or(0.5)]))
            .collect();
        let v = json!({
            "c": c,
            "t": serde_json::to_value(&self.edit.texts).unwrap_or(Value::Null),
            "m": serde_json::to_value(&self.edit.music).unwrap_or(Value::Null),
            "s": [self.edit.settings.w, self.edit.settings.h],
        });
        crate::util::hash(&js_stringify(&v))
    }
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Where each clip sits on the timeline.
#[derive(Debug, Clone, Copy)]
pub struct Placed {
    pub index: usize,
    pub start: f64,
    pub dur: f64,
    pub end: f64,
}
pub fn layout(clips: &[Clip]) -> Vec<Placed> {
    let mut t = 0.0;
    clips
        .iter()
        .enumerate()
        .map(|(index, c)| {
            let d = c.dur();
            let p = Placed { index, start: t, dur: d, end: t + d };
            t += d;
            p
        })
        .collect()
}

/// Gain of a faded item at `local` seconds into it (0..1).
pub fn gain_at(fade_in: f64, fade_out: f64, local: f64, dur: f64) -> f64 {
    let a = if fade_in > 0.0 { local / fade_in } else { 1.0 };
    let b = if fade_out > 0.0 { (dur - local) / fade_out } else { 1.0 };
    a.min(b).clamp(0.0, 1.0)
}

/* ---------- the folder ---------- */

pub struct Loaded {
    /// project.json was damaged, so this is the copy from the last time it opened.
    pub recovered: bool,
    pub dir: PathBuf,
    pub project: Project,
}

pub fn create(name: &str, parent: &Path) -> Result<PathBuf, String> {
    let base = crate::colab::safe(name);
    let mut dir = parent.join(&base);
    let mut i = 2;
    while dir.exists() {
        dir = parent.join(format!("{base} {i}"));
        i += 1;
    }
    for d in ["assets", "review", "exports"] {
        std::fs::create_dir_all(dir.join(d)).map_err(|e| e.to_string())?;
    }
    let p = Project::blank(name);
    save(&dir, &p)?;
    Ok(dir)
}

pub fn load(dir: &Path) -> Result<Loaded, String> {
    let mut d = dir.to_path_buf();
    if d.to_string_lossy().to_lowercase().ends_with("project.json") {
        d = d.parent().map(Path::to_path_buf).unwrap_or(d);
    }
    let text = std::fs::read_to_string(d.join("project.json")).map_err(|e| format!("Could not open the project: {e}"))?;
    let mut recovered = false;
    let mut project: Project = match serde_json::from_str(&text) {
        Ok(p) => {
            // The last version that opened, in case this one is ever damaged.
            let _ = std::fs::write(d.join("project.json.bak"), &text);
            p
        }
        Err(e) => {
            let bak = std::fs::read_to_string(d.join("project.json.bak")).ok().and_then(|b| serde_json::from_str(&b).ok());
            let p = bak.ok_or_else(|| format!("project.json is damaged: {e}"))?;
            let _ = std::fs::copy(d.join("project.json"), d.join("project.damaged.json"));
            recovered = true;
            p
        }
    };
    normalise(&mut project, &d);
    Ok(Loaded { recovered, dir: d, project })
}

/// Fills in what older files lack and marks missing media.
pub fn normalise(p: &mut Project, _dir: &Path) {
    if p.app.is_empty() {
        p.app = "cutting-room".into();
    }
    if p.version == 0 {
        p.version = 1;
    }
    for m in &mut p.media {
        m.missing = !Path::new(&m.path).exists();
    }
    within_limits(p);
}

fn lim(v: &mut f64, lo: f64, hi: f64) {
    *v = if v.is_finite() { v.clamp(lo, hi) } else { lo };
}

/// Gives items with a missing or repeated id a new one: everything is found by its id.
fn unique<'a>(ids: impl Iterator<Item = &'a mut String>) {
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        if id.is_empty() || seen.contains(id.as_str()) {
            *id = crate::util::uid();
        }
        seen.insert(id.clone());
    }
}

/// Puts every number that reaches the drawing, sound and render code inside wide but sane limits,
/// so a damaged or hand-edited file cannot crash the app. Nothing the app itself saves is changed.
fn within_limits(p: &mut Project) {
    const LONG: f64 = 1e6; // seconds: eleven days
    for m in &mut p.media {
        lim(&mut m.duration, 0.0, LONG);
        lim(&mut m.width, 0.0, 32768.0);
        lim(&mut m.height, 0.0, 32768.0);
        lim(&mut m.fps, 0.0, 1000.0);
    }
    let e = &mut p.edit;
    unique(e.clips.iter_mut().map(|x| &mut x.id));
    unique(e.texts.iter_mut().map(|x| &mut x.id));
    unique(e.music.iter_mut().map(|x| &mut x.id));
    for c in &mut e.clips {
        lim(&mut c.in_, 0.0, LONG);
        lim(&mut c.out, c.in_ + 0.02, LONG + 1.0);
        lim(&mut c.volume, 0.0, 10.0);
        lim(&mut c.fade_in, 0.0, LONG);
        lim(&mut c.fade_out, 0.0, LONG);
        for v in [&mut c.pan_x, &mut c.pan_y].into_iter().flatten() {
            lim(v, 0.0, 1.0);
        }
    }
    for t in &mut e.texts {
        lim(&mut t.start, 0.0, LONG);
        lim(&mut t.end, t.start + 0.02, LONG + 1.0);
        lim(&mut t.size, 1.0, 4000.0);
        lim(&mut t.x, -5.0, 5.0);
        lim(&mut t.y, -5.0, 5.0);
        lim(&mut t.lh, 0.1, 10.0);
        lim(&mut t.st.w, 0.0, 400.0);
        lim(&mut t.box_.a, 0.0, 1.0);
        lim(&mut t.box_.pad, 0.0, 1000.0);
        lim(&mut t.fade_in, 0.0, LONG);
        lim(&mut t.fade_out, 0.0, LONG);
    }
    for x in &mut e.music {
        lim(&mut x.start, 0.0, LONG);
        lim(&mut x.in_, 0.0, LONG);
        lim(&mut x.out, x.in_ + 0.02, LONG + 1.0);
        lim(&mut x.volume, 0.0, 10.0);
        lim(&mut x.fade_in, 0.0, LONG);
        lim(&mut x.fade_out, 0.0, LONG);
    }
    let s = &mut e.settings;
    s.w = s.w.clamp(16, 8192);
    s.h = s.h.clamp(16, 8192);
    lim(&mut s.fps, 1.0, 240.0);
    lim(&mut s.crf, 0.0, 51.0);

    unique(p.thumbs.iter_mut().map(|x| &mut x.id));
    for d in &mut p.thumbs {
        unique(d.layers.iter_mut().map(|x| &mut x.id));
        lim(&mut d.bg.angle, -3600.0, 3600.0);
        for l in &mut d.layers {
            for v in [&mut l.x, &mut l.y] {
                lim(v, -20000.0, 20000.0);
            }
            for v in [&mut l.w, &mut l.h] {
                lim(v, 0.0, 20000.0);
            }
            lim(&mut l.rot, -3600.0, 3600.0);
            lim(&mut l.opacity, 0.0, 1.0);
            lim(&mut l.size, 1.0, 4000.0);
            lim(&mut l.lh, 0.1, 10.0);
            lim(&mut l.ls, -500.0, 1000.0);
            lim(&mut l.r, 0.0, 10000.0);
            for v in [&mut l.box_.pad, &mut l.box_.r, &mut l.st.w, &mut l.ol.w, &mut l.sh.blur, &mut l.fx.blur] {
                lim(v, 0.0, 1000.0);
            }
            for v in [&mut l.sh.x, &mut l.sh.y] {
                lim(v, -5000.0, 5000.0);
            }
            lim(&mut l.sh.a, 0.0, 1.0);
            for v in [&mut l.fx.b, &mut l.fx.c, &mut l.fx.s] {
                lim(v, 0.0, 1000.0);
            }
        }
    }
    unique(p.reviews.iter_mut().map(|x| &mut x.id));
    for r in &mut p.reviews {
        for n in &mut r.notes {
            lim(&mut n.start, 0.0, LONG);
            if let Some(e) = &mut n.end {
                lim(e, n.start, LONG + 1.0);
            }
            for f in &mut n.frames {
                lim(&mut f.t, 0.0, LONG);
                for q in f.strokes.iter_mut().flat_map(|s| s.p.iter_mut()).flatten() {
                    lim(q, -1.0, 2.0);
                }
            }
        }
    }
}

/// Saves through a temporary file so a crash never leaves half a project.json.
pub fn save(dir: &Path, p: &Project) -> Result<(), String> {
    let f = dir.join("project.json");
    let tmp = dir.join("project.json.tmp");
    std::fs::write(&tmp, crate::colab::to_json_1(&p.to_value())).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &f).map_err(|e| e.to_string())
}

/* ---------- sharing a project between programs ---------- */

/// Held while project.json is read, changed and written, so the app and the agent tools never
/// write over each other. Windows lets go of it if the program holding it stops.
pub struct Lock {
    _file: Option<std::fs::File>,
}
pub fn lock(dir: &Path) -> Result<Lock, String> {
    let cache = dir.join(".cache");
    let _ = std::fs::create_dir_all(&cache);
    // Some network drives have no locks; saving still has to work there.
    let Ok(f) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(cache.join("project.lock")) else { return Ok(Lock { _file: None }) };
    let t0 = std::time::Instant::now();
    loop {
        match f.try_lock() {
            Ok(()) => return Ok(Lock { _file: Some(f) }),
            Err(std::fs::TryLockError::Error(_)) => return Ok(Lock { _file: None }),
            Err(std::fs::TryLockError::WouldBlock) if t0.elapsed().as_secs() >= 3 => return Err("Another program is busy with this project.".into()),
            Err(std::fs::TryLockError::WouldBlock) => std::thread::sleep(std::time::Duration::from_millis(15)),
        }
    }
}

/// When project.json was last written, and its size: enough to notice that another program saved it.
pub type Stamp = Option<(std::time::SystemTime, u64)>;
pub fn stamp(dir: &Path) -> Stamp {
    let m = std::fs::metadata(dir.join("project.json")).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// Puts two sets of changes to the same project together. Each list (clips, titles, music, media...)
/// comes from whichever side changed it; when both did, `mine` wins and the second value is true.
pub fn merge(base: &Value, mine: &Value, theirs: &Value) -> (Value, bool) {
    if mine == theirs || theirs == base {
        return (mine.clone(), false);
    }
    if mine == base {
        return (theirs.clone(), false);
    }
    let (Value::Object(b), Value::Object(m), Value::Object(t)) = (base, mine, theirs) else { return (mine.clone(), true) };
    let mut out = Map::new();
    let mut clash = false;
    for k in m.keys().chain(t.keys().filter(|k| !m.contains_key(*k))) {
        let (x, y, z) = (b.get(k), m.get(k), t.get(k));
        let v = match (y, z) {
            (Some(y), Some(z)) if k == "updated" => Some(if y.as_f64() > z.as_f64() { y.clone() } else { z.clone() }),
            (Some(y), Some(z)) => {
                let (v, c) = merge(x.unwrap_or(&Value::Null), y, z);
                clash |= c;
                Some(v)
            }
            // Only one side has it: added there, or removed on the other side.
            (Some(y), None) if x != Some(y) => Some(y.clone()),
            (None, Some(z)) if x != Some(z) => Some(z.clone()),
            _ => None,
        };
        if let Some(v) = v {
            out.insert(k.clone(), v);
        }
    }
    (Value::Object(out), clash)
}

/// A project-relative path made absolute (paths that are already absolute pass through).
pub fn abs(dir: &Path, rel: &str) -> PathBuf {
    let p = Path::new(rel);
    if p.is_absolute() || rel.starts_with('\\') || rel.starts_with('/') {
        p.to_path_buf()
    } else {
        rel.split(['/', '\\']).fold(dir.to_path_buf(), |a, s| a.join(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trips_an_old_project() {
        let old = r##"{"app":"cutting-room","version":1,"name":"T","created":1,"updated":2,"media":[{"id":"m1","path":"C:\\x.mp4","name":"x.mp4","kind":"video","duration":10,"width":1920,"height":1080,"fps":30,"hasAudio":true,"size":5,"future":1}],
        "edit":{"clips":[{"id":"c1","mediaId":"m1","in":0,"out":4,"volume":1,"mute":false,"fadeIn":0,"fadeOut":0}],"texts":[{"id":"t1","start":0,"end":3,"text":"HI","font":"Anton","size":110,"color":"#ffffff","upper":true,"align":"center","x":0.5,"y":0.82,"lh":1.05,"st":{"on":true,"c":"#000000","w":8},"box":{"on":false,"c":"#000000","a":0.6,"pad":18},"sh":{"on":true},"fadeIn":0.2,"fadeOut":0.2}],"music":[],
        "settings":{"w":1920,"h":1080,"fps":30,"crf":18,"preset":"medium","abr":"320k"}},"thumbs":[],"reviews":[],"renders":[],"colabPacks":[]}"##;
        let p: Project = serde_json::from_str(old).unwrap();
        assert_eq!(p.media[0].extra["future"], 1);
        let back = p.to_value();
        assert_eq!(back["edit"]["clips"][0]["mediaId"], "m1");
        assert_eq!(back["edit"]["texts"][0]["box"]["pad"], 18.0);
        assert!(back["edit"]["clips"][0].get("frame").is_none());
        // The same hash the web editor computes for this edit (worked out with the old editHash()).
        let js = r##"{"c":[["m1",0,4,1,false,0,0,"fit",0.5,0.5]],"t":[{"id":"t1","start":0,"end":3,"text":"HI","font":"Anton","size":110,"color":"#ffffff","upper":true,"align":"center","x":0.5,"y":0.82,"lh":1.05,"st":{"on":true,"c":"#000000","w":8},"box":{"on":false,"c":"#000000","a":0.6,"pad":18},"sh":{"on":true},"fadeIn":0.2,"fadeOut":0.2}],"m":[],"s":[1920,1080]}"##;
        assert_eq!(p.edit_hash(), crate::util::hash(js));
    }
    #[test]
    fn silly_numbers_are_limited_and_good_ones_kept() {
        let mut p = Project::blank("x");
        p.edit.clips = vec![Clip { id: "a".into(), in_: -5.0, out: -9.0, volume: 1e9, ..Default::default() }, Clip { id: "a".into(), in_: 1.0, out: 4.0, ..Default::default() }];
        p.edit.settings.w = 0;
        normalise(&mut p, Path::new("."));
        let c = &p.edit.clips;
        assert!(c[0].in_ == 0.0 && c[0].out > 0.0 && c[0].volume == 10.0);
        assert_eq!((c[1].in_, c[1].out, c[1].volume), (1.0, 4.0, 1.0));
        assert_ne!(c[0].id, c[1].id);
        assert_eq!(p.edit.settings.w, 16);
    }
    #[test]
    fn a_damaged_project_opens_from_its_backup() {
        let d = std::env::temp_dir().join(format!("cr-bak-{}", crate::util::uid()));
        std::fs::create_dir_all(&d).unwrap();
        let p = Project { name: "Kept".into(), ..Default::default() };
        save(&d, &p).unwrap();
        assert!(!load(&d).unwrap().recovered);
        std::fs::write(d.join("project.json"), "{\"name\":\"Ke").unwrap();
        let l = load(&d).unwrap();
        assert!(l.recovered && l.project.name == "Kept");
        assert!(d.join("project.damaged.json").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn changes_from_two_programs_are_merged() {
        let base = Project::blank("x");
        let (mut mine, mut theirs) = (base.clone(), base.clone());
        mine.edit.texts.push(TextLayer { text: "mine".into(), ..Default::default() });
        theirs.edit.clips.push(Clip { id: "c".into(), out: 2.0, ..Default::default() });
        theirs.edit.settings.frame = Some("blur".into());
        let (v, clash) = merge(&base.to_value(), &mine.to_value(), &theirs.to_value());
        let p: Project = serde_json::from_value(v).unwrap();
        assert!(!clash && p.edit.texts.len() == 1 && p.edit.clips.len() == 1);
        assert_eq!(p.edit.settings.frame.as_deref(), Some("blur"));
        // Both changed the clips: mine are kept, and it says so.
        mine.edit.clips.push(Clip { id: "m".into(), out: 1.0, ..Default::default() });
        let (v, clash) = merge(&base.to_value(), &mine.to_value(), &theirs.to_value());
        assert!(clash && v["edit"]["clips"][0]["id"] == "m");
    }
    #[test]
    fn only_one_program_holds_the_lock() {
        let d = std::env::temp_dir().join(format!("cr-lock-{}", crate::util::uid()));
        std::fs::create_dir_all(&d).unwrap();
        let a = lock(&d).unwrap();
        assert!(lock(&d).is_err());
        drop(a);
        assert!(lock(&d).is_ok());
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn gains() {
        assert_eq!(gain_at(1.0, 1.0, 0.5, 10.0), 0.5);
        assert_eq!(gain_at(0.0, 2.0, 9.0, 10.0), 0.5);
        assert_eq!(gain_at(0.0, 0.0, 3.0, 10.0), 1.0);
    }
}
