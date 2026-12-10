//! Helpers of the tests of the editor state (without window and GPU): an editor on the original installation, the
//! river level and one egui pass of the surface.

use std::path::Path;

use opennml_document::Origin;
use opennml_rda::{GameVersion, Vfs};

use crate::editor::{Action, Editor};
use crate::texts::Texts;

/// A level of the original installation with two players and some 800 objects.
pub const RIVER: &str = "data/levels/multiplayer/[2players]-tintebariver.lvl";

/// An editor on the original installation (English texts) with a user levels folder in `dir`, without a level;
/// `None` without the corpus.
pub fn editor(dir: &Path) -> Option<Editor> {
    let game = opennml_rda::testutil::corpus_game_dir()?;
    let mut vfs = Vfs::open_game_dir(&game).unwrap();
    vfs.mount_user_levels(dir.join("levels"));
    let texts = Texts {
        version: GameVersion::English,
    };
    Some(Editor::new(
        vfs,
        texts,
        &crate::view::view_options(0).language_tag,
    ))
}

/// [`editor`] with the river level ([`RIVER`]) open.
pub fn river(dir: &Path) -> Option<Editor> {
    let mut editor = editor(dir)?;
    editor.open(&Origin::Original(RIVER.into())).unwrap();
    Some(editor)
}

/// One pass of the surface of `editor` in `ctx` (1600x1000 points) with `events` as input.
pub fn pass(ctx: &egui::Context, editor: &mut Editor, events: Vec<egui::Event>) -> Vec<Action> {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1600.0, 1000.0),
        )),
        events,
        ..Default::default()
    };
    let mut actions = Vec::new();
    let mut output = ctx.run_ui(input, |ui| actions.extend(editor.ui(ui)));
    // No renderer takes the font textures.
    output.textures_delta.clear();
    actions
}

/// A key pressed with `modifiers`.
pub fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}
