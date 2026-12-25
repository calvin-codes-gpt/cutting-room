//! The table of tools: names, what they take, and the checks every call goes through.

use crate::{edit, media, render};
use cr_core::ffmpeg::{self, Info};
use cr_core::project::{self, Project};
use cr_core::settings::Settings;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub struct Reply {
    pub json: Value,
    /// A label and a JPEG.
    pub images: Vec<(String, Vec<u8>)>,
}
impl From<Value> for Reply {
    fn from(json: Value) -> Self {
        Reply { json, images: vec![] }
    }
}
pub type Res = Result<Reply, String>;

pub struct Tool {
    pub name: &'static str,
    pub about: &'static str,
    pub schema: Value,
    /// Changes nothing.
    pub reads: bool,
    run: fn(&Ctx, &Value) -> Res,
}

pub struct Ctx {
    ff: OnceLock<Info>,
    pub renders: render::Renders,
}
impl Ctx {
    pub fn new() -> Self {
        Ctx { ff: OnceLock::new(), renders: Default::default() }
    }
    /// FFmpeg, looked for once it is needed (and again next time if it was not there).
    pub fn ff(&self) -> Result<&Info, String> {
        if let Some(i) = self.ff.get() {
            return Ok(i);
        }
        let i = ffmpeg::locate(Settings::load().ffmpeg_path().as_deref());
        if !i.ok {
            return Err("FFmpeg was not found. Install it, or set its location in Cutting Room's Settings.".into());
        }
        Ok(self.ff.get_or_init(|| i))
    }
}

/* ---------- the table ---------- */

