//! Hiding objects in the map view: pure view state of the editor ([`Editor::hidden`]). A hidden object is neither
//! drawn nor hit on the map (the map view gets the scene without it, [`map_scene`]); the file set stays untouched and
//! a test play shows every object. Deleted objects leave the set, so undo brings them back visible.

use std::collections::BTreeSet;

use anyhow::Result;
use opennml_document::{Document, ObjectId};
use opennml_rda::Vfs;
use opennml_world::level::LevelScene;

use crate::editor::{Action, Editor};
use crate::texts::{self, Texts};

/// Texts of hiding and the context menu of the outliner (own texts of the editor, `crates/opennml-ui/texts/*.txt`):
/// 99 700-99 729.
pub mod ids {
    pub const HIDE: i32 = 99_700;
    pub const SHOW: i32 = 99_701;
    pub const CAMERA_HERE: i32 = 99_702;
    /// Tooltip of the eye of a row.
    pub const EYE_HINT: i32 = 99_703;
    /// Tooltip of the eye of a group.
    pub const GROUP_EYE_HINT: i32 = 99_704;
    /// `%d`: hidden objects.
    pub const HIDDEN_COUNT: i32 = 99_705;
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

/// The scene of `doc` for the map view ([`Document::scene`]) without the objects in `hidden`: they are neither drawn
/// nor hit, and their shadows and effects stay away too.
pub fn map_scene(vfs: &Vfs, doc: &Document, hidden: &BTreeSet<ObjectId>) -> Result<LevelScene> {
    let mut scene = doc.scene(vfs)?;
    if !hidden.is_empty() {
        scene.objects.retain(|o| {
            doc.object_id(o.index)
                .is_none_or(|id| !hidden.contains(&id))
        });
    }
    Ok(scene)
}

impl Editor {
    /// The scene of the open document for the map view, without the hidden objects ([`map_scene`]).
    pub fn map_scene(&self) -> Result<LevelScene> {
        let doc = self
            .doc
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!(crate::query::NO_LEVEL))?;
        map_scene(&self.vfs, doc, &self.hidden)
    }

    /// Hides the objects `ids` in the map view; they leave the selection (nothing invisible is edited on the map).
    /// Unknown IDs are ignored. The map shows the objects anew if anything changed.
    pub fn hide(&mut self, ids: impl IntoIterator<Item = ObjectId>) -> Vec<Action> {
        let Some(level) = &self.level else {
            return Vec::new();
        };
        let mut changed = false;
        for id in ids.into_iter().filter(|&id| level.object(id).is_some()) {
            changed |= self.hidden.insert(id);
            self.selection.remove(&id);
        }
        if changed {
            vec![Action::ObjectsChanged]
        } else {
            Vec::new()
        }
    }

    /// Shows the hidden objects `ids` in the map view again. The map shows the objects anew if anything changed.
    pub fn show(&mut self, ids: impl IntoIterator<Item = ObjectId>) -> Vec<Action> {
        let mut changed = false;
        for id in ids {
            changed |= self.hidden.remove(&id);
        }
        if changed {
            vec![Action::ObjectsChanged]
        } else {
            Vec::new()
        }
    }

