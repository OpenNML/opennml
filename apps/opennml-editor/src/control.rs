//! The editor's part of the control channel (`--control`, `docs/viewer-control.md`, section "Editor (`editor_*`)"):
//! the `editor_*` commands and `state` on the editor without window and GPU. They go through the same methods as the
//! surface, so a change by an agent is one step of the same history and shows in the window. `hello`, `screenshot`
//! and `quit` need the window and are answered by the host (`app.rs`).

use opennml_control::{Command, EditorAnswer, NewLevelSpec};
use opennml_document::new_level::{EmptyLevel, NewLevel, RandomMapLevel};
use opennml_document::{Document, Origin};
use serde_json::{Value, json};

use crate::editor::{Action, Choice, Editor, Pending};
use crate::query::{self, NO_LEVEL, document_summary, object_rows};

/// The commands the editor understands (for the error message on any other).
pub const AVAILABLE: &[&str] = &[
    "hello",
    "state",
    "screenshot",
    "quit",
    "editor_open",
    "editor_new_level",
    "editor_query",
    "editor_command",
    "editor_undo",
    "editor_redo",
    "editor_save",
    "editor_close",
    "editor_dialog",
    "editor_mode",
    "editor_overlay",
    "editor_camera",
    "editor_test_start",
    "editor_test_step",
    "editor_test_report",
    "editor_test_set",
    "editor_test_end",
];

/// Result of a command: the response and what the host has to do (rebuild the map, show the objects anew, quit).
#[derive(Debug)]
pub struct Reply {
    pub value: Value,
    pub actions: Vec<Action>,
    /// The response is the editor `state` after the host carried out `actions` (they change what it mirrors, as the
    /// camera); `value` is then empty.
    pub state_after: bool,
}

impl Reply {
    fn new(value: Value, actions: Vec<Action>) -> Self {
        Self {
            value,
            actions,
            state_after: false,
        }
    }

    /// A reply whose response is the editor `state` after the host carried out `actions`.
    fn state_after(actions: Vec<Action>) -> Self {
        Self {
            value: Value::Null,
            actions,
            state_after: true,
        }
    }
}

/// Error for a command the editor does not understand.
pub fn unavailable(command: &Command) -> String {
    let name = serde_json::to_value(command)
        .ok()
        .and_then(|v| v.get("cmd")?.as_str().map(String::from))
        .unwrap_or_else(|| "?".to_string());
    format!(
        "\"{name}\" is not available in opennml-editor (available: {})",
        AVAILABLE.join(", ")
    )
}

