//! Select, move, resize and turn on the canvas: the geometry (all in document pixels).

use crate::render::size_text;
use cr_core::thumb::Layer;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Move,
    Rot,
    /// A corner: 0 top-left, 1 top-right, 2 bottom-right, 3 bottom-left.
    Scale(usize),
}

#[derive(Debug, Clone)]
pub struct Drag {
    pub mode: Mode,
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub rot: f64,
    pub size: f64,
    pub p: (f64, f64),
}
impl Drag {
    pub fn new(mode: Mode, l: &Layer, p: (f64, f64)) -> Drag {
        Drag { mode, id: l.id.clone(), x: l.x, y: l.y, w: l.w, h: l.h, rot: l.rot, size: l.size, p }
    }
}

/// The four corner handles and the turn handle, in document pixels.
pub fn handles(l: &Layer, k: f64) -> Vec<(Mode, f64, f64)> {
    let a = l.rot.to_radians();
    let (c, s) = (a.cos(), a.sin());
    let pt = |lx: f64, ly: f64| (l.x + lx * c - ly * s, l.y + lx * s + ly * c);
    let mut v: Vec<(Mode, f64, f64)> = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .iter()
        .enumerate()
        .map(|(i, (u, w))| {
            let p = pt(u * l.w / 2.0, w * l.h / 2.0);
            (Mode::Scale(i), p.0, p.1)
        })
        .collect();
    let p = pt(0.0, -l.h / 2.0 - 34.0 * k);
    v.push((Mode::Rot, p.0, p.1));
    v
}

/// The top layer under a point (hidden and locked layers are skipped), with 6 px of slack.
pub fn hit_test(layers: &[Layer], p: (f64, f64)) -> Option<usize> {
    (0..layers.len()).rev().find(|&i| {
        let l = &layers[i];
        if l.hidden || l.locked {
            return false;
        }
        let a = -l.rot.to_radians();
        let (dx, dy) = (p.0 - l.x, p.1 - l.y);
        let (lx, ly) = (dx * a.cos() - dy * a.sin(), dx * a.sin() + dy * a.cos());
        lx.abs() <= l.w / 2.0 + 6.0 && ly.abs() <= l.h / 2.0 + 6.0
    })
}

fn norm(a: f64) -> f64 {
    let a = (a + 180.0).rem_euclid(360.0) - 180.0;
    (a * 10.0).round() / 10.0
}

/// Applies a drag to the layer. Returns which centre guides are showing (across, down).
pub fn drag_to(l: &mut Layer, d: &Drag, p: (f64, f64), shift: bool, snap: bool, k: f64, cw: f64, ch: f64) -> (bool, bool) {
    let mut guides = (false, false);
    match d.mode {
        Mode::Move => {
            l.x = d.x + p.0 - d.p.0;
            l.y = d.y + p.1 - d.p.1;
            if snap {
                let t = 8.0 * k;
                if (l.x - cw / 2.0).abs() < t {
                    l.x = cw / 2.0;
                    guides.0 = true;
                }
                if (l.y - ch / 2.0).abs() < t {
                    l.y = ch / 2.0;
                    guides.1 = true;
                }
            }
        }
        Mode::Rot => {
            let mut a = norm((p.1 - l.y).atan2(p.0 - l.x).to_degrees() + 90.0);
            let r = (a / 15.0).round() * 15.0;
            if shift || (a - r).abs() < 3.0 {
                a = r;
            }
            l.rot = a;
        }
        Mode::Scale(i) => {
            let a = d.rot.to_radians();
            let (c, s) = (a.cos(), a.sin());
            let sx = [-1.0, 1.0, 1.0, -1.0][i];
            let sy = [-1.0, -1.0, 1.0, 1.0][i];
            let ox = d.x - sx * d.w / 2.0 * c + sy * d.h / 2.0 * s;
            let oy = d.y - sx * d.w / 2.0 * s - sy * d.h / 2.0 * c;
            let (dx, dy) = (p.0 - ox, p.1 - oy);
            let (lx, ly) = (dx * c + dy * s, -dx * s + dy * c);
            let (mut nw, mut nh) = ((lx * sx).max(12.0), (ly * sy).max(12.0));
            let lock = l.is_text() || (l.is_image() != shift);
            if lock {
                let f = (nw / d.w).max(nh / d.h);
                nw = d.w * f;
                nh = d.h * f;
            }
            if l.is_text() {
                l.size = (d.size * nw / d.w).round().max(8.0);
                size_text(l);
                nw = l.w;
                nh = l.h;
            } else {
                l.w = nw.round();
                l.h = nh.round();
            }
            l.x = ox + sx * nw / 2.0 * c - sy * nh / 2.0 * s;
            l.y = oy + sx * nw / 2.0 * s + sy * nh / 2.0 * c;
        }
    }
    guides
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moves_and_snaps() {
        let mut l = Layer::new("rect", 1280.0, 720.0);
        l.x = 600.0;
        l.y = 100.0;
        let d = Drag::new(Mode::Move, &l, (0.0, 0.0));
        let g = drag_to(&mut l, &d, (36.0, 10.0), false, true, 1.0, 1280.0, 720.0);
        assert_eq!((l.x, l.y, g), (640.0, 110.0, (true, false)));
    }
    #[test]
    fn scales_from_the_opposite_corner() {
        let mut l = Layer::new("rect", 1280.0, 720.0);
        l.x = 200.0;
        l.y = 200.0;
        l.w = 100.0;
        l.h = 100.0;
        let d = Drag::new(Mode::Scale(2), &l, (250.0, 250.0));
        drag_to(&mut l, &d, (350.0, 300.0), false, false, 1.0, 1280.0, 720.0);
        assert_eq!((l.w, l.h, l.x, l.y), (200.0, 150.0, 250.0, 225.0));
        assert_eq!(hit_test(&[l.clone()], (250.0, 225.0)), Some(0));
    }
}
