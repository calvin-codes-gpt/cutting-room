//! The "Preview on YouTube" view: controls on the left, the drawn page on the right.

use crate::ymock::{self, Card, Opts};
use crate::{photos, Env, Out, Thumbs, STAGE};
use cr_core::thumb::{Pv, ThumbDoc};
use cr_ui::gfx::{self, Frame};
use cr_ui::theme::{INK, MU, P};
use cr_ui::widgets;
use egui::{vec2, RichText, Sense};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

#[derive(Default)]
pub struct PrevState {
    frame: Option<Arc<Frame>>,
    key: u64,
    size: egui::Vec2,
    samples_h: Option<Vec<Card>>,
    samples_v: Option<Vec<Card>>,
    avatar: Option<(u64, Option<Arc<tiny_skia::Pixmap>>)>,
    pub force: u64,
}
impl PrevState {
    /// Drops the drawn page and the made-up thumbnails.
    pub fn free(&mut self) {
        self.frame = None;
        self.samples_h = None;
        self.samples_v = None;
        self.avatar = None;
        self.key = 0;
    }
    /// Asks for the page to be drawn again.
    pub fn invalidate(&mut self) {
        self.key = 0;
        self.force += 1;
    }
}

const LAND: [(&str, &str); 6] = [("home", "Home grid"), ("search", "Search"), ("upnext", "Up next"), ("mobile", "Phone home"), ("msearch", "Phone search"), ("sizes", "Size test")];
const VERT: [(&str, &str); 3] = [("shelf", "Shelf"), ("mshelf", "Phone shelf"), ("vsizes", "Size test")];

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 4 / 3 + 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(B64[(n >> 18) as usize & 63] as char);
        s.push(B64[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    s
}

pub fn b64_decode(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for ch in s.bytes() {
        let v = match B64.iter().position(|&c| c == ch) {
            Some(v) => v as u32,
            None => continue,
        };
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

fn hash_of<T: Hash>(t: &T) -> u64 {
    let mut h = DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

/// The picture a data: URL holds, if it can be read.
fn avatar_from(env: &Env, url: &str) -> Option<Arc<tiny_skia::Pixmap>> {
    let data = url.split_once(',')?.1;
    let bytes = b64_decode(data);
    if let Ok(pm) = tiny_skia::Pixmap::decode_png(&bytes) {
        return Some(Arc::new(pm));
    }
    let ff = env.ff.as_ref()?;
    let tmp = std::env::temp_dir().join(format!("cr_avatar_{}.img", hash_of(&url.len())));
    std::fs::write(&tmp, &bytes).ok()?;
    let r = photos::decode(ff, &tmp, 88, 88).ok();
    let _ = std::fs::remove_file(&tmp);
    r.map(Arc::new)
}

/// A chosen picture, cropped square at 88 px, as a PNG data: URL.
fn avatar_url(env: &Env, path: &std::path::Path) -> Result<String, String> {
    let ff = env.ff.as_ref().ok_or("FFmpeg is needed to read pictures.")?;
    let (w, h) = photos::probe_dims(ff, path).ok_or("That picture could not be opened.")?;
    let k = 88.0 / w.min(h) as f64;
    let (dw, dh) = (((w as f64 * k).round() as u32).max(88), ((h as f64 * k).round() as u32).max(88));
    let big = photos::decode(ff, path, dw, dh)?;
    let mut out = tiny_skia::Pixmap::new(88, 88).ok_or("empty picture")?;
    out.draw_pixmap(
        0,
        0,
        big.as_ref(),
        &tiny_skia::PixmapPaint::default(),
        tiny_skia::Transform::from_translate(-((dw as f32 - 88.0) / 2.0).floor(), -((dh as f32 - 88.0) / 2.0).floor()),
        None,
    );
    let png = out.encode_png().map_err(|e| e.to_string())?;
    Ok(format!("data:image/png;base64,{}", b64_encode(&png)))
}

fn me_card(pv: &Pv, thumb: Option<Arc<tiny_skia::Pixmap>>, avatar: Option<Arc<tiny_skia::Pixmap>>) -> Card {
    Card {
        me: true,
        title: if pv.title.trim().is_empty() { "Your video title".into() } else { pv.title.clone() },
        channel: if pv.channel.trim().is_empty() { "Your channel".into() } else { pv.channel.clone() },
        views: if pv.views.trim().is_empty() { String::new() } else { format!("{} views", pv.views.trim()) },
        age: pv.age.clone(),
        dur: pv.dur.clone(),
        thumb,
        avatar,
        avc: pv.avc.clone(),
        avt: pv.avt.clone(),
        desc: String::new(),
    }
}

fn spot_count(layout: &str) -> usize {
    match layout {
        "search" => 5,
        "upnext" => 8,
        "mobile" => 4,
        "msearch" => 5,
        "shelf" => 6,
        "mshelf" => 4,
        _ => 8,
    }
}

impl Thumbs {
    fn frame_pixmap(&self, id: &str) -> Option<Arc<tiny_skia::Pixmap>> {
        self.gallery.get(id)?.frame.as_ref()?.to_pixmap().map(Arc::new)
    }

    pub(crate) fn preview_view(&mut self, ui: &mut egui::Ui, env: &Env, docs: &mut [ThumbDoc], out: &mut Out) {
        let Some(i) = self.idx(docs) else {
            let r = ui.max_rect();
            gfx::fill(ui, r, STAGE, 0.0);
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "Press New to start a thumbnail", egui::FontId::proportional(18.0), cr_ui::theme::DIM);
            return;
        };
        let vertical = docs[i].is_vertical();
        let layouts: &[(&str, &str)] = if vertical { &VERT } else { &LAND };
        if !layouts.iter().any(|(k, _)| *k == docs[i].pv.layout) {
            docs[i].pv.layout = layouts[0].0.into();
        }
        let id = docs[i].id.clone();
        let others: Vec<(String, String)> = docs.iter().filter(|d| d.id != id && d.is_vertical() == vertical).map(|d| (d.id.clone(), d.name.clone())).collect();
        let mut changed = false;
        let mut want_avatar = false;
        let mut clear_avatar = false;
        let mut random = false;

        egui::Panel::left("tm_pv_ctl").exact_size(300.0).frame(egui::Frame::new().fill(P).inner_margin(egui::Margin::same(10))).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let pv = &mut docs[i].pv;
                ui.label(RichText::new("Title").color(MU));
                let r = ui.add(egui::TextEdit::multiline(&mut pv.title).desired_rows(2).desired_width(f32::INFINITY));
                changed |= r.changed();
                ui.label(RichText::new(format!("{}/100", pv.title.chars().count())).color(if pv.title.chars().count() > 100 { cr_ui::theme::DANGER } else { MU }).size(11.0));
                ui.add_space(4.0);
                ui.label(RichText::new("Channel").color(MU));
                ui.horizontal_wrapped(|ui| {
                    for c in &env.channels {
                        if widgets::chip(ui, &c.name, pv.channel == c.name).clicked() {
                            pv.channel = c.name.clone();
                            pv.avc = c.bg.clone();
                            pv.avt = c.fg.clone();
                            pv.avatar = None;
                            changed = true;
                        }
                    }
                });
                changed |= ui.add(egui::TextEdit::singleline(&mut pv.channel).desired_width(f32::INFINITY)).changed();
                ui.horizontal(|ui| {
                    if widgets::small(ui, "Avatar…").clicked() {
                        want_avatar = true;
                    }
                    if pv.avatar.is_some() && widgets::small(ui, "Remove avatar").clicked() {
                        clear_avatar = true;
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Views").color(MU));
                        changed |= ui.add(egui::TextEdit::singleline(&mut pv.views).desired_width(80.0)).changed();
                    });
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Age").color(MU));
                        changed |= ui.add(egui::TextEdit::singleline(&mut pv.age).desired_width(90.0)).changed();
                    });
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Length").color(MU));
                        changed |= ui.add(egui::TextEdit::singleline(&mut pv.dur).desired_width(60.0)).changed();
                    });
                });
                ui.add_space(8.0);
                ui.label(RichText::new("Page layout").color(MU));
                ui.horizontal_wrapped(|ui| {
                    for (k, n) in layouts {
                        if widgets::chip(ui, n, pv.layout == *k).clicked() {
                            pv.layout = (*k).into();
                            changed = true;
                        }
                    }
                });
                ui.add_space(6.0);
                ui.label(RichText::new("View").color(MU));
                ui.horizontal_wrapped(|ui| {
                    let dark = pv.theme != "light";
                    if widgets::chip(ui, "Dark", dark).clicked() {
                        pv.theme = "dark".into();
                        changed = true;
                    }
                    if widgets::chip(ui, "Light", !dark).clicked() {
                        pv.theme = "light".into();
                        changed = true;
                    }
                    if widgets::chip(ui, "Highlight mine", pv.hl).clicked() {
                        pv.hl = !pv.hl;
                        changed = true;
                    }
                    if widgets::chip(ui, "Squint test", pv.blur).clicked() {
                        pv.blur = !pv.blur;
                        changed = true;
                    }
                    if widgets::chip(ui, "Greyscale", pv.grey).clicked() {
                        pv.grey = !pv.grey;
                        changed = true;
                    }
                });
                if !others.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new("Compare with").color(MU));
                    ui.horizontal_wrapped(|ui| {
                        for (oid, name) in &others {
                            let on = self.compare.contains(oid);
                            if widgets::chip(ui, name, on).clicked() {
                                if on {
                                    self.compare.remove(oid);
                                } else {
                                    self.compare.insert(oid.clone());
                                }
                                changed = true;
                            }
                        }
                    });
                }
                if !matches!(pv.layout.as_str(), "sizes" | "vsizes") {
                    ui.add_space(6.0);
                    ui.label(RichText::new("Position").color(MU));
                    ui.horizontal(|ui| {
                        let mut p = pv.pos.round().clamp(1.0, 12.0) as i32;
                        egui::ComboBox::from_id_salt("tm_pv_pos").selected_text(if p == 1 { "1 (top)".to_string() } else { p.to_string() }).show_ui(ui, |ui| {
                            for n in 1..=12 {
                                if ui.selectable_value(&mut p, n, if n == 1 { "1 (top)".to_string() } else { n.to_string() }).changed() {
                                    changed = true;
                                }
                            }
                        });
                        pv.pos = p as f64;
                        if widgets::small(ui, "Random spot").clicked() {
                            random = true;
                        }
                    });
                }
                widgets::hint(ui, "Other cards are made-up samples. Your other thumbnails in this project can be shown alongside for an A/B look.");
            });
        });

        if random {
            let n = spot_count(&docs[i].pv.layout) as u64;
            let t = cr_core::util::now_ms() as u64;
            docs[i].pv.pos = ((t / 7 + t % 13) % n + 1) as f64;
            changed = true;
        }
        if clear_avatar {
            docs[i].pv.avatar = None;
            changed = true;
        }
        if want_avatar {
            if let Some(f) = Self::pick_pictures("Choose an avatar picture", false).first() {
                match avatar_url(env, f) {
                    Ok(u) => {
                        docs[i].pv.avatar = Some(u);
                        changed = true;
                    }
                    Err(e) => out.toast(e),
                }
            }
        }
        if changed {
            docs[i].updated = cr_core::util::now_ms();
            out.dirty = true;
            self.prev.invalidate();
        }

        egui::CentralPanel::default().frame(egui::Frame::new()).show_inside(ui, |ui| {
            let full = ui.max_rect();
            gfx::fill(ui, full, STAGE, 0.0);
            let doc = &docs[i];
            let pv = &doc.pv;
            let ppp = ui.ctx().pixels_per_point();
            let avail_w = (full.width() - 32.0).max(100.0);
            let pw = ymock::page_width(&pv.layout);
            let scale = (avail_w / pw).min(1.0);
            let s = scale * ppp;
            let stamp = |id: &str| self.gallery.get(id).map(|g| g.stamp.to_bits()).unwrap_or(0);
            let compare: Vec<&ThumbDoc> = docs.iter().filter(|d| d.id != doc.id && self.compare.contains(&d.id) && d.is_vertical() == vertical).collect();
            let key = hash_of(&(
                (self.prev.force, pv.title.as_str(), pv.channel.as_str(), pv.views.as_str(), pv.age.as_str(), pv.dur.as_str(), pv.avc.as_str(), pv.avt.as_str()),
                pv.layout.as_str(),
                pv.theme.as_str(),
                pv.hl,
                pv.blur,
                pv.grey,
                pv.pos.to_bits(),
                pv.avatar.as_ref().map(|a| a.len()),
                (s * 1000.0) as u32,
                stamp(&doc.id),
                compare.iter().map(|d| (d.id.clone(), stamp(&d.id), d.pv.title.clone())).collect::<Vec<_>>(),
            ));
            if self.prev.frame.is_none() || self.prev.key != key {
                let me_thumb = self.frame_pixmap(&doc.id);
                let avatar = match &pv.avatar {
                    Some(u) => {
                        let h = hash_of(u);
                        if self.prev.avatar.as_ref().map(|a| a.0) != Some(h) {
                            self.prev.avatar = Some((h, avatar_from(env, u)));
                        }
                        self.prev.avatar.as_ref().and_then(|a| a.1.clone())
                    }
                    None => None,
                };
                let samples_h = self.prev.samples_h.get_or_insert_with(|| ymock::samples(false)).clone();
                let me = me_card(pv, me_thumb, avatar);
                let n = spot_count(&pv.layout);
                let mut extras: Vec<Card> = vec![];
                for d in &compare {
                    let mut c = me_card(&d.pv, self.frame_pixmap(&d.id), None);
                    c.me = false;
                    extras.push(c);
                }
                let pos = (pv.pos.round().max(1.0) as usize - 1).min(n.saturating_sub(1));
                let build = |samples: &[Card], count: usize| -> Vec<Card> {
                    let mut l: Vec<Card> = samples.iter().take(count.saturating_sub(1 + extras.len())).cloned().collect();
                    let at = pos.min(l.len());
                    let mut mine = vec![me.clone()];
                    mine.extend(extras.iter().cloned());
                    for (k, c) in mine.into_iter().enumerate() {
                        l.insert((at + k).min(l.len()), c);
                    }
                    l
                };
                let (list, wide) = if vertical {
                    let sv = self.prev.samples_v.get_or_insert_with(|| ymock::samples(true)).clone();
                    (build(&sv, n), samples_h)
                } else {
                    let mut l = build(&samples_h, n);
                    if pv.layout == "search" {
                        for c in l.iter_mut().filter(|c| !c.me) {
                            c.desc = "A made-up sample video, so you can judge your own thumbnail and title against its neighbours.".into();
                        }
                    }
                    (l, vec![])
                };
                let o = Opts { layout: pv.layout.clone(), dark: pv.theme != "light", hl: pv.hl, blur: pv.blur, grey: pv.grey, title: pv.title.clone() };
                if let Some(pm) = ymock::render(&list, &me, &wide, &o, s) {
                    self.prev.size = vec2(pm.width() as f32 / ppp, pm.height() as f32 / ppp);
                    self.prev.frame = Some(Arc::new(Frame::from_pixmap(&pm, [0, 0, 0])));
                }
                self.prev.key = key;
            }
            let inner = full.shrink2(vec2(16.0, 8.0));
            let mut sub = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut sub, |ui| {
                if let Some(f) = &self.prev.frame {
                    let (rect, _) = ui.allocate_exact_size(self.prev.size, Sense::hover());
                    gfx::show_clipped(ui, rect, ui.clip_rect(), f);
                } else {
                    ui.label(RichText::new("Drawing the page…").color(INK));
                }
                ui.add_space(12.0);
            });
        });
    }
}
