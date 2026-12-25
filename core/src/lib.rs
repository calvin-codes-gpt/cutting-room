//! Cutting Room's engine, shared by the native screens and the tests: projects and settings,
//! FFmpeg probing and renders, Colab packs, and text drawing. Nothing here knows about windows.

pub mod colab;
pub mod ffmpeg;
pub mod job;
pub mod project;
pub mod review;
pub mod settings;
pub mod text;
pub mod thumb;
pub mod util;