type Props = Vec<(&'static str, Value)>;

fn pos(d: &str) -> Value {
    json!({ "type": "number", "minimum": 0, "description": d })
}
fn range(lo: f64, hi: f64, d: &str) -> Value {
    json!({ "type": "number", "minimum": lo, "maximum": hi, "description": d })
}
fn count(d: &str) -> Value {
    json!({ "type": "integer", "minimum": 0, "description": d })
}
fn s(d: &str) -> Value {
    json!({ "type": "string", "description": d })
}
fn yes(d: &str) -> Value {
    json!({ "type": "boolean", "description": d })
}
fn one(v: &[&str], d: &str) -> Value {
    json!({ "type": "string", "enum": v, "description": d })
}
fn list(item: Value, d: &str) -> Value {
    json!({ "type": "array", "items": item, "minItems": 1, "description": d })
}
fn height(d: &str) -> Value {
    json!({ "type": "integer", "enum": [480, 540, 720, 900, 1080, 1440, 2160], "description": d })
}
fn obj(props: Props, must: &[&str]) -> Value {
    let p: Map<String, Value> = props.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    json!({ "type": "object", "properties": p, "required": must, "additionalProperties": false })
}
/// Takes a project.
fn with(more: Props, must: &[&str]) -> Value {
    let mut p = vec![("project", s("The project's folder, or its name as list_projects gives it."))];
    p.extend(more);
    let mut m = vec!["project"];
    m.extend(must);
    obj(p, &m)
}
/// Takes a project and changes its edit.
fn edits(mut more: Props, must: &[&str]) -> Value {
    more.push(("if_revision", s("Optional. The revision your times and ids came from. If the edit has changed since, nothing is done and you are told.")));
    with(more, must)
}
fn join(mut a: Props, b: Props) -> Props {
    a.extend(b);
    a
}

fn clip_look() -> Props {
    vec![
        ("volume", range(0.0, 10.0, "1 is the footage's own level.")),
        ("mute", yes("Silence this clip.")),
        ("fade_in", pos("Seconds of fade from black (and silence).")),
        ("fade_out", pos("Seconds of fade to black (and silence).")),
        ("framing", one(&["fit", "blur", "fill"], "How footage of another shape sits in the frame: black bars, on a blurred copy of itself, or filling the frame with the edges cropped.")),
        ("pan_x", range(0.0, 1.0, "With fill: which part stays, 0 left to 1 right.")),
        ("pan_y", range(0.0, 1.0, "With fill: which part stays, 0 top to 1 bottom.")),
    ]
}
fn title() -> Props {
    let fonts: Vec<&str> = cr_core::text::TEXT_FONTS.iter().map(|f| f.0).collect();
    vec![
        ("start", pos("When it appears.")),
        ("end", pos("When it goes.")),
        ("font", one(&fonts, "Default Anton.")),
        ("size", range(8.0, 1000.0, "Letter height for a frame whose short side is 1080. Default 110; about 60 suits captions.")),
        ("color", s("#rrggbb")),
        ("x", range(0.0, 1.0, "Centre, 0 left to 1 right. Default 0.5.")),
        ("y", range(0.0, 1.0, "Centre, 0 top to 1 bottom. Default 0.82.")),
        ("align", one(&["left", "center", "right"], "How lines sit beside each other.")),
        ("upper", yes("Capital letters. Default true.")),
        ("outline", range(0.0, 100.0, "Outline width; 0 for none. Default 8.")),
        ("outline_color", s("#rrggbb")),
        ("box", yes("A see-through box behind the words.")),
        ("shadow", yes("A soft shadow. Default true.")),
        ("fade_in", pos("Seconds. Default 0.2.")),
        ("fade_out", pos("Seconds. Default 0.2.")),
    ]
}
fn track() -> Props {
    vec![
        ("start", pos("Where it starts on the timeline.")),
        ("from", pos("Seconds into the music file to start from.")),
        ("to", pos("Seconds into the music file to stop at.")),
        ("volume", range(0.0, 10.0, "Default 0.35, which sits under speech.")),
        ("fade_in", pos("Seconds.")),
        ("fade_out", pos("Seconds.")),
    ]
}

pub fn all() -> Vec<Tool> {
    let t = |name, reads, about, schema, run| Tool { name, about, schema, reads, run };
    let wait = || ("wait_seconds", range(0.0, 600.0, "Default 45."));
    vec![
        t("list_projects", true, "Lists Cutting Room projects on this computer, newest first.", obj(vec![], &[]), edit::list_projects),
        t("create_project", false, "Makes a new, empty project in the projects folder.", obj(vec![("name", s("The project's name."))], &["name"]), edit::create_project),
        t(
            "get_project",
            true,
            "Shows a project: canvas, media, and every clip, title and music track with its id and place on the timeline. Also gives the edit's revision.",
            with(vec![], &[]),
            edit::get_project,
        ),
        t(
            "import_media",
            false,
            "Adds video, audio or picture files to the project's media list. The files stay where they are. The first video sets the canvas size. Use add_clip or add_music to put them on the timeline.",
            with(vec![("paths", list(json!({ "type": "string" }), "Full paths of the files."))], &["paths"]),
            edit::import_media,
        ),
        t(
            "set_canvas",
            false,
            "Sets the shape, size, frame rate or default framing of the finished video. Changing to vertical puts wide footage on a blurred copy of itself unless framing was chosen before.",
            edits(
                vec![
                    ("shape", one(&["landscape", "vertical", "square"], "16:9, 9:16 or 1:1.")),
                    ("height_class", height("The short side: 1080 for 1080p. Kept as it is when left out.")),
                    ("fps", json!({ "type": "integer", "enum": [24, 25, 30, 50, 60], "description": "Frames per second." })),
                    ("framing", one(&["fit", "blur", "fill"], "How footage of another shape sits in the frame, for clips with no framing of their own.")),
                ],
                &[],
            ),
            edit::set_canvas,
        ),
        t(
            "add_clip",
            false,
            "Puts a video or picture on the timeline, at the end unless at or index is given. Titles and music stay where they are.",
            edits(
                join(
                    vec![
                        ("media", s("Media id, or its file name.")),
                        ("from", pos("Seconds into the source to start from. Default: its start.")),
                        ("to", pos("Seconds into the source to stop at. Default: its end; 5 for a picture.")),
                        ("at", pos("Timeline time to insert at. A clip playing there is split.")),
                        ("index", count("Place in the clip order instead of a time; 0 is first.")),
                    ],
                    clip_look(),
                ),
                &["media"],
            ),
            edit::add_clip,
        ),
        t(
            "update_clip",
            false,
            "Changes one clip: which part of the source it plays, sound, fades or framing. Later clips move to stay joined on; titles and music do not move.",
            edits(join(vec![("clip", s("Clip id.")), ("from", pos("Seconds into the source to start from.")), ("to", pos("Seconds into the source to stop at."))], clip_look()), &["clip"]),
            edit::update_clip,
        ),
        t("split_clip", false, "Splits the clip at a timeline time into two.", edits(vec![("at", pos("Timeline time."))], &["at"]), edit::split_clip),
        t("move_clip", false, "Moves a clip to another place in the order.", edits(vec![("clip", s("Clip id.")), ("index", count("Its new place; 0 is first."))], &["clip", "index"]), edit::move_clip),
        t(
            "cut_ranges",
            false,
            "Takes parts out of the video and closes the gaps. All times are on the timeline as it is before this call, so send every cut together. Titles move with the footage; titles wholly inside a cut are removed. Music keeps playing unchanged.",
            edits(
                vec![("ranges", list(json!({ "type": "object", "properties": { "start": { "type": "number", "minimum": 0 }, "end": { "type": "number", "minimum": 0 } }, "required": ["start", "end"], "additionalProperties": false }), "The parts to take out, in seconds."))],
                &["ranges"],
            ),
            edit::cut_ranges,
        ),
        t(
            "remove_items",
            false,
            "Removes clips, titles or music tracks by id. Titles do not move when a clip is removed; use cut_ranges to keep them with the footage.",
            edits(vec![("ids", list(json!({ "type": "string" }), "Clip, title or music ids."))], &["ids"]),
            edit::remove_items,
        ),
        t(
            "add_text",
            false,
            "Adds a title or caption over the video. Use \\n for a new line. Long lines are not wrapped, so check with get_frames.",
            edits(join(vec![("text", s("The words."))], title()), &["text", "start", "end"]),
            edit::add_text,
        ),
        t("update_text", false, "Changes a title: words, time, place or look.", edits(join(vec![("id", s("Title id.")), ("text", s("The words."))], title()), &["id"]), edit::update_text),
        t(
            "add_music",
            false,
            "Adds music, or the sound of any media file, under the video. Ends with the video unless \"to\" is given.",
            edits(join(vec![("media", s("Media id, or its file name."))], track()), &["media"]),
            edit::add_music,
        ),
        t("update_music", false, "Changes a music track.", edits(join(vec![("id", s("Music id."))], track()), &["id"]), edit::update_music),
        t("get_notes", true, "Gives the review notes the person made on the Review tab, with where each falls on the timeline now.", with(vec![], &[]), edit::get_notes),
        t(
            "find_silence",
            true,
            "Finds quiet stretches in the clips' own sound, as timeline ranges ready for cut_ranges. Also gives how loud each clip is, to help choose the threshold. Listens to volume only: it does not know what is said.",
            with(
                vec![
                    ("threshold_db", range(-90.0, 0.0, "Quieter than this counts as silence. Default -35. Try nearer the clip's mean volume when the room is noisy.")),
                    ("min_seconds", range(0.1, 60.0, "Shortest silence to report. Default 0.6.")),
                    ("keep_seconds", range(0.0, 5.0, "Quiet left on each side so words are not clipped. Default 0.12.")),
                    ("clip", s("Only this clip id.")),
                ],
                &[],
            ),
            media::find_silence,
        ),
        t(
            "get_frames",
            true,
            "Shows pictures of the finished video at the times given, with titles, fades and framing. With media, shows that source file instead.",
            with(
                vec![
                    ("times", list(json!({ "type": "number", "minimum": 0 }), "Up to 12 times in seconds: on the timeline, or in the source file when media is given.")),
                    ("media", s("Media id or file name, to look at footage before using it.")),
                    ("width", json!({ "type": "integer", "minimum": 160, "maximum": 1920, "description": "Longest side in pixels. Default 768." })),
                ],
                &["times"],
            ),
            media::get_frames,
        ),
        t(
            "render",
            false,
            "Renders the edit to an MP4 in the project's exports folder. Never replaces an existing file. If it is not finished within wait_seconds, use render_status.",
            with(
                vec![
                    ("quality", one(&["maximum", "very_high", "high", "good", "smaller", "draft"], "Default high, for YouTube. draft is quick to check.")),
                    ("height_class", height("Short side of the video. Default: the canvas size.")),
                    ("name", s("File name. Default: the project's name and the next version number.")),
                    wait(),
                ],
                &[],
            ),
            render::render,
        ),
        t("render_status", true, "Says how a render is going, waiting for it to finish up to wait_seconds.", obj(vec![("render", s("The render id.")), wait()], &["render"]), render::status),
        t("cancel_render", false, "Stops a render and removes its unfinished file.", obj(vec![("render", s("The render id."))], &["render"]), render::cancel),
        t("undo", false, "Takes back the last edit made with these tools. Refuses if the edit was changed in the app since, so the person's work is not lost.", with(vec![], &[]), edit::undo),
    ]
}

pub fn call(ctx: &Ctx, t: &Tool, args: &Value) -> Res {
    check(args, &t.schema, "")?;
    (t.run)(ctx, args)
}

/// Checks a value against the parts of JSON Schema the table uses, with messages an agent can act on.
fn check(v: &Value, s: &Value, at: &str) -> Result<(), String> {
    let name = if at.is_empty() { "The arguments" } else { at };
    let kind = s["type"].as_str().unwrap_or("");
    let ok = match kind {
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "number" => v.is_number(),
        "integer" => v.as_f64().is_some_and(|n| n.fract() == 0.0),
        "array" => v.is_array(),
        "object" => v.is_object(),
        _ => true,
    };
    if !ok {
        return Err(format!("{name} must be of type {kind}."));
    }
    if let Some(e) = s["enum"].as_array() {
        if !e.iter().any(|x| x == v || (v.is_number() && x.as_f64() == v.as_f64())) {
            let l: Vec<String> = e.iter().map(|x| x.as_str().map(String::from).unwrap_or_else(|| x.to_string())).collect();
            return Err(format!("{name} must be one of: {}.", l.join(", ")));
        }
    }
    if let Some(n) = v.as_f64() {
        if s["minimum"].as_f64().is_some_and(|m| n < m) {
            return Err(format!("{name} must be at least {}.", s["minimum"]));
        }
        if s["maximum"].as_f64().is_some_and(|m| n > m) {
            return Err(format!("{name} must be at most {}.", s["maximum"]));
        }
    }
    if let Some(a) = v.as_array() {
        if (a.len() as u64) < s["minItems"].as_u64().unwrap_or(0) {
            return Err(format!("{name} must not be empty."));
        }
        for (i, x) in a.iter().enumerate() {
            check(x, &s["items"], &format!("{name}[{i}]"))?;
        }
    }
    if let Some(o) = v.as_object() {
        let known = s["properties"].as_object();
        for (k, x) in o {
            let Some(p) = known.and_then(|p| p.get(k)) else {
                let l: Vec<String> = known.map(|p| p.keys().cloned().collect()).unwrap_or_default();
                return Err(format!("There is no \"{k}\" here. Known: {}.", l.join(", ")));
            };
            check(x, p, k)?;
        }
        for r in s["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if !o.contains_key(r) {
                return Err(format!("\"{r}\" is needed."));
            }
        }
    }
    Ok(())
}

