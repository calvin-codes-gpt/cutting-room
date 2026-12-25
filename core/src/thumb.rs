//! Thumbnail documents (project.thumbs): a landscape 1280x720 thumbnail or a vertical 1080x1920 cover made of
//! a background and a stack of layers, plus the settings of its YouTube preview.
//!
//! The field names and shapes match what the old web screen wrote, so projects open in either version.
//! Every struct keeps keys it does not know in `extra`.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const LANDSCAPE: (u32, u32) = (1280, 720);
pub const VERTICAL: (u32, u32) = (1080, 1920);

fn one() -> f64 {
    1.0
}
fn source_over() -> String {
    "source-over".into()
}

/// A drop shadow under a layer.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Shadow {
    pub on: bool,
    pub c: String,
    pub a: f64,
    pub blur: f64,
    pub x: f64,
    pub y: f64,
}
impl Default for Shadow {
    fn default() -> Self {
        Shadow { on: false, c: "#000000".into(), a: 0.7, blur: 24.0, x: 10.0, y: 10.0 }
    }
}
impl Shadow {
    pub fn new(on: bool, c: &str, a: f64, blur: f64, x: f64, y: f64) -> Self {
        Shadow { on, c: c.into(), a, blur, x, y }
    }
}

/// An outline (text, shapes, lines, photo outlines).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Stroke {
    pub on: bool,
    pub c: String,
    pub w: f64,
}
impl Default for Stroke {
    fn default() -> Self {
        Stroke { on: false, c: "#000000".into(), w: 10.0 }
    }
}
impl Stroke {
    pub fn new(on: bool, c: &str, w: f64) -> Self {
        Stroke { on, c: c.into(), w }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Fill {
    pub on: bool,
    pub c: String,
}
impl Default for Fill {
    fn default() -> Self {
        Fill { on: true, c: "#ffd23f".into() }
    }
}
impl Fill {
    pub fn new(on: bool, c: &str) -> Self {
        Fill { on, c: c.into() }
    }
}

/// The box behind text.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TextBox {
    pub on: bool,
    pub c: String,
    pub pad: f64,
    pub r: f64,
}
impl Default for TextBox {
    fn default() -> Self {
        TextBox { on: false, c: "#ff3b3b".into(), pad: 18.0, r: 10.0 }
    }
}

/// Photo adjustments in percent (100 = unchanged) and blur in px.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Fx {
    pub b: f64,
    pub c: f64,
    pub s: f64,
    pub blur: f64,
}
impl Default for Fx {
    fn default() -> Self {
        Fx { b: 100.0, c: 100.0, s: 100.0, blur: 0.0 }
    }
}

/// Which ends of a line carry an arrow head.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Head {
    pub a: bool,
    pub b: bool,
}
impl Default for Head {
    fn default() -> Self {
        Head { a: false, b: true }
    }
}

/// The canvas background: solid, linear gradient or radial glow.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Bg {
    pub mode: String,
    pub c1: String,
    pub c2: String,
    pub angle: f64,
}
impl Default for Bg {
    fn default() -> Self {
        Bg { mode: "solid".into(), c1: "#151515".into(), c2: "#ff3b3b".into(), angle: 135.0 }
    }
}
impl Bg {
    pub fn new(mode: &str, c1: &str, c2: &str, angle: f64) -> Self {
        Bg { mode: mode.into(), c1: c1.into(), c2: c2.into(), angle }
    }
}

