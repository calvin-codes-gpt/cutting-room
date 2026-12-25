//! The form pieces every inspector uses (the old F.sec / F.row / F.num / F.col / F.chk / F.sel),
//! and the button styles. Each edit returns a [`Change`] so screens can redraw live and commit undo
//! steps only when a drag or a typed value finishes.

use crate::theme::{self, AC, DANGER, INK, LN, MARK, MU, P2};
use egui::{Button, Color32, CornerRadius, Response, RichText, Sense, Stroke, Ui, Vec2, Widget};

/// What a form edit did this frame.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Change {
    /// The value changed (redraw now).
    pub live: bool,
    /// The edit is finished (save an undo step).
    pub commit: bool,
}
impl Change {
    pub fn any(&self) -> bool {
        self.live || self.commit
    }
    pub fn merge(&mut self, o: Change) {
        self.live |= o.live;
        self.commit |= o.commit;
    }
    fn from(r: &Response) -> Change {
        Change { live: r.changed(), commit: (r.changed() && !r.dragged() && !r.has_focus()) || r.drag_stopped() || r.lost_focus() }
    }
}
impl std::ops::BitOrAssign for Change {
    fn bitor_assign(&mut self, o: Change) {
        self.merge(o);
    }
}
impl std::ops::BitOr for Change {
    type Output = Change;
    fn bitor(mut self, o: Change) -> Change {
        self.merge(o);
        self
    }
}

/// A red button for actions that make files.
pub fn primary(ui: &mut Ui, text: &str) -> Response {
    ui.add(Button::new(RichText::new(text).color(Color32::WHITE).font(theme::semi(13.0))).fill(AC).stroke(Stroke::new(1.0_f32, AC)))
}
/// A yellow button for marking.
pub fn mark_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(Button::new(RichText::new(text).color(Color32::from_rgb(0x17, 0x15, 0x0a)).font(theme::semi(13.0))).fill(MARK).stroke(Stroke::new(1.0_f32, MARK)))
}
pub fn ghost(ui: &mut Ui, text: &str) -> Response {
    ui.add(Button::new(text).frame(false))
}
pub fn danger(ui: &mut Ui, text: &str) -> Response {
    ui.add(Button::new(RichText::new(text).color(DANGER)))
}
pub fn small(ui: &mut Ui, text: &str) -> Response {
    ui.add(Button::new(RichText::new(text).size(12.0)).min_size(Vec2::new(0.0, 24.0)).corner_radius(7))
}
pub fn small_primary(ui: &mut Ui, text: &str) -> Response {
    ui.add(Button::new(RichText::new(text).size(12.0).color(Color32::WHITE)).fill(AC).stroke(Stroke::new(1.0_f32, AC)).min_size(Vec2::new(0.0, 24.0)).corner_radius(7))
}

/// A muted hint paragraph.
pub fn hint(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(MU).size(12.0)).wrap());
}
/// A section heading with a rule above it, like .sec h3.
pub fn section(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    ui.add_space(6.0);
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0_f32, LN));
    ui.add_space(4.0);
    ui.label(RichText::new(title.to_uppercase()).color(MU).font(theme::semi(11.0)).extra_letter_spacing(0.8));
    ui.add_space(2.0);
    body(ui);
}

/// A labelled row: label in an 86 px column, the control after it.
pub fn row<R>(ui: &mut Ui, label: &str, f: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::new(86.0, 24.0), Sense::hover());
        ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(13.0), MU);
        f(ui)
    })
    .inner
}