/// Executes `command` (checked with `Command::validate`) on `editor`.
pub fn execute(editor: &mut Editor, command: Command) -> Result<Reply, String> {
    match command {
        Command::State => Ok(Reply::new(query::editor_state(editor), Vec::new())),
        Command::EditorQuery { query } => {
            query::answer(editor, query).map(|value| Reply::new(value, Vec::new()))
        }
        Command::EditorOpen {
            level,
            own,
            discard,
        } => {
            let origin = match (level, own) {
                (Some(path), _) => Origin::Original(path),
                (None, Some(name)) => Origin::Own(name),
                (None, None) => return Err("editor_open needs level or own".into()),
            };
            if editor.doc.as_ref().is_some_and(Document::is_modified) && !discard {
                return Err(
                    "the open level has unsaved changes: save first (editor_save) or open with discard: true"
                        .into(),
                );
            }
            editor.open(&origin)?;
            editor.open_dialog = None;
            editor.save_as = None;
            editor.unsaved = None;
            summary(editor, vec![Action::Reload])
        }
        Command::EditorNewLevel { level, discard } => {
            let level = document_level(level);
            if editor.doc.as_ref().is_some_and(Document::is_modified) && !discard {
                return Err(
                    "the open level has unsaved changes: save first (editor_save) or create with discard: true"
                        .into(),
                );
            }
            editor.new_level(&level)?;
            editor.open_dialog = None;
            editor.new_level_dialog = None;
            editor.save_as = None;
            editor.unsaved = None;
            let actions = editor.new_level_actions();
            summary(editor, actions)
        }
        Command::EditorCommand { command } => {
            let command: opennml_document::Command = serde_json::from_value(command)
                .map_err(|e| format!("document command not readable: {e}"))?;
            let doc = editor.doc.as_mut().ok_or(NO_LEVEL)?;
            let mut ids = command.object_ids();
            doc.execute(command).map_err(|e| e.to_string())?;
            // Placing names no object, duplicating names the originals: the objects they created.
            let created: Vec<_> = doc
                .last_created_objects()
                .iter()
                .copied()
                .filter(|id| !ids.contains(id))
                .collect();
            ids.extend(created);
            let actions = editor.objects_changed();
            let mut reply = summary(editor, actions)?;
            let doc = editor.doc.as_ref().ok_or(NO_LEVEL)?;
            reply.value["changed"] = json!(object_rows(doc, ids));
            Ok(reply)
        }
        Command::EditorUndo => {
            editor.doc.as_ref().ok_or(NO_LEVEL)?;
            let actions = editor.undo();
            if actions.is_empty() {
                return Err("nothing to undo".into());
            }
            summary(editor, actions)
        }
        Command::EditorRedo => {
            editor.doc.as_ref().ok_or(NO_LEVEL)?;
            let actions = editor.redo();
            if actions.is_empty() {
                return Err("nothing to redo".into());
            }
            summary(editor, actions)
        }
        Command::EditorSave { name } => {
            let (path, actions) = editor.save_named(name.as_deref(), None)?;
            let mut reply = summary(editor, actions)?;
            reply.value["folder"] = json!(path.display().to_string());
            Ok(reply)
        }
        Command::EditorClose => {
            let actions = editor.request(Pending::Quit);
            Ok(closing(editor, actions))
        }
        Command::EditorDialog { answer } => {
            if editor.unsaved.is_some() {
                let actions = editor.answer_unsaved(match answer {
                    EditorAnswer::Save => Choice::Save,
                    EditorAnswer::Discard => Choice::Discard,
                    EditorAnswer::Cancel => Choice::Cancel,
                });
                return Ok(closing(editor, actions));
            }
            match answer {
                EditorAnswer::Cancel if editor.dialog_open() => {
                    editor.open_dialog = None;
                    editor.new_level_dialog = None;
                    editor.save_as = None;
                    Ok(closing(editor, Vec::new()))
                }
                _ => Err("no warning about unsaved changes is open".into()),
            }
        }
        Command::EditorMode { mode } => {
            let actions = editor.set_mode(mode)?;
            Ok(Reply::new(query::editor_state(editor), actions))
        }
        Command::EditorOverlay { walkability } => {
            editor.show_walkability(walkability);
            Ok(Reply::new(query::editor_state(editor), Vec::new()))
        }
        Command::EditorCamera(request) => {
            let pose = crate::camera::resolve(editor, &request)?;
            Ok(Reply::state_after(vec![Action::Camera(pose)]))
        }
        other => Err(unavailable(&other)),
    }
}

/// Reply with the document summary.
/// The document's new level of the `level` of `editor_new_level`.
fn document_level(level: NewLevelSpec) -> NewLevel {
    match level {
        NewLevelSpec::Empty {
            size,
            base_texture,
            height,
            water_level,
        } => NewLevel::Empty(EmptyLevel {
            size,
            base_texture,
            height,
            water_level,
        }),
        NewLevelSpec::RandomMap {
            seed,
            size,
            terrain,
            landscape,
            daytime,
            players,
        } => NewLevel::RandomMap(RandomMapLevel {
            seed,
            size,
            terrain,
            landscape,
            daytime,
            players,
        }),
    }
}

fn summary(editor: &Editor, actions: Vec<Action>) -> Result<Reply, String> {
    let doc = editor.doc.as_ref().ok_or(NO_LEVEL)?;
    Ok(Reply::new(document_summary(editor, doc), actions))
}

