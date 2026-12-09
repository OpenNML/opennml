//! The gizmo of the selection on the side of the editor: where it stands and the command a drag on it makes. The map
//! view draws it and follows the drag ([`opennml_view::gizmo`]); at the release it hands the change to
//! [`Editor::apply_gizmo`], which executes it as one command.

use glam::{Vec2, Vec3};
use opennml_document::Command;
use opennml_view::gizmo::GizmoEdit;

use crate::editor::{Action, Editor};

impl Editor {
    /// Where the gizmo of the selection stands: the mean position of the selected objects shown on the map
    /// ([`Editor::map_selection`]); `None` without such a selection.
    pub fn gizmo_center(&self) -> Option<Vec3> {
        let doc = self.doc.as_ref()?;
        let positions: Vec<Vec3> = self
            .map_selection()
            .filter_map(|id| doc.object(id))
            .map(|o| Vec3::from(o.position))
            .collect();
        (!positions.is_empty()).then(|| positions.iter().sum::<Vec3>() / positions.len() as f32)
    }

    /// The command `edit` makes on the selection: "move objects" for a move, "rotate objects" for a turn (objects
    /// away from the center of the turn move along in the same command); hidden objects stay where they are. `None`
    /// without a selection on the map.
    pub fn gizmo_command(&self, edit: &GizmoEdit) -> Option<Command> {
        let doc = self.doc.as_ref()?;
        let objects: Vec<_> = self
            .map_selection()
            .filter_map(|id| doc.object(id))
            .collect();
        if objects.is_empty() {
            return None;
        }
        let ground = |o: &opennml_document::ObjectInfo| Vec2::new(o.position[0], o.position[2]);
        Some(match edit {
            GizmoEdit::Move(_) => Command::move_objects(objects.iter().map(|o| {
                let (to, _) = edit.apply(ground(o), o.rotation_y);
                (o.id, to.x, to.y)
            })),
            GizmoEdit::Rotate { .. } => Command::rotate_objects_to(objects.iter().map(|o| {
                let (to, rotation_y) = edit.apply(ground(o), o.rotation_y);
                let moved = (to != ground(o)).then_some([to.x, to.y]);
                (o.id, rotation_y, moved)
            })),
        })
    }

    /// Executes the change of a drag on the gizmo on the selection as one step.
    pub fn apply_gizmo(&mut self, edit: &GizmoEdit) -> Vec<Action> {
        match self.gizmo_command(edit) {
            Some(command) => self.execute(command),
            None => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::f32::consts::FRAC_PI_2;

    use opennml_document::ObjectId;
    use opennml_rda::{GameVersion, Vfs};

    use super::*;
    use crate::texts::Texts;

    const RIVER: &str = "data/levels/multiplayer/[2players]-tintebariver.lvl";

    /// An editor with the river level of the original installation open; `None` without the corpus.
    fn editor(dir: &std::path::Path) -> Option<Editor> {
        let game = opennml_rda::testutil::corpus_game_dir()?;
        let mut vfs = Vfs::open_game_dir(&game).unwrap();
        vfs.mount_user_levels(dir.join("levels"));
        let texts = Texts {
            version: GameVersion::English,
        };
        let mut editor = Editor::new(vfs, texts, &crate::view::view_options(0).language_tag);
        editor
            .open(&opennml_document::Origin::Original(RIVER.into()))
            .unwrap();
        Some(editor)
    }

    /// Two objects of the level that are not start positions, and their ground positions.
    fn two_objects(editor: &Editor) -> [(ObjectId, Vec2, f32); 2] {
        let objects = editor.doc.as_ref().unwrap().objects();
        let mut picked = objects
            .iter()
            .filter(|o| o.guid != opennml_document::START_POSITION_GUID)
            .skip(10)
            .step_by(50)
            .map(|o| (o.id, Vec2::new(o.position[0], o.position[2]), o.rotation_y));
        [picked.next().unwrap(), picked.next().unwrap()]
    }

    fn ground_of(editor: &Editor, id: ObjectId) -> (Vec2, f32) {
        let o = editor.doc.as_ref().unwrap().object(id).unwrap();
        (Vec2::new(o.position[0], o.position[2]), o.rotation_y)
    }

    #[test]
    fn the_gizmo_stands_at_the_middle_of_the_selection() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        assert_eq!(editor.gizmo_center(), None);
        let [(a, pa, _), (b, pb, _)] = two_objects(&editor);
        editor.selection = BTreeSet::from([a, b]);
        let center = editor.gizmo_center().unwrap();
        let middle = (pa + pb) / 2.0;
        assert!((Vec2::new(center.x, center.z) - middle).length() < 1e-3);
    }

    #[test]
    fn a_move_with_the_gizmo_is_one_step_for_the_whole_selection() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        let original = editor.doc.as_ref().unwrap().file_set();
        let [(a, pa, _), (b, pb, _)] = two_objects(&editor);
        editor.selection = BTreeSet::from([a, b]);
        let actions = editor.apply_gizmo(&GizmoEdit::Move(Vec2::new(64.0, 0.0)));
        assert_eq!(actions, [Action::ObjectsChanged]);
        assert_eq!(ground_of(&editor, a).0, pa + Vec2::new(64.0, 0.0));
        assert_eq!(ground_of(&editor, b).0, pb + Vec2::new(64.0, 0.0));
        assert!(matches!(
            editor.doc.as_ref().unwrap().next_undo(),
            Some(Command::MoveObjects { .. })
        ));

        editor.undo();
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(doc.next_undo(), None, "one step");
        assert!(doc.file_set() == original, "byte-identical after one undo");
    }