/// A slider with a number box beside it (F.num).
pub fn num(ui: &mut Ui, label: &str, v: &mut f64, lo: f64, hi: f64, step: f64) -> Change {
    row(ui, label, |ui| num_inline(ui, v, lo, hi, step))
}
pub fn num_inline(ui: &mut Ui, v: &mut f64, lo: f64, hi: f64, step: f64) -> Change {
    let mut c = Change::default();
    let w = (ui.available_width() - 70.0).max(40.0);
    ui.spacing_mut().slider_width = w;
    // A slider rounds the value it shows to its step and calls that a change. Work on a
    // copy, so a value only changes (and only makes an undo step) when someone moves it.
    let mut t = *v;
    let s = ui.add(egui::Slider::new(&mut t, lo..=hi).step_by(step).show_value(false).trailing_fill(true));
    c |= apply(v, t, &s);
    let dec = if step >= 1.0 { 0 } else if step >= 0.1 { 1 } else { 2 };
    let mut t = *v;
    let d = ui.add(egui::DragValue::new(&mut t).range(lo..=hi).speed(step).fixed_decimals(dec).min_decimals(0));
    c |= apply(v, t, &d);
    c
}
/// Takes over the edited copy `t` when the control was really used.
fn apply(v: &mut f64, t: f64, r: &Response) -> Change {
    let used = r.dragged() || r.drag_stopped() || r.clicked() || r.is_pointer_button_down_on() || r.has_focus() || r.lost_focus();
    if !used {
        return Change::default();
    }
    if r.changed() {
        *v = t;
    }
    Change::from(r)
}
/// A plain number field with a range (for times).
pub fn number(ui: &mut Ui, label: &str, v: &mut f64, lo: f64, hi: f64, speed: f64) -> Change {
    row(ui, label, |ui| {
        let mut t = *v;
        let r = ui.add(egui::DragValue::new(&mut t).range(lo..=hi).speed(speed).fixed_decimals(2));
        apply(v, t, &r)
    })
}

pub const SWATCHES: [&str; 10] = ["#ffffff", "#000000", "#ff3b3b", "#ffd23f", "#2ee86b", "#1fa2ff", "#a259ff", "#ff7a00", "#ff4fa3", "#00e5ff"];

/// A colour well plus the swatch row (F.col). The colour is a #rrggbb string.
pub fn color(ui: &mut Ui, label: &str, hex: &mut String) -> Change {
    row(ui, label, |ui| color_inline(ui, hex))
}
pub fn color_inline(ui: &mut Ui, hex: &mut String) -> Change {
    let mut c = Change::default();
    ui.spacing_mut().item_spacing.x = 4.0;
    let mut col = theme::hex(hex);
    let r = ui.color_edit_button_srgba(&mut col);
    if r.changed() {
        *hex = theme::to_hex(col);
        c.live = true;
        c.commit = true;
    }
    // Swatches shrink to fit narrow panels instead of running off the edge.
    let n = SWATCHES.len() as f32;
    ui.spacing_mut().item_spacing.x = if ui.available_width() < 170.0 { 3.0 } else { 4.0 };
    let d = ((ui.available_width() - 4.0) / n - ui.spacing().item_spacing.x).clamp(9.0, 18.0);
    let rad = d / 2.0 - 1.0;
    for s in SWATCHES {
        let sc = theme::hex(s);
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(d), Sense::click());
        let on = hex.eq_ignore_ascii_case(s);
        ui.painter().circle_filled(rect.center(), rad, sc);
        ui.painter().circle_stroke(rect.center(), rad + 0.5, Stroke::new(if on { 2.0_f32 } else { 1.0 }, if on { MARK } else { Color32::from_black_alpha(120) }));
        if resp.on_hover_text(s).clicked() {
            *hex = s.to_string();
            c.live = true;
            c.commit = true;
        }
    }
    c
}

pub fn check(ui: &mut Ui, v: &mut bool, label: &str) -> Change {
    let r = ui.checkbox(v, label);
    Change { live: r.changed(), commit: r.changed() }
}

/// A drop-down of (value, label) pairs.
pub fn select(ui: &mut Ui, id: impl std::hash::Hash, v: &mut String, opts: &[(&str, &str)]) -> Change {
    let cur = opts.iter().find(|(k, _)| *k == v.as_str()).map(|(_, l)| l.to_string()).unwrap_or_else(|| v.clone());
    let mut c = Change::default();
    egui::ComboBox::from_id_salt(id).selected_text(cur).width(ui.available_width().min(220.0)).show_ui(ui, |ui| {
        for (k, l) in opts {
            if ui.selectable_label(v == k, *l).clicked() && v != k {
                *v = k.to_string();
                c.live = true;
                c.commit = true;
            }
        }
    });
    c
}

/// A thin progress bar (.bar).
pub fn bar(ui: &mut Ui, frac: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::same(5), theme::P3);
    let mut f = r;
    f.set_width(r.width() * frac.clamp(0.0, 1.0));
    ui.painter().rect_filled(f, CornerRadius::same(5), AC);
}