/// One layer. The old app kept different keys per type; here every key exists on every layer (the keys
/// a type does not use keep their defaults), which the old app reads without trouble.
/// `kind` is text, image, rect, ellipse, tri, star, arrow or line.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Layer {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub rot: f64,
    #[serde(default = "one")]
    pub opacity: f64,
    #[serde(default = "source_over")]
    pub blend: String,
    pub hidden: bool,
    pub locked: bool,
    pub sh: Shadow,
    // text
    pub text: String,
    pub font: String,
    pub size: f64,
    pub color: String,
    pub align: String,
    pub lh: f64,
    pub ls: f64,
    pub upper: bool,
    #[serde(rename = "box")]
    pub box_: TextBox,
    // text, shapes, lines and photo outlines
    pub st: Stroke,
    // photos
    pub src: Option<String>,
    pub flip: bool,
    pub fx: Fx,
    pub ol: Stroke,
    /// Corner radius (photos and boxes).
    pub r: f64,
    // lines
    pub head: Head,
    // shapes
    pub fill: Fill,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
impl Default for Layer {
    fn default() -> Self {
        Layer {
            id: crate::util::uid(),
            kind: "rect".into(),
            x: 640.0,
            y: 360.0,
            w: 320.0,
            h: 320.0,
            rot: 0.0,
            opacity: 1.0,
            blend: source_over(),
            hidden: false,
            locked: false,
            sh: Shadow::default(),
            text: String::new(),
            font: "Anton".into(),
            size: 150.0,
            color: "#ffffff".into(),
            align: "center".into(),
            lh: 1.0,
            ls: 0.0,
            upper: true,
            box_: TextBox::default(),
            st: Stroke::default(),
            src: None,
            flip: false,
            fx: Fx::default(),
            ol: Stroke::new(false, "#ffffff", 10.0),
            r: 0.0,
            head: Head::default(),
            fill: Fill::default(),
            extra: Map::new(),
        }
    }
}

impl Layer {
    /// A new layer of `kind` for a w x h canvas, with the old mk() defaults.
    /// "block" makes a full-canvas colour rectangle.
    pub fn new(kind: &str, cw: f64, ch: f64) -> Layer {
        let mut l = Layer { kind: kind.into(), x: cw / 2.0, y: ch / 2.0, ..Default::default() };
        match kind {
            "text" => {
                l.text = "BIG TEXT".into();
                l.st = Stroke::new(true, "#000000", 10.0);
                l.w = 10.0;
                l.h = 10.0;
                l.sh.on = true;
            }
            "image" => {
                l.w = 640.0;
                l.h = 360.0;
            }
            "line" => {
                l.w = 420.0;
                l.h = 40.0;
                l.st = Stroke::new(true, "#ffd23f", 16.0);
            }
            _ => {
                l.w = 320.0;
                l.h = if kind == "rect" { 200.0 } else if kind == "arrow" { 170.0 } else { 320.0 };
                l.fill = Fill::new(true, "#ffd23f");
                l.st = Stroke::new(false, "#000000", 10.0);
                l.r = if kind == "rect" { 16.0 } else { 0.0 };
            }
        }
        if kind == "block" {
            l.kind = "rect".into();
            l.w = cw;
            l.h = ch;
            l.r = 0.0;
            l.fill = Fill::new(true, "#ff3b3b");
        }
        if kind == "arrow" {
            l.w = 360.0;
        }
        l
    }
    pub fn is_text(&self) -> bool {
        self.kind == "text"
    }
    pub fn is_image(&self) -> bool {
        self.kind == "image"
    }
    pub fn is_shape(&self) -> bool {
        matches!(self.kind.as_str(), "rect" | "ellipse" | "tri" | "star" | "arrow")
    }
}

/// The settings of the YouTube preview pages for one thumbnail.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Pv {
    pub title: String,
    pub channel: String,
    pub views: String,
    pub age: String,
    pub dur: String,
    /// Avatar colours (used when there is no avatar picture).
    pub avc: String,
    pub avt: String,
    /// Empty until the preview has been set up; then home, search, upnext, mobile, msearch, sizes (landscape)
    /// or shelf, mshelf, vsizes (vertical).
    pub layout: String,
    /// dark or light
    pub theme: String,
    pub hl: bool,
    pub blur: bool,
    pub grey: bool,
    /// Your place in the results, 1 = top.
    pub pos: f64,
    /// A data: URL of the avatar picture, if one was chosen.
    pub avatar: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