/// Reply of `editor_close` and `editor_dialog`: whether the editor quits, and the state of the surface.
fn closing(editor: &Editor, actions: Vec<Action>) -> Reply {
    let quit = actions.contains(&Action::Quit);
    let mut value = query::editor_state(editor);
    value["quit"] = json!(quit);
    Reply::new(value, actions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    use serde_json::json;

    use crate::testkit::{RIVER, editor};

    fn run(editor: &mut Editor, line: Value) -> Result<Reply, String> {
        let request: opennml_control::Request = serde_json::from_value(line).unwrap();
        request.command.validate()?;
        execute(editor, request.command)
    }

    fn ok(editor: &mut Editor, line: Value) -> Reply {
        run(editor, line.clone()).unwrap_or_else(|e| panic!("{line}: {e}"))
    }

    fn err(editor: &mut Editor, line: Value) -> String {
        match run(editor, line.clone()) {
            Ok(reply) => panic!("{line}: expected an error, got {}", reply.value),
            Err(message) => message,
        }
    }

    /// An agent opens a level, moves an object, undoes and redoes it, saves the level under a new name; the
    /// surface shows the changes (actions for the host) and the unsaved state (title, warning on close).
    #[test]
    fn an_agent_edits_a_level_like_the_surface() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        assert_eq!(
            err(
                &mut editor,
                json!({"id": 1, "cmd": "editor_query", "query": {"kind": "document"}})
            ),
            NO_LEVEL
        );
        let opened = ok(
            &mut editor,
            json!({"id": 1, "cmd": "editor_open", "level": RIVER}),
        );
        assert_eq!(opened.actions, [Action::Reload]);
        assert_eq!(opened.value["name"], "[2players]-tintebariver");
        assert_eq!(opened.value["modified"], false);
        assert_eq!(opened.value["undo"], Value::Null);

        // The first object of type 3411 (or any first object) moves; the height follows the terrain.
        let objects = ok(
            &mut editor,
            json!({"id": 2, "cmd": "editor_query", "query": {"kind": "objects", "limit": 1}}),
        )
        .value;
        assert!(objects["total"].as_u64().unwrap() > 100, "{objects}");
        let first = &objects["objects"][0];
        let id = first["id"].as_u64().unwrap();
        assert!(first["type_name"].is_string(), "{first}");
        let [x, z] = [
            first["position"][0].as_f64().unwrap(),
            first["position"][2].as_f64().unwrap(),
        ];
        let moved = ok(
            &mut editor,
            json!({"id": 3, "cmd": "editor_command",
                   "command": {"op": "move_objects", "objects": [{"id": id, "x": x + 64.0, "z": z}]}}),
        );
        assert_eq!(moved.actions, [Action::ObjectsChanged]);
        assert_eq!(moved.value["modified"], true);
        assert_eq!(moved.value["undo"]["op"], "move_objects");
        assert_eq!(moved.value["changed"][0]["id"], id);
        assert_eq!(moved.value["changed"][0]["position"][0], x + 64.0);
        let state = ok(&mut editor, json!({"id": 4, "cmd": "state"})).value;
        assert!(state["title"].as_str().unwrap().ends_with(" *"), "{state}");

        // Closing with unsaved changes shows the warning; cancel keeps the editor open.
        let closing = ok(&mut editor, json!({"id": 5, "cmd": "editor_close"}));
        assert_eq!(closing.value["quit"], false);
        assert_eq!(closing.value["dialog"], "unsaved");
        let cancelled = ok(
            &mut editor,
            json!({"id": 6, "cmd": "editor_dialog", "answer": "cancel"}),
        );
        assert_eq!(cancelled.value["dialog"], Value::Null);
        assert_eq!(cancelled.value["quit"], false);

        // Another level is refused while changes are unsaved.
        let refused = err(
            &mut editor,
            json!({"id": 7, "cmd": "editor_open", "level": RIVER}),
        );
        assert!(refused.contains("unsaved changes"), "{refused}");

        // Undo and redo walk the same history as Ctrl+Z and Ctrl+Y.
        let undone = ok(&mut editor, json!({"id": 8, "cmd": "editor_undo"}));
        assert_eq!(undone.actions, [Action::ObjectsChanged]);
        assert_eq!(undone.value["modified"], false);
        assert_eq!(undone.value["redo"]["op"], "move_objects");
        assert_eq!(
            err(&mut editor, json!({"id": 9, "cmd": "editor_undo"})),
            "nothing to undo"
        );
        ok(&mut editor, json!({"id": 10, "cmd": "editor_redo"}));

        // An original level needs a name; saved under a new one it becomes an own level.
        let unnamed = err(&mut editor, json!({"id": 11, "cmd": "editor_save"}));
        assert!(unnamed.contains("needs a new name"), "{unnamed}");
        let saved = ok(
            &mut editor,
            json!({"id": 12, "cmd": "editor_save", "name": "Agent_River"}),
        );
        assert_eq!(saved.actions, [Action::Reload]);
        assert_eq!(saved.value["origin"], json!({"own": "Agent_River"}));
        assert_eq!(saved.value["modified"], false);
        let folder = dir.path().join("levels").join("Agent_River");
        assert!(folder.join("Agent_River.lvl").is_file());
        assert!(folder.join("Agent_River.wld").is_file());

        // Without unsaved changes closing quits.
        let quit = ok(&mut editor, json!({"id": 13, "cmd": "editor_close"}));
        assert_eq!(quit.value["quit"], true);
        assert_eq!(quit.actions, [Action::Quit]);
    }

    /// A height change by an agent or on the surface, its undo and its redo tell the host which part of the terrain
    /// to rebuild before the objects (which may have moved with it) are shown anew.
    #[test]
    fn terrain_commands_undo_and_redo_rebuild_the_terrain_of_the_view() {
        use opennml_world::terrain::{GridRect, TerrainChange};

        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        ok(
            &mut editor,
            json!({"id": 1, "cmd": "editor_open", "level": RIVER}),
        );
        let rebuild = |rect: GridRect| {
            vec![
                Action::TerrainChanged(TerrainChange {
                    heights: Some(rect),
                    ..TerrainChange::default()
                }),
                Action::ObjectsChanged,
            ]
        };
        let set = ok(
            &mut editor,
            json!({"id": 2, "cmd": "editor_command",
                   "command": {"op": "set_height_rect", "rect": [10, 20, 30, 40], "height": 777.5}}),
        );
        assert_eq!(set.actions, rebuild(GridRect::new(10, 20, 30, 40)));
        assert_eq!(set.value["undo"]["op"], "set_height_rect");
        assert_eq!(set.value["modified"], true);
        let undone = ok(&mut editor, json!({"id": 3, "cmd": "editor_undo"}));
        assert_eq!(undone.actions, rebuild(GridRect::new(10, 20, 30, 40)));
        let redone = ok(&mut editor, json!({"id": 4, "cmd": "editor_redo"}));
        assert_eq!(redone.actions, rebuild(GridRect::new(10, 20, 30, 40)));

        // The surface goes the same way.
        let command = opennml_document::Command::SetHeightRect {
            rect: [0, 0, 2, 1],
            height: -50.0,
        };
        assert_eq!(editor.execute(command), rebuild(GridRect::new(0, 0, 2, 1)));
        assert_eq!(editor.undo(), rebuild(GridRect::new(0, 0, 2, 1)));
        // Object commands leave the terrain.
        let object = editor.doc.as_ref().unwrap().objects()[0].clone();
        let moved = opennml_document::Command::move_objects([(
            object.id,
            object.position[0] + 64.0,
            object.position[2],
        )]);
        assert_eq!(editor.execute(moved), [Action::ObjectsChanged]);

        let wrong = err(
            &mut editor,
            json!({"id": 5, "cmd": "editor_command",
                   "command": {"op": "set_height_rect", "rect": [0, 0, 1000, 1], "height": 1.0}}),
        );
        assert!(
            wrong.contains("rect [0, 0, 1000, 1] is not within"),
            "{wrong}"
        );
    }

    #[test]
    fn wrong_queries_and_commands_name_what_is_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        ok(
            &mut editor,
            json!({"id": 1, "cmd": "editor_open", "level": RIVER}),
        );
        let kind = err(
            &mut editor,
            json!({"id": 2, "cmd": "editor_query", "query": {"kind": "everything"}}),
        );
        assert!(
            kind.contains("objects") && kind.contains("players"),
            "{kind}"
        );
        let field = err(
            &mut editor,
            json!({"id": 3, "cmd": "editor_query", "query": {"kind": "objects", "colour": 1}}),
        );
        assert!(field.contains("colour"), "{field}");
        let op = err(
            &mut editor,
            json!({"id": 4, "cmd": "editor_command", "command": {"op": "paint"}}),
        );
        assert!(op.contains("move_objects"), "{op}");
        let missing = err(
            &mut editor,
            json!({"id": 5, "cmd": "editor_command",
                   "command": {"op": "delete_objects", "objects": [999999]}}),
        );
        assert!(missing.contains("no object #999999"), "{missing}");
        assert!(!editor.doc.as_ref().unwrap().is_modified());
        let other = err(&mut editor, json!({"id": 6, "cmd": "pause"}));
        assert!(other.contains("editor_command"), "{other}");
        let no_dialog = err(
            &mut editor,
            json!({"id": 7, "cmd": "editor_dialog", "answer": "discard"}),
        );
        assert!(no_dialog.contains("no warning"), "{no_dialog}");

        // Players and the filter by type and area.
        let players = ok(
            &mut editor,
            json!({"id": 8, "cmd": "editor_query", "query": {"kind": "players"}}),
        )
        .value;
        assert_eq!(players.as_array().unwrap().len(), 2, "{players}");
        assert!(players[0]["nation"].is_string());
        assert!(players[0]["start_position"].is_array(), "{players}");
        let defaults = ok(
            &mut editor,
            json!({"id": 11, "cmd": "editor_query", "query": {"kind": "level_defaults"}}),
        )
        .value;
        assert!(defaults["resources"].is_object(), "{defaults}");
        let starts = ok(
            &mut editor,
            json!({"id": 9, "cmd": "editor_query", "query": {"kind": "objects", "guid": 4200}}),
        )
        .value;
        assert_eq!(starts["total"], 2, "two start positions: {starts}");
        let nowhere = ok(
            &mut editor,
            json!({"id": 10, "cmd": "editor_query",
                   "query": {"kind": "objects", "area": [-10.0, -10.0, -5.0, -5.0]}}),
        )
        .value;
        assert_eq!(nowhere["total"], 0);
    }

    /// The palette and the property catalog give what valid commands need; placing reports the new object.
    #[test]
    fn an_agent_places_from_the_palette_and_reads_properties() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        ok(
            &mut editor,
            json!({"id": 1, "cmd": "editor_open", "level": RIVER}),
        );
        let palms = ok(
            &mut editor,
            json!({"id": 2, "cmd": "editor_query",
                   "query": {"kind": "palette", "name": "PALME", "entry": "object", "limit": 1}}),
        )
        .value;
        assert!(palms["total"].as_u64().unwrap() > 1, "{palms}");
        let palm = &palms["entries"][0];
        assert!(
            palm["name"]
                .as_str()
                .unwrap()
                .to_lowercase()
                .contains("palme")
        );
        let ambient = ok(
            &mut editor,
            json!({"id": 3, "cmd": "editor_query", "query": {"kind": "palette", "entry": "ambient"}}),
        )
        .value;
        assert!(
            ambient["entries"]
                .as_array()
                .unwrap()
                .iter()
                .all(|e| e["kind"] == "ambient"),
            "{ambient}"
        );
        let placed = ok(
            &mut editor,
            json!({"id": 4, "cmd": "editor_command",
                   "command": {"op": "place_object", "guid": palm["guid"], "x": 3000.0, "z": 4000.0,
                               "rotation_y": 0.0, "owner": 8}}),
        );
        assert_eq!(
            placed.value["changed"][0]["guid"], palm["guid"],
            "{}",
            placed.value
        );
        assert_eq!(placed.value["changed"][0]["position"][0], 3000.0);

        // A type with properties: its catalog and an object of it.
        let objects = ok(
            &mut editor,
            json!({"id": 5, "cmd": "editor_query", "query": {"kind": "objects", "limit": 5000}}),
        )
        .value;
        let (object, catalog) = objects["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|o| {
                let catalog = ok(
                    &mut editor,
                    json!({"id": 6, "cmd": "editor_query", "query": {"kind": "catalog", "guid": o["guid"]}}),
                )
                .value;
                let any = !catalog["properties"].as_array().unwrap().is_empty();
                any.then(|| (o.clone(), catalog))
            })
            .expect("an object with properties");
        let properties = ok(
            &mut editor,
            json!({"id": 7, "cmd": "editor_query", "query": {"kind": "properties", "id": object["id"]}}),
        )
        .value;
        assert_eq!(
            properties[0]["guid"], catalog["properties"][0]["guid"],
            "{properties} {catalog}"
        );
        let missing = err(
            &mut editor,
            json!({"id": 8, "cmd": "editor_query", "query": {"kind": "properties", "id": 999999}}),
        );
        assert!(missing.contains("no object"), "{missing}");
    }

    /// The surface duplicates the selection (Ctrl+D, menu "Edit") as one step and selects the copies; start positions
    /// stay out. An agent duplicates with `duplicate_objects`; `changed` names the originals and the copies.
    #[test]
    fn duplicating_the_selection_selects_the_copies() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        ok(
            &mut editor,
            json!({"id": 1, "cmd": "editor_open", "level": RIVER}),
        );
        let doc = editor.doc.as_ref().unwrap();
        let objects = doc.objects();
        let start = objects
            .iter()
            .find(|o| o.guid == opennml_document::START_POSITION_GUID)
            .unwrap()
            .clone();
        let originals: Vec<_> = objects
            .iter()
            .filter(|o| o.guid != opennml_document::START_POSITION_GUID)
            .take(2)
            .cloned()
            .collect();

        // Only a start position selected: nothing to duplicate.
        editor.selection = BTreeSet::from([start.id]);
        assert!(editor.duplicate_selection().is_empty());
        assert!(!editor.doc.as_ref().unwrap().is_modified());

        editor.selection = BTreeSet::from([originals[0].id, originals[1].id, start.id]);
        assert_eq!(editor.duplicate_selection(), [Action::ObjectsChanged]);
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(doc.objects().len(), objects.len() + 2);
        let copies = doc.last_created_objects().to_vec();
        assert_eq!(editor.selection, copies.iter().copied().collect());
        let [dx, dz] = editor.duplicate_offset();
        for (original, &copy) in originals.iter().zip(&copies) {
            let copy = doc.object(copy).unwrap();
            assert_eq!((copy.guid, copy.owner), (original.guid, original.owner));
            assert_eq!(
                [copy.position[0], copy.position[2]],
                [original.position[0] + dx, original.position[2] + dz]
            );
        }
        assert!(matches!(
            doc.next_undo(),
            Some(opennml_document::Command::DuplicateObjects { .. })
        ));
        // One step: one undo removes all copies.
        editor.undo();
        assert_eq!(editor.doc.as_ref().unwrap().objects().len(), objects.len());
        assert!(editor.selection.is_empty());

        let reply = ok(
            &mut editor,
            json!({"id": 2, "cmd": "editor_command",
                   "command": {"op": "duplicate_objects", "objects": [originals[0].id], "dx": 100.0, "dz": 0.0}}),
        );
        let changed = &reply.value["changed"];
        assert_eq!(changed.as_array().unwrap().len(), 2, "{changed}");
        assert_eq!(changed[0]["id"], originals[0].id.0);
        assert_eq!(changed[1]["guid"], originals[0].guid);
        assert_eq!(changed[1]["script_name"], Value::Null);
        assert_eq!(
            changed[1]["position"][0].as_f64().unwrap(),
            f64::from(originals[0].position[0] + 100.0)
        );
    }

    /// An agent reads the check: a map without errors, then the start position of a slot deleted (an error) and
    /// an object placed for a slot without player (a warning); choosing a finding in the surface shows its object.
    #[test]
    fn an_agent_reads_the_check_of_the_working_state() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        ok(
            &mut editor,
            json!({"id": 1, "cmd": "editor_open", "level": RIVER}),
        );
        let query = json!({"id": 2, "cmd": "editor_query", "query": {"kind": "check"}});
        let clean = ok(&mut editor, query.clone()).value;
        // No errors; the only warnings: five palms on the shore under the water level.
        assert_eq!(clean["errors"], 0, "{clean}");
        assert_eq!(clean["warnings"], 5, "{clean}");
        let kinds: Vec<&Value> = clean["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| &f["kind"])
            .collect();
        assert_eq!(kinds, [&json!("object_under_water"); 5], "{clean}");

        // The second player loses its start position; an object goes to a slot without player.
        let players = ok(
            &mut editor,
            json!({"id": 3, "cmd": "editor_query", "query": {"kind": "players"}}),
        )
        .value;
        let slots: Vec<i64> = players
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["slot"].as_i64().unwrap())
            .collect();
        let slot = slots[1];
        let empty = opennml_document::owner::SLOTS
            .clone()
            .map(i64::from)
            .find(|s| !slots.contains(s))
            .unwrap();
        let starts = ok(
            &mut editor,
            json!({"id": 3, "cmd": "editor_query", "query": {"kind": "objects", "guid": 4200}}),
        )
        .value;
        let start = starts["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["owner"] == slot)
            .expect("start position of the second player")
            .clone();
        ok(
            &mut editor,
            json!({"id": 4, "cmd": "editor_command",
                   "command": {"op": "delete_objects", "objects": [start["id"]]}}),
        );
        let palm = ok(
            &mut editor,
            json!({"id": 6, "cmd": "editor_query", "query": {"kind": "palette", "entry": "object", "limit": 1}}),
        )
        .value["entries"][0]["guid"]
            .clone();
        let crate_ = ok(
            &mut editor,
            json!({"id": 7, "cmd": "editor_command",
                   "command": {"op": "place_object", "guid": palm, "x": 1000.0, "z": 1000.0,
                               "rotation_y": 0.0, "owner": empty}}),
        )
        .value["changed"][0]["id"]
            .clone();

        let check = ok(&mut editor, query).value;
        assert_eq!(check["errors"], 1, "{check}");
        let error = &check["findings"][0];
        assert_eq!(error["severity"], "error");
        assert_eq!(error["kind"], "no_start_position");
        assert_eq!(error["slot"], slot);
        let message = format!("Slot {slot} has no start position.");
        assert_eq!(error["message"], message.as_str());
        let warning = check["findings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["kind"] == "owner_without_player")
            .unwrap_or_else(|| panic!("{check}"));
        assert_eq!(warning["severity"], "warning");
        assert_eq!(warning["object"], crate_);
        assert_eq!(warning["slot"], empty);

        // The surface: the check in the panel, a click on the warning selects the object and moves the camera.
        editor.run_check();
        let (_, findings) = editor.check.result.clone().unwrap();
        let chosen = findings
            .iter()
            .find(|f| f.kind == opennml_document::FindingKind::OwnerWithoutPlayer)
            .unwrap();
        let actions = editor.show_finding(chosen);
        assert_eq!(actions, [Action::LookAt([1000.0, 1000.0])]);
        assert_eq!(
            editor.selection.iter().map(|id| id.0).collect::<Vec<_>>(),
            [crate_.as_u64().unwrap() as u32]
        );
        // A click on the error opens the slot (it has no start position to look at).
        let missing = findings
            .iter()
            .find(|f| f.kind == opennml_document::FindingKind::NoStartPosition)
            .unwrap();
        assert!(editor.show_finding(missing).is_empty());
        assert_eq!(editor.players.reveal, Some(slot as i32));
        assert_eq!(
            editor.blocked_cause(&findings[..1]),
            format!("the check of the level reports errors (1): {message}")
        );
    }

    /// An agent sets the camera of the map: the host carries out the action on the cameras of the map view, after that
    /// `editor_query` `editor` names the new pose. Without a level, outside the map, beyond the limits of the game
    /// camera and during a test play an error.
    #[test]
    fn an_agent_sets_the_camera_of_the_map() {
        use opennml_world::camera::{CameraSetup, GameCamera};

        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        let line = |camera: Value| {
            let mut line = json!({"id": 1, "cmd": "editor_camera"});
            line.as_object_mut()
                .unwrap()
                .extend(camera.as_object().unwrap().clone());
            line
        };
        assert_eq!(err(&mut editor, line(json!({"tile": [3, 4]}))), NO_LEVEL);
        ok(
            &mut editor,
            json!({"id": 1, "cmd": "editor_open", "level": RIVER}),
        );
        // The cameras of the map view as the host builds them for the level.
        let terrain = editor.doc.as_ref().unwrap().terrain().clone();
        let mut camera = GameCamera::new(CameraSetup::load(&editor.vfs), &terrain);
        let mut free = None;
        // `editor_camera`, carried out as by the host, then `editor_query` `editor`.
        let aim = |editor: &mut Editor,
                   camera: &mut GameCamera,
                   free: &mut Option<opennml_view::camera::FreeCamera>,
                   camera_line: Value| {
            let reply = ok(editor, line(camera_line));
            let [Action::Camera(pose)] = reply.actions[..] else {
                panic!("{:?}", reply.actions);
            };
            assert!(reply.state_after);
            crate::camera::set(camera, free, &terrain, &pose);
            crate::camera::mirror(editor, Some((camera, free.as_ref())));
            ok(
                editor,
                json!({"id": 2, "cmd": "editor_query", "query": {"kind": "editor"}}),
            )
            .value
        };
        let close =
            |value: &Value, expected: f64| (value.as_f64().unwrap() - expected).abs() < 0.05;

        // The river level: 64 tiles of 128 world units along each edge; a tile's center.
        let state = aim(
            &mut editor,
            &mut camera,
            &mut free,
            json!({"tile": [10, 20]}),
        );
        assert_eq!(state["level_size"]["tiles"], json!([64, 64]), "{state}");
        assert_eq!(
            state["camera_target"],
            json!([1344.0, 0.0, 2624.0]),
            "{state}"
        );
        assert_eq!(state["camera"]["target"], state["camera_target"]);
        assert_eq!(state["free_camera"], false);

        // A ground point; distance, turn and pitch as given, the target stays.
        let state = aim(
            &mut editor,
            &mut camera,
            &mut free,
            json!({"target": [5000.5, 3000.0], "distance": 15000.0, "yaw_deg": 90.0, "pitch_deg": 45.0}),
        );
        assert_eq!(
            state["camera_target"],
            json!([5000.5, 0.0, 3000.0]),
            "{state}"
        );
        let pose = &state["camera"];
        assert!(close(&pose["distance"], 15000.0), "{pose}");
        assert!(close(&pose["yaw_deg"], 90.0), "{pose}");
        assert!(close(&pose["pitch_deg"], 45.0), "{pose}");
        // Looking along -x at 45 degrees from 15,000 away: the eye lies 10,607 to +x and up.
        assert!(close(&pose["eye"][0], 5000.5 + 10606.6), "{pose}");
        assert!(close(&pose["eye"][1], 10606.6), "{pose}");

        // Only the pitch: the rest stays.
        let state = aim(
            &mut editor,
            &mut camera,
            &mut free,
            json!({"pitch_deg": 60.0}),
        );
        let pose = &state["camera"];
        assert!(close(&pose["distance"], 15000.0), "{pose}");
        assert!(close(&pose["yaw_deg"], 90.0), "{pose}");
        assert!(close(&pose["pitch_deg"], 60.0), "{pose}");
        assert_eq!(state["camera_target"], json!([5000.5, 0.0, 3000.0]));

        // The free camera starts at the eye of the game camera; off again, the game camera is unchanged.
        let state = aim(&mut editor, &mut camera, &mut free, json!({"free": true}));
        assert_eq!(state["free_camera"], true);
        assert_eq!(free.as_ref().unwrap().position, camera.eye);
        let state = aim(&mut editor, &mut camera, &mut free, json!({"free": false}));
        assert_eq!(state["free_camera"], false);
        assert!(close(&state["camera"]["pitch_deg"], 60.0));

        // At the limits of the game camera the pose stays within them (despite the rounding of f32), so the keys
        // still turn and pitch it.
        for (distance, pitch) in [(11000.0, 20.0), (30000.0, 20.0), (11000.0, 80.0)] {
            for yaw in [-135.0, -45.0, 0.0, 30.0, 90.0, 170.0] {
                let request = json!({"distance": distance, "pitch_deg": pitch, "yaw_deg": yaw});
                let state = aim(&mut editor, &mut camera, &mut free, request.clone());
                assert!(
                    camera.is_valid_eye(camera.eye),
                    "{request}: {}",
                    state["camera"]
                );
                assert!(
                    close(&state["camera"]["distance"], distance),
                    "{request}: {}",
                    state["camera"]
                );
            }
        }
        assert!(camera.yaw(0.05));

        // Outside this map (8,192 world units, 64 tiles), beyond the limits of the game camera.
        for (camera, part) in [
            (json!({"target": [8200.0, 10.0]}), "outside the map"),
            (json!({"tile": [64, 0]}), "outside the map"),
            (json!({"distance": 100.0}), "distance"),
            (json!({"pitch_deg": 5.0}), "pitch_deg"),
        ] {
            let message = err(&mut editor, line(camera.clone()));
            assert!(message.contains(part), "{camera}: {message}");
        }
        // The match of a test play has its own camera.
        editor.test = Some(crate::test_play::TestStatus {
            slot: 0,
            kind: opennml_document::TestPlayKind::Map,
            paused: true,
            speed: 10,
            fog_off: false,
            steps: 0,
            checksum: 0,
            slots: Vec::new(),
            texture: egui::TextureId::Managed(0),
        });
        let message = err(&mut editor, line(json!({"tile": [3, 4]})));
        assert!(message.contains("test play"), "{message}");
    }
}
