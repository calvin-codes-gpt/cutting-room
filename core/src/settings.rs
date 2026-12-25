//! settings.json in the app's data folder (the same file the Tauri version used, so nothing is lost).

use serde_json::{json, Map, Value};
use std::path::PathBuf;

pub const DEFAULT_TAGS: [&str; 8] = ["Sync", "Text", "Motion", "Colour", "Pacing", "Facts", "Audio", "Story"];

#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    pub name: String,
    pub bg: String,
    pub fg: String,
}
pub fn default_channels() -> Vec<Channel> {
    vec![
        Channel { name: "Render Anthem".into(), bg: "#ff3b3b".into(), fg: "#ffffff".into() },
        Channel { name: "The Horizon Problem".into(), bg: "#ffffff".into(), fg: "#000000".into() },
    ]
}

#[derive(Debug, Clone)]
pub struct Recent {
    pub dir: String,
    pub name: String,
    pub at: f64,
}

/// Settings stay a JSON object so keys this version does not know survive.
#[derive(Debug, Clone, Default)]
pub struct Settings {
    pub map: Map<String, Value>,
}

/// The data folder: CUTTING_ROOM_USERDATA, else %APPDATA%\studio.cuttingroom.desktop (Tauri's app_data_dir).
pub fn user_data() -> PathBuf {
    match std::env::var_os("CUTTING_ROOM_USERDATA") {
        Some(p) => PathBuf::from(p),
        None => dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("studio.cuttingroom.desktop"),
    }
}

impl Settings {
    pub fn file() -> PathBuf {
        user_data().join("settings.json")
    }
    pub fn load() -> Self {
        let map = std::fs::read_to_string(Self::file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        Settings { map }
    }
    pub fn save(&self) -> Result<(), String> {
        let f = Self::file();
        std::fs::create_dir_all(f.parent().unwrap()).map_err(|e| e.to_string())?;
        let tmp = f.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&self.map).unwrap()).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &f).map_err(|e| e.to_string())
    }
    pub fn str(&self, k: &str) -> Option<String> {
        self.map.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from)
    }
    pub fn set(&mut self, k: &str, v: Value) {
        self.map.insert(k.into(), v);
    }
    pub fn ffmpeg_path(&self) -> Option<String> {
        self.str("ffmpegPath")
    }
    pub fn reopen_last(&self) -> bool {
        self.map.get("reopenLast").and_then(Value::as_bool).unwrap_or(true)
    }
    pub fn projects_dir(&self) -> PathBuf {
        self.str("projectsDir").map(PathBuf::from).unwrap_or_else(|| dirs::document_dir().unwrap_or_else(|| crate::ffmpeg::home().unwrap_or_default()).join("Cutting Room"))
    }
    pub fn tags(&self) -> Vec<String> {
        match self.map.get("tags") {
            Some(Value::Array(a)) if !a.is_empty() => a.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
            _ => DEFAULT_TAGS.iter().map(|s| s.to_string()).collect(),
        }
    }
    pub fn set_tags(&mut self, t: &[String]) {
        self.set("tags", json!(t));
    }
    pub fn channels(&self) -> Vec<Channel> {
        match self.map.get("channels") {
            Some(Value::Array(a)) if !a.is_empty() => a
                .iter()
                .map(|c| Channel {
                    name: c["name"].as_str().unwrap_or("").into(),
                    bg: c["bg"].as_str().unwrap_or("#ff3b3b").into(),
                    fg: c["fg"].as_str().unwrap_or("#ffffff").into(),
                })
                .collect(),
            _ => default_channels(),
        }
    }
    pub fn set_channels(&mut self, c: &[Channel]) {
        self.set("channels", Value::Array(c.iter().map(|c| json!({"name": c.name, "bg": c.bg, "fg": c.fg})).collect()));
    }
    pub fn recent(&self) -> Vec<Recent> {
        match self.map.get("recent") {
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|r| Some(Recent { dir: r["dir"].as_str()?.into(), name: r["name"].as_str().unwrap_or("").into(), at: r["at"].as_f64().unwrap_or(0.0) }))
                .collect(),
            _ => vec![],
        }
    }
    /// Puts a project at the top of the recent list (12 kept).
    pub fn add_recent(&mut self, dir: &str, name: &str) {
        let mut r = vec![json!({"dir": dir, "name": name, "at": crate::util::now_ms()})];
        if let Some(Value::Array(old)) = self.map.get("recent") {
            r.extend(old.iter().filter(|x| x["dir"] != dir).cloned());
        }
        r.truncate(12);
        self.set("recent", Value::Array(r));
    }
    pub fn forget_recent(&mut self, dir: &str) {
        if let Some(Value::Array(old)) = self.map.get("recent") {
            let r: Vec<Value> = old.iter().filter(|x| x["dir"] != dir).cloned().collect();
            self.set("recent", Value::Array(r));
        }
    }
}
