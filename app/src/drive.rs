//! Test driver (only with `--features drive`): runs the real screens in a hidden window from a
//! script, so they can be tested without touching the mouse, the keyboard or the screen.
//!
//! Set CUTTING_ROOM_DRIVE to a folder and write `cmd.txt` there (write it under another name,
//! then rename it). One command per line, in window pixels: `move x y`, `down`, `up`,
//! `wheel points`, `key <egui name> [ctrl] [shift]`, `text <words>`, `paste`, `wait ms`, `shot file.png`.
//! `done.txt` appears when the script has finished.

use egui::{Event, Modifiers, PointerButton, Pos2};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub struct Drive {
    dir: PathBuf,
    queue: VecDeque<String>,
    running: bool,
    until: Option<Instant>,
    pos: Pos2,
    release: Option<(egui::Key, Modifiers)>,
    pub shot: Option<PathBuf>,
}

impl Drive {
    pub fn from_env() -> Option<Drive> {
        let dir = PathBuf::from(std::env::var_os("CUTTING_ROOM_DRIVE")?);
        Some(Drive { dir, queue: VecDeque::new(), running: false, until: None, pos: Pos2::ZERO, release: None, shot: None })
    }

    /// Feeds at most one command into this frame. Returns true when the clipboard should be pasted.
    pub fn step(&mut self, raw: &mut egui::RawInput, ppp: f32) -> bool {
        raw.focused = true;
        if let Some((key, modifiers)) = self.release.take() {
            raw.modifiers = modifiers;
            raw.events.push(Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers });
            return false;
        }
        if self.until.is_some_and(|t| Instant::now() < t) {
            return false;
        }
        self.until = None;
        if self.queue.is_empty() {
            if self.running {
                self.running = false;
                let _ = std::fs::write(self.dir.join("done.txt"), "ok");
            }
            let f = self.dir.join("cmd.txt");
            let Ok(s) = std::fs::read_to_string(&f) else { return false };
            let _ = std::fs::remove_file(&f);
            self.queue = s.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
            self.running = true;
        }
        let Some(line) = self.queue.pop_front() else { return false };
        let (cmd, rest) = line.split_once(' ').unwrap_or((&line, ""));
        let button = |pressed, pos| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        match cmd {
            "move" => {
                let v: Vec<f32> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                if let [x, y] = v[..] {
                    self.pos = Pos2::new(x / ppp, y / ppp);
                    raw.events.push(Event::PointerMoved(self.pos));
                }
            }
            "down" => raw.events.push(button(true, self.pos)),
            "up" => raw.events.push(button(false, self.pos)),
            "wheel" => raw.events.push(Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, rest.parse().unwrap_or(0.0)), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE }),
            "text" => raw.events.push(Event::Text(rest.into())),
            "wait" => self.until = Some(Instant::now() + Duration::from_millis(rest.parse().unwrap_or(100))),
            "shot" => self.shot = Some(self.dir.join(rest)),
            "paste" => return true,
            "key" => {
                let mut w = rest.split_whitespace();
                if let Some(key) = w.next().and_then(egui::Key::from_name) {
                    let m: Vec<&str> = w.collect();
                    let (ctrl, shift) = (m.contains(&"ctrl"), m.contains(&"shift"));
                    let modifiers = Modifiers { ctrl, command: ctrl, shift, ..Default::default() };
                    raw.modifiers = modifiers;
                    raw.events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
                    self.release = Some((key, modifiers));
                }
            }
            _ => eprintln!("drive: unknown command {line}"),
        }
        false
    }
}

/// Saves the finished frame (BGRA rows) as a PNG.
pub fn save(px: &[[u8; 4]], w: u32, h: u32, file: &std::path::Path) {
    let data: Vec<u8> = px.iter().flat_map(|p| [p[2], p[1], p[0], 255]).collect();
    if let Some(pm) = tiny_skia::IntSize::from_wh(w, h).and_then(|s| tiny_skia::Pixmap::from_vec(data, s)) {
        let _ = pm.save_png(file);
    }
}
