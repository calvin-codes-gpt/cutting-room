//! A dark editing bench. Red is for actions that make files (render, export);
//! china-marker yellow is for what you have selected or marked. Same palette as the old stylesheet.

use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(0x0c, 0x0d, 0x0f);
pub const P: Color32 = Color32::from_rgb(0x15, 0x17, 0x1a);
pub const P2: Color32 = Color32::from_rgb(0x1d, 0x20, 0x24);
pub const P3: Color32 = Color32::from_rgb(0x25, 0x29, 0x32);
pub const FIELD: Color32 = Color32::from_rgb(0x0e, 0x10, 0x12);
pub const LN: Color32 = Color32::from_rgb(0x2a, 0x2e, 0x33);
pub const LN2: Color32 = Color32::from_rgb(0x3a, 0x3f, 0x47);
pub const INK: Color32 = Color32::from_rgb(0xee, 0xf0, 0xf2);
pub const MU: Color32 = Color32::from_rgb(0x9a, 0xa1, 0xa9);
pub const DIM: Color32 = Color32::from_rgb(0x6b, 0x72, 0x7b);
pub const AC: Color32 = Color32::from_rgb(0xff, 0x3b, 0x3b);
pub const MARK: Color32 = Color32::from_rgb(0xf2, 0xc2, 0x30);
pub const FIX: Color32 = Color32::from_rgb(0xff, 0x64, 0x55);
pub const THINK: Color32 = Color32::from_rgb(0x74, 0xb6, 0xff);
pub const KEEP: Color32 = Color32::from_rgb(0x62, 0xd3, 0x91);
pub const CLIP: Color32 = Color32::from_rgb(0x2f, 0x5f, 0x9e);
pub const TEXT: Color32 = Color32::from_rgb(0x8a, 0x4f, 0xd8);
pub const MUSIC: Color32 = Color32::from_rgb(0x1f, 0x8f, 0x6a);
pub const DANGER: Color32 = Color32::from_rgb(0xff, 0x8a, 0x80);
pub const OK: Color32 = Color32::from_rgb(0x7d, 0xdc, 0x8f);
pub const VIEWER: Color32 = Color32::from_rgb(0x08, 0x09, 0x0a);

/// The colour behind everything, as softbuffer's 0RGB.
pub const BG_U32: u32 = 0x000c_0d0f;

pub fn verdict_color(v: &str) -> Color32 {
    match v {
        "fix" => FIX,
        "think" => THINK,
        "keep" => KEEP,
        _ => MU,
    }
}

pub fn install(ctx: &egui::Context) {
    let mut f = FontDefinitions::default();
    let add = |f: &mut FontDefinitions, name: &str, data: &'static [u8]| {
        f.font_data.insert(name.into(), Arc::new(FontData::from_static(data)));
    };
    add(&mut f, "inter", cr_core::text::INTER_400);
    add(&mut f, "inter-semi", cr_core::text::INTER_600);
    add(&mut f, "inter-bold", cr_core::text::INTER_700);
    add(&mut f, "mono", cr_core::text::MONO_400);
    // Inter first; egui's own fonts stay behind it for symbols Inter lacks.
    f.families.entry(FontFamily::Proportional).or_default().insert(0, "inter".into());
    f.families.entry(FontFamily::Monospace).or_default().insert(0, "mono".into());
    // Symbols (arrows, ▶, ⚙, ♪…) come from egui's fallback fonts in every family.
    // Arrows (← → ↵) are only in egui's monospace font, so it goes last.
    let mut fallback: Vec<String> = f.families[&FontFamily::Proportional].iter().filter(|n| !n.starts_with("inter")).cloned().collect();
    fallback.push("Hack".into());
    f.families.entry(FontFamily::Proportional).or_default().push("Hack".into());
    let with_fallback = |first: &str| [first.to_string(), "inter".to_string()].into_iter().chain(fallback.iter().cloned()).collect::<Vec<_>>();
    f.families.insert(FontFamily::Name("semi".into()), with_fallback("inter-semi"));
    f.families.insert(FontFamily::Name("bold".into()), with_fallback("inter-bold"));
    let mono = f.families.entry(FontFamily::Monospace).or_default();
    for n in &fallback {
        if !mono.contains(n) {
            mono.push(n.clone());
        }
    }
    ctx.set_fonts(f);

    ctx.global_style_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(11.5)),
            (TextStyle::Body, FontId::proportional(13.5)),
            (TextStyle::Button, FontId::proportional(13.0)),
            (TextStyle::Heading, FontId::new(17.0, FontFamily::Name("bold".into()))),
            (TextStyle::Monospace, FontId::monospace(12.5)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.interact_size.y = 28.0;
        s.spacing.slider_width = 130.0;
        s.spacing.combo_width = 160.0;
        s.spacing.scroll.bar_width = 8.0;
        s.interaction.tooltip_delay = 0.4;
        let v = &mut s.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = P;
        v.window_fill = P;
        v.extreme_bg_color = FIELD;
        v.faint_bg_color = P2;
        v.code_bg_color = FIELD;
        v.window_stroke = Stroke::new(1.0_f32, LN);
        v.window_corner_radius = 14.into();
        v.menu_corner_radius = 10.into();
        v.selection.bg_fill = MARK.linear_multiply(0.35);
        v.selection.stroke = Stroke::new(1.0_f32, MARK);
        v.hyperlink_color = MARK;
        v.override_text_color = Some(INK);
        v.text_cursor.stroke = Stroke::new(2.0_f32, MARK);
        v.slider_trailing_fill = true;
        let w = &mut v.widgets;
        for (st, fill, line) in [(&mut w.inactive, P2, LN), (&mut w.hovered, P2, Color32::from_rgb(0x4a, 0x50, 0x58)), (&mut w.active, P3, MARK), (&mut w.open, P3, LN2)] {
            st.bg_fill = fill;
            st.weak_bg_fill = fill;
            st.bg_stroke = Stroke::new(1.0_f32, line);
            st.corner_radius = 8.into();
            st.fg_stroke = Stroke::new(1.5_f32, INK);
            st.expansion = 0.0;
        }
        w.noninteractive.bg_stroke = Stroke::new(1.0_f32, LN);
        w.noninteractive.fg_stroke = Stroke::new(1.0_f32, MU);
        w.noninteractive.corner_radius = 8.into();
        w.noninteractive.bg_fill = P;
        w.noninteractive.weak_bg_fill = P;
    });
}

pub fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}
pub fn hex(c: &str) -> Color32 {
    let (r, g, b) = cr_core::util::parse_hex(c);
    Color32::from_rgb(r, g, b)
}
pub fn to_hex(c: Color32) -> String {
    cr_core::util::to_hex(c.r(), c.g(), c.b())
}