    /// The selected objects the map view can reach: the selection without the hidden objects (a hidden object can
    /// be selected in the outliner). Gizmo and dragging on the map move only these.
    pub fn map_selection(&self) -> impl Iterator<Item = ObjectId> + '_ {
        self.selection
            .iter()
            .copied()
            .filter(|id| !self.hidden.contains(id))
    }

    /// A right click on the row of object `id`: a row outside the selection becomes the selection, so the context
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
        let objects: Vec<_> = self
            .selection
            .iter()
            .filter_map(|&id| level.object(id))
            .collect();
        if objects.is_empty() {
            return Vec::new();
        }
        let duplicable = objects
            .iter()
            .any(|o| o.guid != opennml_document::START_POSITION_GUID);
        let hidden = |o: &&opennml_document::ObjectInfo| self.hidden.contains(&o.id);
        [
            (RowAction::Delete, true),
            (RowAction::Duplicate, duplicable),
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
        let Some(level) = &self.level else {
            return Vec::new();
        };
        let ground: Vec<[f32; 2]> = self
            .selection
            .iter()
            .filter_map(|&id| level.object(id))
            .map(|o| [o.position[0], o.position[2]])
            .collect();
        if ground.is_empty() {
            return Vec::new();
        }
        let n = ground.len() as f32;
        let [x, z] = ground
            .iter()
            .fold([0.0, 0.0], |[x, z], p| [x + p[0], z + p[1]]);
        vec![Action::LookAt([x / n, z / n])]
    }

    /// The eye of a row: shows object `id` if it is hidden, hides it otherwise.
    pub fn toggle_hidden(&mut self, id: ObjectId) -> Vec<Action> {
        self.toggle_all_hidden(&[id])
    }

    /// The eye of a group with the objects `ids`: shows them all if all are hidden, hides them all otherwise.
    pub fn toggle_all_hidden(&mut self, ids: &[ObjectId]) -> Vec<Action> {
        if ids.iter().all(|id| self.hidden.contains(id)) {
            self.show(ids.iter().copied())
        } else {
            self.hide(ids.iter().copied())
        }
    }
}

/// How the eye of a row or group looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eye {
    /// Shown on the map.
    Open,
    /// Some objects of the group are hidden.
    Partly,
    /// Hidden.
    Closed,
}

impl Eye {
    pub fn of_row(hidden: bool) -> Self {
        if hidden { Self::Closed } else { Self::Open }
    }

    /// The eye of a group of `count` rows, `hidden` of them hidden.
    pub fn of_group(count: usize, hidden: usize) -> Self {
        match hidden {
            0 => Self::Open,
            h if h >= count => Self::Closed,
            _ => Self::Partly,
        }
    }
}

/// The eye at the start of a row or group header, painted (no symbol font needed): open, dimmed when partly
/// hidden, struck through when hidden. `hint` shows on hover.
pub fn eye(ui: &mut egui::Ui, state: Eye, hint: String) -> egui::Response {
    let size = egui::vec2(18.0, ui.spacing().interact_size.y);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let visuals = ui.style().interact(&response);
    let color = match state {
        Eye::Open => visuals.fg_stroke.color,
        Eye::Partly | Eye::Closed => ui.visuals().weak_text_color(),
    };
    let stroke = egui::Stroke::new(1.2, color);
    let painter = ui.painter();
    let c = rect.center();
    let (w, h) = (6.5, 3.6);
    let lid = |sign: f32| -> Vec<egui::Pos2> {
        (0..=10)
            .map(|k| {
                let x = -1.0 + k as f32 / 5.0;
                egui::pos2(c.x + x * w, c.y + sign * h * (1.0 - x * x))
            })
            .collect()
    };
    painter.add(egui::Shape::line(lid(-1.0), stroke));
    painter.add(egui::Shape::line(lid(1.0), stroke));
    match state {
        Eye::Open => {
            painter.circle_filled(c, 2.0, color);
        }
        Eye::Partly => {
            painter.circle_stroke(c, 1.8, stroke);
        }
        Eye::Closed => {
            painter.line_segment(
                [c + egui::vec2(-w, h + 1.5), c + egui::vec2(w, -h - 1.5)],
                stroke,
            );
        }
    }
    response.on_hover_text(hint)
}

