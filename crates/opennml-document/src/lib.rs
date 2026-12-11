//! Editor document: one opened level as the editor works on it, without graphics (no `wgpu`, `winit` or `egui`).
//!
//! A [`Document`] is opened from the installation ([`Origin::Original`], the path of a shipped `.lvl`) or from the
//! user levels folder ([`Origin::Own`], the base name of an own level). It holds the files of the level in their
//! lossless file models and gives them back as a [file set](Document::file_set): name and bytes per file, written by
//! the same writers as when saving. An unchanged level yields the bytes it was read from.
//!
//! The files of a level: `.lvl`, `.wld`, `.hlm` and `.tlm` with a common base name, optionally the loading screen
//! `.ldg` and the level script `.abl`, plus the dialog scripts the level script starts (action 39,
//! `<folder>/<name>.abl`).

pub mod brush;
pub mod catalog;
pub mod check;
pub mod command;
mod document;
pub mod name;
pub mod new_level;
pub mod owner;
pub mod palette;
pub mod terrain_query;
mod test_play;
pub mod user_levels;

pub use catalog::ObjectProperty;
pub use check::{Finding, FindingKind, KindGroup, Severity, TypeGroup};
pub use command::{
    Command, CommandError, MoveObject, ObjectId, ObjectInfo, RotateObject, WaterValues,
};
pub use command::{LevelDefaults, NATIONS, Resource, Resources, START_POSITION_GUID, Season};
pub use document::{Document, NEW_LEVEL_NAME, NamedFile, Origin, PlayerInfo, SaveError};
pub use owner::NEUTRAL;
pub use palette::{EntryKind, Palette, PaletteEntry};
pub use test_play::{TestPlay, TestPlayError, TestPlayKind};
