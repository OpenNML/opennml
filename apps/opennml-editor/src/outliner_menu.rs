//! The context menu of an outliner row (right-click): delete, duplicate, camera here, hide and show, each acting on
//! the selection. A right-click on a row outside the selection selects it first.

use opennml_document::ObjectId;

use crate::editor::{Action, Editor};
use crate::hiding::ids as hiding;
use crate::texts::{self, Texts};

/// Texts of the context menu besides those of hiding ([`crate::hiding::ids`], same range 99 700-99 729).
pub mod ids {
    pub const CAMERA_HERE: i32 = 99_702;
}

/// An entry of the context menu of an outliner row; each acts on the selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowAction {
    Delete,
    Duplicate,
    /// The camera moves to the middle of the selection.
    CameraHere,
    Hide,
    Show,
}

impl Editor {
    /// A right-click on the row of object `id`: a row outside the selection becomes the selection, so the context
    /// menu acts on it; on a selected row the selection stays.
    pub fn outliner_secondary_click(&mut self, id: ObjectId) {
        if !self.selection.contains(&id) {
            self.outliner_click(id, egui::Modifiers::NONE);
        }
    }

    /// The entries the context menu offers for the selection: delete and camera here, duplicate with an object that
    /// is not a start position, hide with a shown object, show with a hidden one.
    pub fn row_actions(&self) -> Vec<RowAction> {
        let Some(level) = &self.level else {
            return Vec::new();
        };
        let objects: Vec<ObjectId> = self
            .selection
            .iter()
            .copied()
            .filter(|&id| level.object(id).is_some())
            .collect();
        if objects.is_empty() {
            return Vec::new();
        }
        let hidden = |id: &ObjectId| self.hidden.contains(id);
        [
            (RowAction::Delete, true),
            (
                RowAction::Duplicate,
                !self.duplicable_selection().is_empty(),
            ),
            (RowAction::CameraHere, true),
            (RowAction::Hide, !objects.iter().all(hidden)),
            (RowAction::Show, objects.iter().any(hidden)),
        ]
        .into_iter()
        .filter_map(|(action, offered)| offered.then_some(action))
        .collect()
    }

    /// Carries out an entry of the context menu on the selection.
    pub fn outliner_menu(&mut self, action: RowAction) -> Vec<Action> {
        let selection: Vec<ObjectId> = self.selection.iter().copied().collect();
        match action {
            RowAction::Delete => self.delete_selection(),
            RowAction::Duplicate => self.duplicate_selection(),
            RowAction::CameraHere => self.look_at_selection(),
            RowAction::Hide => self.hide(selection),
            RowAction::Show => self.show(selection),
        }
    }

    /// The camera moves to the middle of the selected objects (none without a selection).
    fn look_at_selection(&self) -> Vec<Action> {
        let middle = self
            .level
            .as_ref()
            .and_then(|level| level.middle(self.selection.iter().copied()));
        middle.map_or_else(Vec::new, |m| vec![Action::LookAt([m.x, m.z])])
    }
}