/// The entries of the context menu of a row into `ui`; those not `offered` for the selection are disabled. Returns
/// the chosen one.
pub fn row_menu(ui: &mut egui::Ui, t: Texts, offered: &[RowAction]) -> Option<RowAction> {
    let mut chosen = None;
    for (action, text, keys) in [
        (RowAction::Delete, t.get(texts::DELETE), "Del"),
        (RowAction::Duplicate, t.get(texts::DUPLICATE), "Ctrl+D"),
        (RowAction::CameraHere, t.get(ids::CAMERA_HERE), ""),
        (RowAction::Hide, t.get(ids::HIDE), ""),
        (RowAction::Show, t.get(ids::SHOW), ""),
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

    use opennml_document::{ObjectId, Origin};
    use opennml_rda::{GameVersion, Vfs};

    use super::RowAction;
    use crate::editor::{Action, Editor};
    use crate::outliner::{GroupKey, Line};
    use crate::texts::Texts;

    const RIVER: &str = "data/levels/multiplayer/[2players]-tintebariver.lvl";

    /// An editor with the river level open; `None` without the corpus.
    fn editor(dir: &std::path::Path) -> Option<Editor> {
        let game = opennml_rda::testutil::corpus_game_dir()?;
        let mut vfs = Vfs::open_game_dir(&game).unwrap();
        vfs.mount_user_levels(dir.join("levels"));
        let texts = Texts {
            version: GameVersion::English,
        };
        let mut editor = Editor::new(vfs, texts, &crate::view::view_options(0).language_tag);
        editor.open(&Origin::Original(RIVER.into())).unwrap();
        Some(editor)
    }

    /// The IDs of the objects the map view of `editor` shows (and can hit).
    fn on_the_map(editor: &Editor) -> BTreeSet<ObjectId> {
        let doc = editor.doc.as_ref().unwrap();
        editor
            .map_scene()
            .unwrap()
            .objects
            .iter()
            .map(|o| doc.object_id(o.index).unwrap())
            .collect()
    }

    #[test]
    fn hidden_objects_leave_the_map_but_not_the_file_set() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        let files = editor.doc.as_ref().unwrap().file_set();
        let all = on_the_map(&editor);
        let mut some = all.iter().copied().skip(100).step_by(200);
        let hidden = [some.next().unwrap(), some.next().unwrap()];
        assert_eq!(editor.hide(hidden), [Action::ObjectsChanged]);
        let shown = on_the_map(&editor);
        assert_eq!(shown.len(), all.len() - 2);
        assert!(hidden.iter().all(|id| !shown.contains(id)));
        // Pure view state: the document is the same, nothing to undo, nothing to save.
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(doc.file_set(), files);
        assert!(!doc.is_modified());
        assert!(doc.next_undo().is_none());
        // A test play loads the file set: every object is there.
        let play = doc.prepare_test_play(&editor.vfs, None).unwrap();
        let scene = opennml_world::level::load_level(&play.vfs, &play.level_path).unwrap();
        assert_eq!(scene.objects.len(), all.len());
        // Shown again, the map has every object.
        assert_eq!(editor.show(hidden), [Action::ObjectsChanged]);
        assert_eq!(on_the_map(&editor), all);
    }

    #[test]
    fn deleted_objects_leave_the_hidden_ones_and_undo_brings_them_back_visible() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        let all = on_the_map(&editor);
        let ids: Vec<ObjectId> = all.iter().copied().skip(50).step_by(100).take(3).collect();
        editor.hide(ids.iter().copied());
        // Selected through the outliner and deleted: the deleted ones leave the hidden set.
        editor.selection = BTreeSet::from([ids[0], ids[1]]);
        assert_eq!(editor.delete_selection(), [Action::ObjectsChanged]);
        assert_eq!(editor.hidden, BTreeSet::from([ids[2]]));
        // Undo brings them back, visible on the map.
        editor.undo();
        let shown = on_the_map(&editor);
        assert!(shown.contains(&ids[0]) && shown.contains(&ids[1]));
        assert!(!shown.contains(&ids[2]));
        assert_eq!(editor.hidden, BTreeSet::from([ids[2]]));
        // Another level opens with everything shown.
        editor.open(&Origin::Original(RIVER.into())).unwrap();
        assert!(editor.hidden.is_empty());
    }

    #[test]
    fn hidden_objects_leave_the_selection() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        let ids: Vec<ObjectId> = on_the_map(&editor).into_iter().take(3).collect();
        editor.selection = ids.iter().copied().collect();
        editor.hide([ids[0]]);
        assert_eq!(editor.selection, BTreeSet::from([ids[1], ids[2]]));
        // Hiding twice changes nothing more.
        assert!(editor.hide([ids[0]]).is_empty());
        assert!(editor.show([ids[1]]).is_empty());
    }

    /// A click on the eye of the group `key` of the editor's outline.
    fn group_eye(editor: &mut Editor, key: GroupKey) -> Vec<Action> {
        let rows = editor.outline().unwrap().rows_of_group(key);
        editor.toggle_all_hidden(&rows)
    }

    /// Per row of the editor's outline: its object and whether its eye is closed.
    fn eyes(editor: &Editor) -> Vec<(ObjectId, bool)> {
        editor
            .outline()
            .unwrap()
            .lines
            .iter()
            .filter_map(|line| match line {
                Line::Object(row) => Some((row.id, row.hidden)),
                Line::Group(_) => None,
            })
            .collect()
    }

    /// Per group of the editor's outline: its key, its rows and how many of them are hidden.
    fn group_eyes(editor: &Editor) -> Vec<(GroupKey<'static>, usize, usize)> {
        editor
            .outline()
            .unwrap()
            .lines
            .iter()
            .filter_map(|line| match line {
                Line::Group(g) => match g.key {
                    GroupKey::Owner(owner) => Some((GroupKey::Owner(owner), g.count, g.hidden)),
                    _ => None,
                },
                Line::Object(_) => None,
            })
            .collect()
    }

    #[test]
    fn the_eye_of_a_row_hides_and_shows_its_object() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        let id = eyes(&editor)[5].0;
        assert_eq!(editor.toggle_hidden(id), [Action::ObjectsChanged]);
        let closed: Vec<ObjectId> = eyes(&editor)
            .into_iter()
            .filter(|&(_, hidden)| hidden)
            .map(|(id, _)| id)
            .collect();
        assert_eq!(closed, [id]);
        assert!(!on_the_map(&editor).contains(&id));
        // The group of the row counts one hidden row.
        let hidden: usize = group_eyes(&editor).iter().map(|&(_, _, h)| h).sum();
        assert_eq!(hidden, 1);
        assert_eq!(editor.toggle_hidden(id), [Action::ObjectsChanged]);
        assert!(eyes(&editor).iter().all(|&(_, hidden)| !hidden));
        assert!(on_the_map(&editor).contains(&id));
    }

    #[test]
    fn the_eye_of_a_group_hides_all_its_rows_then_shows_them() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        // By owner: slot 0, slot 2 and neutral.
        let groups = group_eyes(&editor);
        let (slot_0, count, _) = groups[0];
        assert_eq!(slot_0, GroupKey::Owner(0));
        // One row of the group hidden already: the eye of the group hides the rest.
        let first = eyes(&editor)[0].0;
        editor.toggle_hidden(first);
        assert_eq!(group_eyes(&editor)[0], (slot_0, count, 1));
        assert_eq!(group_eye(&mut editor, slot_0), [Action::ObjectsChanged]);
        assert_eq!(group_eyes(&editor)[0], (slot_0, count, count));
        assert_eq!(editor.hidden.len(), count, "only the rows of the group");
        let map = on_the_map(&editor);
        assert!(editor.hidden.iter().all(|id| !map.contains(id)));
        // All hidden: the eye of the group shows them all.
        group_eye(&mut editor, slot_0);
        assert_eq!(group_eyes(&editor)[0], (slot_0, count, 0));
        assert!(editor.hidden.is_empty());
        // With a search the group holds only the rows found: only these are hidden.
        editor.outliner.search = "palme".into();
        let neutral = GroupKey::Owner(opennml_document::NEUTRAL);
        group_eye(&mut editor, neutral);
        assert_eq!(editor.hidden.len(), 41);
        editor.outliner.search.clear();
        let neutral_row = group_eyes(&editor)
            .into_iter()
            .find(|&(key, _, _)| key == neutral)
            .unwrap();
        assert_eq!(neutral_row.2, 41);
    }

    /// One pass of the surface of `editor` in `ctx` (1600x1000 points) with `events`.
    fn pass(ctx: &egui::Context, editor: &mut Editor, events: Vec<egui::Event>) -> Vec<Action> {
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
    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn delete_and_ctrl_d_work_while_the_outliner_has_the_focus() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        let tree = on_the_map(&editor).into_iter().nth(10).unwrap();
        editor.selection = BTreeSet::from([tree]);
        let ctx = egui::Context::default();
        pass(&ctx, &mut editor, Vec::new());
        // Typing in the search field of the outliner: Delete edits the text.
        let search = egui::Id::new(crate::outliner::SEARCH_FIELD);
        ctx.memory_mut(|m| m.request_focus(search));
        pass(
            &ctx,
            &mut editor,
            vec![key(egui::Key::Delete, egui::Modifiers::NONE)],
        );
        assert_eq!(editor.selection, BTreeSet::from([tree]));
        // Tab moves the focus on to the next widget of the outliner.
        pass(
            &ctx,
            &mut editor,
            vec![key(egui::Key::Tab, egui::Modifiers::NONE)],
        );
        let focused = ctx.memory(|m| m.focused());
        assert!(focused.is_some_and(|id| id != search), "{focused:?}");
        let ctrl_d = key(egui::Key::D, egui::Modifiers::COMMAND);
        assert_eq!(
            pass(&ctx, &mut editor, vec![ctrl_d]),
            [Action::ObjectsChanged]
        );
        let copy = editor.selection.clone();
        assert_eq!(copy.len(), 1);
        assert!(!copy.contains(&tree));
        let delete = key(egui::Key::Delete, egui::Modifiers::NONE);
        assert_eq!(
            pass(&ctx, &mut editor, vec![delete]),
            [Action::ObjectsChanged]
        );
        let level = editor.level.as_ref().unwrap();
        assert!(copy.iter().all(|&id| level.object(id).is_none()));
        assert!(level.object(tree).is_some());
    }

    /// Every text of hiding and the context menu exists in both languages.
    #[test]
    fn every_hiding_text_exists_in_both_languages() {
        for version in [GameVersion::German, GameVersion::English] {
            for id in super::ids::HIDE..=super::ids::HIDDEN_COUNT {
                assert!(
                    opennml_ui::own_texts::text(id, version).is_some(),
                    "{id} {version:?}"
                );
            }
        }
        let german = Texts {
            version: GameVersion::German,
        };
        assert_eq!(german.get(super::ids::CAMERA_HERE), "Kamera hierhin");
        assert_eq!(
            german.fill(super::ids::HIDDEN_COUNT, &["3"]),
            "3 ausgeblendet"
        );
    }

    #[test]
    fn the_gizmo_leaves_hidden_objects_alone() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        let ids: Vec<ObjectId> = on_the_map(&editor).into_iter().skip(10).take(2).collect();
        let [shown, hidden] = [ids[0], ids[1]];
        editor.hide([hidden]);
        // Selected in the outliner: the hidden object is selected, but the map cannot reach it.
        editor.outliner_click(hidden, egui::Modifiers::NONE);
        assert_eq!(editor.gizmo_center(), None);
        editor.outliner_click(shown, egui::Modifiers::COMMAND);
        let position = editor
            .level
            .as_ref()
            .unwrap()
            .object(shown)
            .unwrap()
            .position;
        assert_eq!(editor.gizmo_center(), Some(glam::Vec3::from(position)));
        let edit = opennml_view::gizmo::GizmoEdit::Move(glam::Vec2::new(64.0, 0.0));
        let command = editor.gizmo_command(&edit).unwrap();
        assert_eq!(command.object_ids(), [shown]);
    }

    #[test]
    fn a_right_click_selects_the_row_and_its_menu_acts_on_the_selection() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        editor.outliner.grouping = crate::outliner::Grouping::None;
        let ids: Vec<ObjectId> = eyes(&editor).iter().map(|&(id, _)| id).collect();
        // Not a start position: the first objects of the river level are trees.
        let level = editor.level.as_ref().unwrap();
        let ids: Vec<ObjectId> = ids
            .into_iter()
            .filter(|&id| level.object(id).unwrap().guid != opennml_document::START_POSITION_GUID)
            .take(3)
            .collect();
        // A right click on a row outside the selection selects it.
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
}