impl Default for Pv {
    fn default() -> Self {
        Pv {
            title: String::new(),
            channel: String::new(),
            views: String::new(),
            age: String::new(),
            dur: String::new(),
            avc: "#ff3b3b".into(),
            avt: "#ffffff".into(),
            layout: String::new(),
            theme: "dark".into(),
            hl: true,
            blur: false,
            grey: false,
            pos: 2.0,
            avatar: None,
            extra: Map::new(),
        }
    }
}
impl Pv {
    /// Not filled in yet (an old thumbnail that was never opened in the preview).
    pub fn is_unset(&self) -> bool {
        self.layout.is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ThumbDoc {
    pub id: String,
    /// "h" (landscape, 1280x720) or "v" (vertical, 1080x1920); missing in the oldest files, meaning "h".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fmt: Option<String>,
    pub name: String,
    pub bg: Bg,
    pub layers: Vec<Layer>,
    #[serde(skip_serializing_if = "Pv::is_unset")]
    pub pv: Pv,
    pub created: f64,
    pub updated: f64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
impl Default for ThumbDoc {
    fn default() -> Self {
        let now = crate::util::now_ms();
        ThumbDoc { id: crate::util::uid(), fmt: Some("h".into()), name: "Thumbnail".into(), bg: Bg::default(), layers: vec![], pv: Pv::default(), created: now, updated: now, extra: Map::new() }
    }
}
impl ThumbDoc {
    pub fn is_vertical(&self) -> bool {
        self.fmt.as_deref() == Some("v")
    }
    /// 1280x720, or 1080x1920 for a vertical cover.
    pub fn size(&self) -> (u32, u32) {
        if self.is_vertical() {
            VERTICAL
        } else {
            LANDSCAPE
        }
    }
    pub fn sizef(&self) -> (f64, f64) {
        let (w, h) = self.size();
        (w as f64, h as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // What the old "Big reaction" template wrote into project.json (text sized, ids made up).
    const OLD: &str = r##"{"id":"k3j9x2a1b2c","fmt":"h","name":"Thumbnail","bg":{"mode":"linear","c1":"#ff2d2d","c2":"#4a0000","angle":135},
    "layers":[
      {"id":"l1","type":"ellipse","x":985,"y":330,"rot":0,"opacity":1,"blend":"source-over","hidden":false,"locked":false,"sh":{"on":true,"c":"#000000","a":0.6,"blur":20,"x":6,"y":8},"w":400,"h":400,"fill":{"on":false,"c":"#ffffff"},"st":{"on":true,"c":"#ffffff","w":16},"r":0},
      {"id":"l2","type":"arrow","x":740,"y":530,"rot":-28,"opacity":1,"blend":"source-over","hidden":false,"locked":false,"sh":{"on":true,"c":"#000000","a":0.7,"blur":18,"x":8,"y":10},"w":270,"h":140,"fill":{"on":true,"c":"#ffd23f"},"st":{"on":true,"c":"#000000","w":8},"r":0},
      {"id":"l3","type":"text","x":350,"y":350,"rot":0,"opacity":1,"blend":"source-over","hidden":false,"locked":false,"sh":{"on":true,"c":"#000000","a":0.85,"blur":30,"x":12,"y":14},"text":"IT'S\nOVER","font":"Anton","size":240,"color":"#ffd23f","st":{"on":true,"c":"#000000","w":14},"align":"center","lh":0.92,"ls":0,"upper":true,"box":{"on":false,"c":"#ff3b3b","pad":18,"r":10},"w":420,"h":442},
      {"id":"l4","type":"image","x":640,"y":360,"rot":0,"opacity":1,"blend":"multiply","hidden":false,"locked":true,"sh":{"on":false,"c":"#000000","a":0.7,"blur":24,"x":10,"y":10},"src":"assets/thumb_ab12cd.png","w":1280,"h":720,"flip":false,"fx":{"b":100,"c":110,"s":100,"blur":0},"ol":{"on":false,"c":"#ffffff","w":10},"r":0,"future":{"k":1}},
      {"id":"l5","type":"line","x":300,"y":200,"rot":-20,"opacity":0.5,"blend":"source-over","hidden":true,"locked":false,"sh":{"on":false,"c":"#000000","a":0.7,"blur":24,"x":10,"y":10},"w":420,"h":40,"st":{"on":true,"c":"#ffd23f","w":16},"head":{"a":false,"b":true}}],
    "pv":{"title":"My video","channel":"Render Anthem","views":"1.2K","age":"2 days ago","dur":"12:42","avc":"#ff3b3b","avt":"#ffffff","layout":"home","theme":"dark","hl":true,"blur":false,"grey":false,"pos":2,"avatar":null},
    "created":1700000000000,"updated":1700000001234,"somethingNew":true}"##;

    #[test]
    fn round_trips_an_old_thumbnail() {
        let d: ThumbDoc = serde_json::from_str(OLD).unwrap();
        assert_eq!(d.layers.len(), 5);
        assert_eq!(d.size(), (1280, 720));
        assert!(!d.is_vertical());
        assert_eq!(d.pv.title, "My video");
        assert_eq!(d.layers[2].text, "IT'S\nOVER");
        assert_eq!(d.layers[2].box_.pad, 18.0);
        assert_eq!(d.layers[3].extra["future"]["k"], 1);
        assert_eq!(d.layers[3].blend, "multiply");
        assert_eq!(d.extra["somethingNew"], true);
        let back = serde_json::to_value(&d).unwrap();
        let orig: Value = serde_json::from_str(OLD).unwrap();
        // Every key the old file had is still there with the same value.
        fn same(a: &Value, b: &Value, path: &str) {
            match (a, b) {
                (Value::Object(x), Value::Object(y)) => {
                    for (k, v) in x {
                        let w = y.get(k).unwrap_or_else(|| panic!("lost {path}.{k}"));
                        same(v, w, &format!("{path}.{k}"));
                    }
                }
                (Value::Array(x), Value::Array(y)) => {
                    assert_eq!(x.len(), y.len(), "{path}");
                    for (i, (p, q)) in x.iter().zip(y).enumerate() {
                        same(p, q, &format!("{path}[{i}]"));
                    }
                }
                (Value::Number(x), Value::Number(y)) => assert_eq!(x.as_f64(), y.as_f64(), "{path}"),
                _ => assert_eq!(a, b, "{path}"),
            }
        }
        same(&orig, &back, "$");
        // And it reads back the same.
        let again: ThumbDoc = serde_json::from_value(back).unwrap();
        assert_eq!(again, d);
    }

    #[test]
    fn missing_keys_get_defaults() {
        let d: ThumbDoc = serde_json::from_str(r##"{"id":"a","name":"x","bg":{"mode":"solid","c1":"#000000"},"layers":[{"id":"b","type":"rect","x":1,"y":2}]}"##).unwrap();
        assert!(d.pv.is_unset());
        assert_eq!(d.layers[0].opacity, 1.0);
        assert_eq!(d.layers[0].blend, "source-over");
        let v = serde_json::to_value(&d).unwrap();
        assert!(v.get("pv").is_none());
        assert!(!d.is_vertical());
        let vt = ThumbDoc { fmt: Some("v".into()), ..Default::default() };
        assert_eq!(vt.size(), (1080, 1920));
    }

    #[test]
    fn mk_defaults() {
        let t = Layer::new("text", 1280.0, 720.0);
        assert!(t.sh.on && t.st.on && t.upper);
        let b = Layer::new("block", 1280.0, 720.0);
        assert_eq!((b.kind.as_str(), b.w, b.h), ("rect", 1280.0, 720.0));
        assert_eq!(Layer::new("arrow", 1280.0, 720.0).w, 360.0);
        assert_eq!(Layer::new("rect", 1280.0, 720.0).r, 16.0);
    }
}