    #[test]
    fn a_turn_with_the_gizmo_carries_the_selection_around_its_middle_in_one_step() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        let original = editor.doc.as_ref().unwrap().file_set();
        let [(a, pa, ra), (b, pb, rb)] = two_objects(&editor);
        editor.selection = BTreeSet::from([a, b]);
        let middle = (pa + pb) / 2.0;
        let actions = editor.apply_gizmo(&GizmoEdit::Rotate {
            center: middle,
            angle: FRAC_PI_2,
        });
        assert_eq!(actions, [Action::ObjectsChanged]);
        // A quarter turn: each object's offset from the middle (dx, dz) becomes (-dz, dx), and it turns along.
        for (id, before, rotation) in [(a, pa, ra), (b, pb, rb)] {
            let d = before - middle;
            let (after, turned) = ground_of(&editor, id);
            assert!(
                (after - (middle + Vec2::new(-d.y, d.x))).length() < 0.01,
                "{id}: {after}"
            );
            let expected = (rotation + FRAC_PI_2).rem_euclid(std::f32::consts::TAU);
            assert!((turned - expected).abs() < 1e-4, "{id}: {turned}");
        }
        assert!(matches!(
            editor.doc.as_ref().unwrap().next_undo(),
            Some(Command::RotateObjects { .. })
        ));

        editor.undo();
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(doc.next_undo(), None, "one step");
        assert!(doc.file_set() == original, "byte-identical after one undo");
    }

    #[test]
    fn a_single_object_turns_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        let [(a, pa, _), _] = two_objects(&editor);
        editor.selection = BTreeSet::from([a]);
        let center = editor.gizmo_center().unwrap();
        let edit = GizmoEdit::Rotate {
            center: Vec2::new(center.x, center.z),
            angle: 0.5,
        };
        let Some(Command::RotateObjects { objects }) = editor.gizmo_command(&edit) else {
            panic!("a rotate command");
        };
        assert_eq!(objects[0].position, None, "no move, the height stays");
        editor.apply_gizmo(&edit);
        assert_eq!(ground_of(&editor, a).0, pa);
    }

    #[test]
    fn without_a_selection_the_gizmo_makes_no_command() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        assert!(
            editor
                .apply_gizmo(&GizmoEdit::Move(Vec2::new(10.0, 0.0)))
                .is_empty()
        );
        assert_eq!(editor.doc.as_ref().unwrap().next_undo(), None);
    }
}