/* ---------- finding and opening projects ---------- */

/// Every project the app knows: its recent list and its projects folder.
pub fn known() -> Vec<PathBuf> {
    let s = Settings::load();
    let mut v: Vec<PathBuf> = s.recent().iter().map(|r| PathBuf::from(&r.dir)).collect();
    if let Ok(rd) = std::fs::read_dir(s.projects_dir()) {
        v.extend(rd.flatten().map(|d| d.path()));
    }
    let mut seen = std::collections::HashSet::new();
    v.retain(|d| d.join("project.json").is_file() && seen.insert(d.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()));
    v
}
fn name_of(dir: &Path) -> Option<String> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("project.json")).ok()?).ok()?;
    v["name"].as_str().map(String::from)
}
pub fn find_dir(args: &Value) -> Result<PathBuf, String> {
    let want = args["project"].as_str().unwrap_or("").trim();
    let p = Path::new(want);
    if p.is_absolute() {
        let d = if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("project.json")) { p.parent().unwrap_or(p) } else { p };
        return if d.join("project.json").is_file() { Ok(d.to_path_buf()) } else { Err(format!("There is no Cutting Room project in {}.", d.display())) };
    }
    let same = |a: &str| a.trim().to_lowercase() == want.to_lowercase();
    let mut hits: Vec<PathBuf> = known().into_iter().filter(|d| name_of(d).is_some_and(|n| same(&n)) || d.file_name().is_some_and(|n| same(&n.to_string_lossy()))).collect();
    match hits.len() {
        1 => Ok(hits.remove(0)),
        0 => Err(format!("No project is called \"{want}\". Use list_projects, or give the project's full folder path.")),
        _ => Err(format!("More than one project is called \"{want}\". Give the folder instead: {}", hits.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join("; "))),
    }
}
/// Reads a project. A damaged one is left for the app, which recovers it with the person watching.
pub fn open(dir: &Path) -> Result<Project, String> {
    let t = std::fs::read_to_string(dir.join("project.json")).map_err(|e| format!("Could not open the project: {e}"))?;
    let mut p: Project = serde_json::from_str(&t).map_err(|e| format!("project.json is damaged ({e}). Open it in Cutting Room to recover the last good copy."))?;
    project::normalise(&mut p, dir);
    Ok(p)
}
/// Reads a project for looking only.
pub fn read(args: &Value) -> Result<(PathBuf, Project), String> {
    let dir = find_dir(args)?;
    let _l = project::lock(&dir)?;
    let p = open(&dir)?;
    Ok((dir, p))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arguments_are_checked() {
        let all = all();
        let t = |n: &str| all.iter().find(|t| t.name == n).unwrap();
        let bad = |n: &str, v: Value| check(&v, &t(n).schema, "").unwrap_err();
        assert!(bad("split_clip", json!({ "project": "x" })).contains("\"at\" is needed"));
        assert!(bad("split_clip", json!({ "project": "x", "at": "3" })).contains("number"));
        assert!(bad("split_clip", json!({ "project": "x", "at": -1 })).contains("at least"));
        assert!(bad("split_clip", json!({ "project": "x", "at": 1, "time": 2 })).contains("no \"time\""));
        assert!(bad("set_canvas", json!({ "project": "x", "fps": 31 })).contains("one of"));
        assert!(bad("cut_ranges", json!({ "project": "x", "ranges": [{ "start": 1 }] })).contains("\"end\" is needed"));
        assert!(check(&json!({ "project": "x", "height_class": 1080 }), &t("render").schema, "").is_ok());
    }
}
