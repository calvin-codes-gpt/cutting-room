//! What the screens share: the theme, form widgets, the picture blitter, playback (video and sound),
//! and the studio state (project, settings, events).
#![allow(clippy::too_many_arguments)]

pub mod audio;
pub mod gfx;
pub mod state;
pub mod theme;
pub mod video;
pub mod widgets;

pub use cr_core;
pub use egui;
