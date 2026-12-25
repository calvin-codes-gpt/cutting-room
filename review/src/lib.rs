//! The Review tab: the grease pencil. Mark a moment or a section, draw on the frame, write the note,
//! and package the notes with their marked-up frames.

mod export;
mod notes;
mod player;
mod raster;
mod screen;

pub use export::{export_review, export_review_with, ExportedReview};
pub use notes::{note_count, notes_json, notes_md};
pub use screen::ReviewScreen;