/// The entries of the context menu of a row into `ui`; those not `offered` for the selection are disabled. Returns
/// the chosen one.
pub fn row_menu(ui: &mut egui::Ui, t: Texts, offered: &[RowAction]) -> Option<RowAction> {
    let mut chosen = None;
    for (action, text, keys) in [
        (RowAction::Delete, t.get(texts::DELETE), "Del"),
        (RowAction::Duplicate, t.get(texts::DUPLICATE), "Ctrl+D"),
        (RowAction::CameraHere, t.get(ids::CAMERA_HERE), ""),
        (RowAction::Hide, t.get(hiding::HIDE), ""),
        (RowAction::Show, t.get(hiding::SHOW), ""),
    ] {
        let button = egui::Button::new(text).shortcut_text(keys);
        if ui.add_enabled(offered.contains(&action), button).clicked() {
            chosen = Some(action);
            ui.close();
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use opennml_document::ObjectId;
    use opennml_rda::GameVersion;

    use super::RowAction;
    use crate::editor::{Action, Editor};
    use crate::outliner::Line;
    use crate::testkit::river;
    use crate::texts::Texts;

    /// The objects of the rows of the editor's outline, in order.
    fn rows(editor: &Editor) -> Vec<ObjectId> {
        editor
            .outline()
            .unwrap()
            .lines
            .iter()
            .filter_map(|line| match line {
                Line::Object(row) => Some(row.id),
                Line::Group(_) => None,
            })
            .collect()
    }

    #[test]
    fn a_right_click_selects_the_row_and_its_menu_acts_on_the_selection() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        editor.outliner.grouping = crate::outliner::Grouping::None;
        let ids: Vec<ObjectId> = rows(&editor);
        // Not a start position: the first objects of the river level are trees.
        let level = editor.level.as_ref().unwrap();
        let ids: Vec<ObjectId> = ids
            .into_iter()
            .filter(|&id| level.object(id).unwrap().guid != opennml_document::START_POSITION_GUID)
            .take(3)
            .collect();
        // A right-click on a row outside the selection selects it.
        editor.selection = BTreeSet::from([ids[0], ids[1]]);
        editor.outliner_secondary_click(ids[2]);
        assert_eq!(editor.selection, BTreeSet::from([ids[2]]));
        // On a selected row it keeps the selection.
        editor.selection = BTreeSet::from([ids[0], ids[1]]);
        editor.outliner_secondary_click(ids[1]);
        assert_eq!(editor.selection, BTreeSet::from([ids[0], ids[1]]));
        // Camera here: to the middle of the selection.
        let level = editor.level.as_ref().unwrap();
        let [a, b] = [ids[0], ids[1]].map(|id| level.object(id).unwrap().position);
        let middle = [(a[0] + b[0]) / 2.0, (a[2] + b[2]) / 2.0];
        assert_eq!(
            editor.outliner_menu(RowAction::CameraHere),
            [Action::LookAt(middle)]
        );
        // Hide and show the selection.
        assert_eq!(
            editor.outliner_menu(RowAction::Hide),
            [Action::ObjectsChanged]
        );
        assert_eq!(editor.hidden, BTreeSet::from([ids[0], ids[1]]));
        assert!(editor.selection.is_empty());
        editor.outliner_secondary_click(ids[0]);
        assert_eq!(
            editor.outliner_menu(RowAction::Show),
            [Action::ObjectsChanged]
        );
        assert_eq!(editor.hidden, BTreeSet::from([ids[1]]));
        // Duplicate: the copies are selected.
        let before = editor.level.as_ref().unwrap().objects().len();
        editor.selection = BTreeSet::from([ids[0], ids[2]]);
        assert_eq!(
            editor.outliner_menu(RowAction::Duplicate),
            [Action::ObjectsChanged]
        );
        assert_eq!(editor.level.as_ref().unwrap().objects().len(), before + 2);
        let copies = editor.selection.clone();
        assert!(copies.iter().all(|id| !ids.contains(id)));
        // Delete: the selection is gone, one step.
        assert_eq!(
            editor.outliner_menu(RowAction::Delete),
            [Action::ObjectsChanged]
        );
        assert_eq!(editor.level.as_ref().unwrap().objects().len(), before);
        assert!(
            copies
                .iter()
                .all(|&id| editor.level.as_ref().unwrap().object(id).is_none())
        );
        // What the menu offers for a selection: hide only with a shown object, show only with a hidden one.
        editor.selection = BTreeSet::from([ids[0]]);
        assert_eq!(
            editor.row_actions(),
            [
                RowAction::Delete,
                RowAction::Duplicate,
                RowAction::CameraHere,
                RowAction::Hide
            ]
        );
        editor.selection = BTreeSet::from([ids[0], ids[1]]);
        assert_eq!(
            editor.row_actions(),
            [
                RowAction::Delete,
                RowAction::Duplicate,
                RowAction::CameraHere,
                RowAction::Hide,
                RowAction::Show
            ]
        );
    }

    #[test]
    fn the_menu_texts_exist_in_both_languages() {
        let german = Texts {
            version: GameVersion::German,
        };
        assert_eq!(german.get(super::ids::CAMERA_HERE), "Kamera hierhin");
    }
}