/// A small coloured pill (verdicts, tags).
pub fn pill(ui: &mut Ui, text: &str, fg: Color32) -> Response {
    egui::Frame::new().fill(fg.linear_multiply(0.18)).corner_radius(255).inner_margin(egui::Margin::symmetric(8, 2)).show(ui, |ui| ui.label(RichText::new(text).color(fg).size(11.5))).response
}

/// A chip that can be on or off (tags, filters).
pub fn chip(ui: &mut Ui, text: &str, on: bool) -> Response {
    let b = Button::new(RichText::new(text).size(12.5).color(if on { Color32::from_rgb(0x17, 0x15, 0x0a) } else { INK }))
        .fill(if on { MARK } else { Color32::TRANSPARENT })
        .stroke(Stroke::new(1.0_f32, if on { MARK } else { LN }))
        .corner_radius(255)
        .min_size(Vec2::new(0.0, 26.0));
    b.ui(ui)
}

/// A panel card (.panel).
pub fn card<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new().fill(theme::P).stroke(Stroke::new(1.0_f32, LN)).corner_radius(14).inner_margin(egui::Margin::same(16)).show(ui, f).inner
}
/// Where the button went down for the drag or click on `r`. egui reports a drag only after
/// the pointer has moved a few points, which is already off a thin handle.
pub fn pressed_at(r: &Response) -> Option<egui::Pos2> {
    r.ctx.input(|i| i.pointer.press_origin()).filter(|_| r.drag_started()).or(r.interact_pointer_pos())
}
/// Whether a dialog is open, so the screen behind it must ignore the keyboard.
pub fn dialog_open(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.top_modal_layer().is_some())
}
/// A centred dialog over a dimmed backdrop that blocks the screen behind it.
/// Esc, a click on the backdrop or the × set `open` to false.
pub fn dialog<R>(ctx: &egui::Context, title: &str, width: f32, open: &mut bool, body: impl FnOnce(&mut Ui) -> R) -> R {
    let mut x = false;
    let r = egui::Modal::new(egui::Id::new(("dialog", title)))
        .backdrop_color(Color32::from_black_alpha(150))
        .frame(egui::Frame::new().fill(theme::P).stroke(Stroke::new(1.0_f32, LN)).corner_radius(14).inner_margin(egui::Margin::same(18)))
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).font(theme::bold(17.0)).color(theme::INK));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ghost(ui, "×").on_hover_text("Close (Esc)").clicked() {
                        x = true;
                    }
                });
            });
            ui.add_space(6.0);
            body(ui)
        });
    if x || r.should_close() {
        *open = false;
    }
    r.inner
}
/// A list row that holds pictures: its background goes under them.
pub fn list_row_pic<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    let slot = crate::gfx::reserve_fill();
    let r = egui::Frame::new().stroke(Stroke::new(1.0_f32, LN)).corner_radius(10).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| ui.horizontal(f).inner);
    crate::gfx::fill_slot(ui, slot, r.response.rect, P2, 10.0);
    r.inner
}
/// A list row (.exrow).
pub fn list_row<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new().fill(P2).stroke(Stroke::new(1.0_f32, LN)).corner_radius(10).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| ui.horizontal(f).inner).inner
}

/// Keyboard key label, like <kbd>.
pub fn kbd(ui: &mut Ui, k: &str) {
    egui::Frame::new().fill(theme::FIELD).stroke(Stroke::new(1.0_f32, LN)).corner_radius(4).inner_margin(egui::Margin::symmetric(4, 0)).show(ui, |ui| ui.label(RichText::new(k).size(10.5).color(MU)));
}

/// The clapper mark.
pub fn logo(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(r.shrink(2.0), 4, crate::theme::AC);
    let y = r.top() + 8.0;
    p.hline(r.left() + 2.0..=r.right() - 2.0, y, egui::Stroke::new(2.0_f32, crate::theme::BG));
    for i in 0..3 {
        let x = r.left() + 6.0 + i as f32 * 5.0;
        p.line_segment([egui::pos2(x, r.top() + 2.0), egui::pos2(x + 3.0, y)], egui::Stroke::new(1.5_f32, crate::theme::BG));
    }
}
