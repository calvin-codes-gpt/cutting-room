//! Review notes (project.reviews): the grease-pencil notes made on the Review tab.
//! Keys and order match what the old web screen wrote (`serializeReviews`), so projects open in either version.
//! Every struct keeps keys it does not know in `extra`, so nothing is lost on save.
//! The decoded picture of a frame is never stored here: only `img`, the clean frame saved in the project folder.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// What a review was made of: a file, and the render or media item it came from.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Source {
    pub path: String,
    pub media_id: Option<String>,
    pub render_id: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One mark drawn on a frame. Points are normalised (0..1 of the picture's width and height).
/// `k` is pen, arrow, box or circle; `c` is a #rrggbb colour.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Stroke {
    pub k: String,
    pub c: String,
    pub p: Vec<[f64; 2]>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A frame a note is about: `role` is "at" (a moment), or "in" / "out" (the ends of a section).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct NoteFrame {
    pub t: f64,
    pub role: String,
    pub strokes: Vec<Stroke>,
    /// Project-relative path of the clean frame (review/<id>/NN_role_time.jpg).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub img: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Note {
    /// The note's number within its review (never reused); the list shows positions by time instead.
    pub n: u32,
    pub start: f64,
    pub end: Option<f64>,
    pub text: String,
    /// fix, think or keep
    pub verdict: String,
    pub tags: Vec<String>,
    pub frames: Vec<NoteFrame>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Review {
    pub id: String,
    pub title: String,
    pub source: Source,
    pub created: f64,
    /// Last note number handed out.
    pub seq: u32,
    pub notes: Vec<Note>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated: Option<f64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Review {
    /// Notes in time order (ties by number), like the old ordered().
    pub fn ordered(&self) -> Vec<&Note> {
        let mut v: Vec<&Note> = self.notes.iter().collect();
        v.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal).then(a.n.cmp(&b.n)));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn old_style() -> Value {
        json!({
            "id": "abc123xyz", "title": "Lyric video v2",
            "source": { "path": "C:\\Videos\\out\\Lyric v2.mp4", "renderId": "r1", "mediaId": null },
            "created": 1_700_000_000_000.0, "seq": 2, "updated": 1_700_000_100_000.0,
            "notes": [
                { "n": 1, "start": 12.5, "end": null, "text": "Lyric lands two frames late.", "verdict": "fix", "tags": ["Sync", "Text"],
                  "frames": [ { "t": 12.5, "role": "at", "img": "review/abc123xyz/01_at_00m12s50.jpg",
                    "strokes": [ { "k": "pen", "c": "#f2c230", "p": [[0.1, 0.2], [0.3, 0.4]] }, { "k": "box", "c": "#ff3b30", "p": [[0.5, 0.5], [0.7, 0.6]] } ] } ] },
                { "n": 2, "start": 20.0, "end": 24.25, "text": "", "verdict": "keep", "tags": [], "future": true,
                  "frames": [ { "t": 20.0, "role": "in", "strokes": [], "img": "review/abc123xyz/02_in_00m20s00.jpg" },
                              { "t": 24.25, "role": "out", "strokes": [] } ] }
            ],
            "someNewKey": { "a": 1 }
        })
    }

    #[test]
    fn old_review_round_trips() {
        let v = old_style();
        let r: Review = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(r.id, "abc123xyz");
        assert_eq!(r.source.render_id.as_deref(), Some("r1"));
        assert_eq!(r.source.media_id, None);
        assert_eq!(r.notes.len(), 2);
        assert_eq!(r.notes[0].frames[0].strokes[1].k, "box");
        assert_eq!(r.notes[0].frames[0].strokes[0].p[1], [0.3, 0.4]);
        assert_eq!(r.notes[1].end, Some(24.25));
        assert_eq!(r.notes[1].frames[1].img, None);
        assert!(r.notes[1].extra.contains_key("future"));
        assert!(r.extra.contains_key("someNewKey"));
        let back = serde_json::to_value(&r).unwrap();
        assert_eq!(back, v);
        // Key order is kept, too (the old app wrote id, title, source, created, seq, ...).
        let keys: Vec<&String> = back.as_object().unwrap().keys().collect();
        assert_eq!(&keys[..5], &["id", "title", "source", "created", "seq"]);
    }

    #[test]
    fn sparse_review_loads() {
        let r: Review = serde_json::from_value(json!({ "id": "x", "source": { "path": "a.mp4" } })).unwrap();
        assert!(r.notes.is_empty());
        assert_eq!(r.seq, 0);
        assert_eq!(r.source.path, "a.mp4");
    }

    #[test]
    fn ordered_by_time_then_number() {
        let mut r = Review::default();
        for (n, s) in [(1, 5.0), (2, 1.0), (3, 5.0)] {
            r.notes.push(Note { n, start: s, ..Default::default() });
        }
        assert_eq!(r.ordered().iter().map(|n| n.n).collect::<Vec<_>>(), vec![2, 1, 3]);
    }
}
