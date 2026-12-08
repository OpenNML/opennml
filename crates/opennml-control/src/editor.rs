//! Commands of the level editor `opennml-editor` (`editor_*`, `docs/viewer-control.md`, section "Editor
//! (`editor_*`)"): open a level, query, run a document command, undo, redo, save, close. Document commands and
//! queries travel as JSON objects and are read only by the editor, so new document commands and query kinds need no
//! change of the protocol.

use serde::{Deserialize, Serialize};

use crate::protocol::Command;

/// Answer to the warning about unsaved changes (`editor_dialog`); `cancel` also closes the dialogs "Open level" and
/// "Save level as".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditorAnswer {
    /// Save, then go on (close or open); an original level asks for a name first.
    Save,
    /// Go on without saving.
    Discard,
    /// Close the dialog, nothing else happens.
    Cancel,
}

/// Checks the parameters of the `editor_*` commands that can be checked without the editor.
pub(crate) fn validate(command: &Command) -> Result<(), String> {
    match command {
        Command::EditorOpen { level, own, .. } => match (level, own) {
            (Some(_), Some(_)) => Err("level and own are mutually exclusive".into()),
            (None, None) => Err(
                "editor_open needs level (game path of an original .lvl) or own (base name of an own level)"
                    .into(),
            ),
            (Some(name), None) | (None, Some(name)) if name.trim().is_empty() => {
                Err("empty level name".into())
            }
            _ => Ok(()),
        },
        Command::EditorQuery { query } => match query.get("kind") {
            Some(serde_json::Value::String(_)) => Ok(()),
            _ => Err(
                "query must be an object with the field kind, e.g. {\"kind\": \"document\"}".into(),
            ),
        },
        Command::EditorCommand { command } => match command.get("op") {
            Some(serde_json::Value::String(_)) => Ok(()),
            _ => Err("command must be an object with the field op, e.g. {\"op\": \"move_objects\", \
                 \"objects\": [{\"id\": 3, \"x\": 192.0, \"z\": 64.0}]}"
                .into()),
        },
        Command::EditorSave { name: Some(name) } if name.trim().is_empty() => {
            Err("empty name (leave it out to save an own level under its name)".into())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Request;
    use serde_json::json;

    fn round_trip(line: serde_json::Value, expected: Command) {
        let request: Request = serde_json::from_value(line.clone()).unwrap();
        assert_eq!(
            request,
            Request {
                id: 7,
                command: expected
            }
        );
        assert_eq!(serde_json::to_value(&request).unwrap(), line);
    }

    /// The editor commands as JSON lines; document commands and queries pass through as JSON objects.
    #[test]
    fn editor_commands_round_trip() {
        round_trip(
            json!({"id": 7, "cmd": "editor_open", "level": "data/levels/multiplayer/[2players]-river.lvl",
                   "discard": false}),
            Command::EditorOpen {
                level: Some("data/levels/multiplayer/[2players]-river.lvl".into()),
                own: None,
                discard: false,
            },
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_open", "own": "My_Map", "discard": true}),
            Command::EditorOpen {
                level: None,
                own: Some("My_Map".into()),
                discard: true,
            },
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_query", "query": {"kind": "objects", "ids": [3, 4]}}),
            Command::EditorQuery {
                query: json!({"kind": "objects", "ids": [3, 4]}),
            },
        );
        let line = json!({"id": 7, "cmd": "editor_command",
                          "command": {"op": "move_objects", "objects": [{"id": 3, "x": 192.0, "z": 64.0}]}});
        round_trip(
            line,
            Command::EditorCommand {
                command: json!({"op": "move_objects", "objects": [{"id": 3, "x": 192.0, "z": 64.0}]}),
            },
        );
        round_trip(json!({"id": 7, "cmd": "editor_undo"}), Command::EditorUndo);
        round_trip(json!({"id": 7, "cmd": "editor_redo"}), Command::EditorRedo);
        round_trip(
            json!({"id": 7, "cmd": "editor_save", "name": "My_Map"}),
            Command::EditorSave {
                name: Some("My_Map".into()),
            },
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_save"}),
            Command::EditorSave { name: None },
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_close"}),
            Command::EditorClose,
        );
        for (name, answer) in [
            ("save", EditorAnswer::Save),
            ("discard", EditorAnswer::Discard),
            ("cancel", EditorAnswer::Cancel),
        ] {
            round_trip(
                json!({"id": 7, "cmd": "editor_dialog", "answer": name}),
                Command::EditorDialog { answer },
            );
        }
        // `discard` may be left out (default: keep unsaved changes, refuse to open).
        let request: Request =
            serde_json::from_value(json!({"id": 1, "cmd": "editor_open", "own": "a"})).unwrap();
        assert_eq!(
            request.command,
            Command::EditorOpen {
                level: None,
                own: Some("a".into()),
                discard: false
            }
        );
        assert!(
            serde_json::from_value::<Request>(
                json!({"id": 1, "cmd": "editor_dialog", "answer": "maybe"})
            )
            .is_err()
        );
    }

    #[test]
    fn editor_commands_are_checked_before_they_reach_the_editor() {
        let ok = [
            Command::EditorOpen {
                level: Some("data/levels/kampagne1/kamp1-1/kamp1-1.lvl".into()),
                own: None,
                discard: false,
            },
            Command::EditorQuery {
                query: json!({"kind": "document"}),
            },
            Command::EditorCommand {
                command: json!({"op": "delete_objects", "objects": [1]}),
            },
            Command::EditorSave { name: None },
            Command::EditorUndo,
            Command::EditorClose,
        ];
        for command in ok {
            assert_eq!(command.validate(), Ok(()), "{command:?}");
        }
        let error = |command: Command| command.validate().unwrap_err();
        assert!(
            error(Command::EditorOpen {
                level: Some("a".into()),
                own: Some("b".into()),
                discard: false
            })
            .contains("mutually exclusive")
        );
        assert!(
            error(Command::EditorOpen {
                level: None,
                own: None,
                discard: false
            })
            .contains("needs level")
        );
        assert!(
            error(Command::EditorOpen {
                level: None,
                own: Some(" ".into()),
                discard: false
            })
            .contains("empty")
        );
        assert!(
            error(Command::EditorQuery {
                query: json!("document")
            })
            .contains("kind")
        );
        assert!(
            error(Command::EditorCommand {
                command: json!({"objects": []})
            })
            .contains("op")
        );
        assert!(
            error(Command::EditorSave {
                name: Some("".into())
            })
            .contains("empty name")
        );
    }
}
