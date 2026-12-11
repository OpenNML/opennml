//! Commands of the level editor `opennml-editor` (`editor_*`, `docs/viewer-control.md`, section "Editor
//! (`editor_*`)"): open a level, query, run a document command, undo, redo, save, close, switch the editor mode and
//! its overlay, and the test play of the working state (`editor_test_*`: start, steps, report, settings, end).
//! Document commands and queries travel as JSON objects and are read only by the editor, so new document commands and
//! query kinds need no change of the protocol.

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

/// What the editor works on (`editor_mode`, the switch at the start of its toolbar). Placing belongs to `objects`;
/// `terrain` shapes the terrain with brushes; `scenario` is shown but locked (it comes later).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditorMode {
    #[default]
    Objects,
    Terrain,
    Scenario,
}

/// How `editor_new_level` makes a level (its `level`), with the field `kind`. The editor checks the values (sizes,
/// textures, indexes) against the installation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NewLevelSpec {
    /// An empty level: `size` tiles along each edge (64, 128 or 256), every tile ground texture `base_texture`
    /// (`TEX_GUID`), every grid point at `height`, the water at `water_level`.
    Empty {
        size: u32,
        base_texture: u32,
        height: f32,
        water_level: f32,
    },
    /// The map of the game's random map generator: `seed` text, `size` tiles, `terrain` (map type), `landscape` and
    /// `daytime` as indexes into the lists of `randommaptypes.ini`, `players` player slots.
    RandomMap {
        seed: String,
        size: u32,
        terrain: usize,
        landscape: usize,
        daytime: usize,
        players: u32,
    },
}

/// Tiles along the edge of the largest map (`editor_new_level` makes 64, 128 or 256).
pub const MAX_MAP_TILES: u32 = 256;

/// Pose of the camera of the map view (`editor_camera`); every field left out stays as it is. The editor checks the
/// target against the open level and distance and pitch against the limits of the game camera.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EditorCamera {
    /// Ground point `[x, z]` (world units) the game camera looks at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<[f32; 2]>,
    /// Tile `[x, z]` whose center the game camera looks at (instead of `target`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile: Option<[u32; 2]>,
    /// Distance between eye and target (world units).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance: Option<f32>,
    /// Direction from the target to the eye in top view, `atan2(x, z)` in degrees (as `yaw_deg` of the camera in
    /// the editor `state`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw_deg: Option<f32>,
    /// Pitch in degrees (angle of the eye above the target's ground plane).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch_deg: Option<f32>,
    /// Free camera on (it starts at the eye of the game camera) or off (the game camera shows the map).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free: Option<bool>,
}

impl EditorCamera {
    fn validate(&self) -> Result<(), String> {
        let Self {
            target,
            tile,
            distance,
            yaw_deg,
            pitch_deg,
            free,
        } = self;
        if target.is_none()
            && tile.is_none()
            && distance.is_none()
            && yaw_deg.is_none()
            && pitch_deg.is_none()
            && free.is_none()
        {
            return Err(
                "nothing to set: give target, tile, distance, yaw_deg, pitch_deg or free".into(),
            );
        }
        if target.is_some() && tile.is_some() {
            return Err("target and tile are mutually exclusive".into());
        }
        if let Some(target) = target {
            if target.iter().any(|v| !v.is_finite()) {
                return Err(format!(
                    "target = {target:?} invalid: finite numbers expected"
                ));
            }
            if target.iter().any(|&v| v < 0.0) {
                return Err(format!(
                    "target = {target:?} outside the map: coordinates start at 0"
                ));
            }
        }
        if let Some(tile) = tile.filter(|t| t.iter().any(|&v| v >= MAX_MAP_TILES)) {
            return Err(format!(
                "tile = {tile:?} outside the map: no map has more than {MAX_MAP_TILES} tiles along an edge"
            ));
        }
        if let Some(d) = distance.filter(|d| !(d.is_finite() && *d > 0.0)) {
            return Err(format!(
                "distance = {d} invalid: allowed a finite number > 0"
            ));
        }
        for (name, value) in [("yaw_deg", yaw_deg), ("pitch_deg", pitch_deg)] {
            if let Some(v) = value.filter(|v| !v.is_finite()) {
                return Err(format!("{name} = {v} invalid: finite number expected"));
            }
        }
        Ok(())
    }
}

/// Most steps one `editor_test_step` runs (1,000 game seconds).
pub const MAX_TEST_STEPS: u32 = 20_000;
/// Highest game speed of a test play (the keys of the game reach 0-19, `GameEngine_ChangeGameSpeed` `0x0042F050`).
pub const MAX_TEST_SPEED: u8 = 19;

/// A player slot 0-7.
fn check_slot(slot: Option<u8>) -> Result<(), String> {
    match slot {
        Some(slot) if slot > 7 => Err(format!("slot {slot} invalid: allowed 0 to 7")),
        _ => Ok(()),
    }
}

/// Checks the parameters of the `editor_*` commands that can be checked without the editor.
pub(crate) fn validate(command: &Command) -> Result<(), String> {
    match command {
        Command::EditorTestStart { slot, .. } => check_slot(*slot),
        Command::EditorTestStep { steps } if !(1..=MAX_TEST_STEPS).contains(steps) => Err(format!(
            "steps = {steps} invalid: allowed 1 to {MAX_TEST_STEPS}"
        )),
        Command::EditorTestSet {
            paused,
            speed,
            fog_off,
            slot,
        } => {
            if paused.is_none() && speed.is_none() && fog_off.is_none() && slot.is_none() {
                return Err("nothing to set: give paused, speed, fog_off or slot".into());
            }
            if let Some(speed) = speed.filter(|&s| s > MAX_TEST_SPEED) {
                return Err(format!(
                    "speed = {speed} invalid: allowed 0 to {MAX_TEST_SPEED}"
                ));
            }
            check_slot(*slot)
        }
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
        Command::EditorCamera(camera) => camera.validate(),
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
        round_trip(
            json!({"id": 7, "cmd": "editor_command",
                   "command": {"op": "duplicate_objects", "objects": [3, 4], "dx": 48.0, "dz": 48.0}}),
            Command::EditorCommand {
                command: json!({"op": "duplicate_objects", "objects": [3, 4], "dx": 48.0, "dz": 48.0}),
            },
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_command",
                   "command": {"op": "set_water", "level": -12.5, "max_alpha": 200, "use_texture": true}}),
            Command::EditorCommand {
                command: json!({"op": "set_water", "level": -12.5, "max_alpha": 200, "use_texture": true}),
            },
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_command",
                   "command": {"op": "set_steepness_limit", "limit": 0.7}}),
            Command::EditorCommand {
                command: json!({"op": "set_steepness_limit", "limit": 0.7}),
            },
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_command",
                   "command": {"op": "set_height_rect", "rect": [0, 0, 16, 8], "height": 42.5}}),
            Command::EditorCommand {
                command: json!({"op": "set_height_rect", "rect": [0, 0, 16, 8], "height": 42.5}),
            },
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_command",
                   "command": {"op": "brush_stroke", "tool": {"kind": "flatten", "height": 120.0},
                               "brush": {"radius": 3.0, "strength": 0.5, "falloff": 0.5},
                               "points": [[100.0, 200.0], [356.0, 200.0]]}}),
            Command::EditorCommand {
                command: json!({"op": "brush_stroke", "tool": {"kind": "flatten", "height": 120.0},
                                "brush": {"radius": 3.0, "strength": 0.5, "falloff": 0.5},
                                "points": [[100.0, 200.0], [356.0, 200.0]]}),
            },
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_command",
                   "command": {"op": "set_texture_rect", "rect": [0, 0, 15, 7], "guid": 12}}),
            Command::EditorCommand {
                command: json!({"op": "set_texture_rect", "rect": [0, 0, 15, 7], "guid": 12}),
            },
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_command",
                   "command": {"op": "brush_stroke", "tool": {"kind": "texture", "guid": 12},
                               "brush": {"radius": 2.0, "strength": 1.0, "falloff": 0.0},
                               "points": [[100.0, 200.0]]}}),
            Command::EditorCommand {
                command: json!({"op": "brush_stroke", "tool": {"kind": "texture", "guid": 12},
                                "brush": {"radius": 2.0, "strength": 1.0, "falloff": 0.0},
                                "points": [[100.0, 200.0]]}),
            },
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_query", "query": {"kind": "ground_textures"}}),
            Command::EditorQuery {
                query: json!({"kind": "ground_textures"}),
            },
        );
        for color in [json!(21), json!(null)] {
            round_trip(
                json!({"id": 7, "cmd": "editor_command",
                       "command": {"op": "set_tint_rect", "rect": [0, 0, 16, 8], "color": color}}),
                Command::EditorCommand {
                    command: json!({"op": "set_tint_rect", "rect": [0, 0, 16, 8], "color": color}),
                },
            );
            round_trip(
                json!({"id": 7, "cmd": "editor_command",
                       "command": {"op": "brush_stroke", "tool": {"kind": "tint", "color": color},
                                   "brush": {"radius": 2.0, "strength": 1.0, "falloff": 0.0},
                                   "points": [[100.0, 200.0]]}}),
                Command::EditorCommand {
                    command: json!({"op": "brush_stroke", "tool": {"kind": "tint", "color": color},
                                    "brush": {"radius": 2.0, "strength": 1.0, "falloff": 0.0},
                                    "points": [[100.0, 200.0]]}),
                },
            );
        }
        round_trip(
            json!({"id": 7, "cmd": "editor_query", "query": {"kind": "tint_colors"}}),
            Command::EditorQuery {
                query: json!({"kind": "tint_colors"}),
            },
        );
        for (name, mode) in [
            ("objects", EditorMode::Objects),
            ("terrain", EditorMode::Terrain),
            ("scenario", EditorMode::Scenario),
        ] {
            round_trip(
                json!({"id": 7, "cmd": "editor_mode", "mode": name}),
                Command::EditorMode { mode },
            );
        }
        round_trip(
            json!({"id": 7, "cmd": "editor_new_level",
                   "level": {"kind": "empty", "size": 128, "base_texture": 6, "height": 100.0,
                             "water_level": -10.0},
                   "discard": true}),
            Command::EditorNewLevel {
                level: NewLevelSpec::Empty {
                    size: 128,
                    base_texture: 6,
                    height: 100.0,
                    water_level: -10.0,
                },
                discard: true,
            },
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_new_level",
                   "level": {"kind": "random_map", "seed": "Islands", "size": 128, "terrain": 3,
                             "landscape": 4, "daytime": 1, "players": 4},
                   "discard": false}),
            Command::EditorNewLevel {
                level: NewLevelSpec::RandomMap {
                    seed: "Islands".into(),
                    size: 128,
                    terrain: 3,
                    landscape: 4,
                    daytime: 1,
                    players: 4,
                },
                discard: false,
            },
        );
        // A level without its kind or with a field of the wrong type is no request.
        for level in [
            json!({"size": 128}),
            json!({"kind": "flat", "size": 128}),
            json!({"kind": "empty", "size": "big", "base_texture": 6, "height": 0.0, "water_level": 0.0}),
            json!({"kind": "random_map", "seed": "Islands", "size": 128, "terrain": 3, "landscape": 4,
                   "daytime": 0}),
        ] {
            let line = json!({"id": 7, "cmd": "editor_new_level", "level": level});
            assert!(serde_json::from_value::<Request>(line).is_err(), "{level}");
        }
        round_trip(
            json!({"id": 7, "cmd": "editor_query", "query": {"kind": "random_map_choices"}}),
            Command::EditorQuery {
                query: json!({"kind": "random_map_choices"}),
            },
        );
        for walkability in [true, false] {
            round_trip(
                json!({"id": 7, "cmd": "editor_overlay", "walkability": walkability}),
                Command::EditorOverlay { walkability },
            );
        }
        for query in [
            json!({"kind": "terrain_at", "x": 1000.5, "z": 640.0}),
            json!({"kind": "terrain_raster", "rect": [0, 0, 63, 63]}),
            json!({"kind": "walkability", "rect": [10, 20, 30, 40]}),
            json!({"kind": "water"}),
        ] {
            round_trip(
                json!({"id": 7, "cmd": "editor_query", "query": query.clone()}),
                Command::EditorQuery { query },
            );
        }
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

    /// The commands of the test play: start (slot optional), steps, report, settings, end.
    #[test]
    fn test_play_commands_round_trip() {
        round_trip(
            json!({"id": 7, "cmd": "editor_test_start", "slot": 3, "paused": true}),
            Command::EditorTestStart {
                slot: Some(3),
                paused: true,
            },
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_test_start", "paused": false}),
            Command::EditorTestStart {
                slot: None,
                paused: false,
            },
        );
        // `paused` may be left out (default: the match runs).
        let request: Request =
            serde_json::from_value(json!({"id": 1, "cmd": "editor_test_start"})).unwrap();
        assert_eq!(
            request.command,
            Command::EditorTestStart {
                slot: None,
                paused: false
            }
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_test_step", "steps": 200}),
            Command::EditorTestStep { steps: 200 },
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_test_report"}),
            Command::EditorTestReport,
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_test_set", "paused": true, "speed": 15, "fog_off": true,
                   "slot": 1}),
            Command::EditorTestSet {
                paused: Some(true),
                speed: Some(15),
                fog_off: Some(true),
                slot: Some(1),
            },
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_test_set", "fog_off": false}),
            Command::EditorTestSet {
                paused: None,
                speed: None,
                fog_off: Some(false),
                slot: None,
            },
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_test_end"}),
            Command::EditorTestEnd,
        );
    }

    /// `editor_camera`: target as a ground point or a tile, distance, turn, pitch and the free camera, each optional.
    #[test]
    fn camera_command_round_trips() {
        round_trip(
            json!({"id": 7, "cmd": "editor_camera", "target": [1000.0, 2500.5], "distance": 18000.0,
                   "yaw_deg": -135.0, "pitch_deg": 40.0, "free": false}),
            Command::EditorCamera(EditorCamera {
                target: Some([1000.0, 2500.5]),
                tile: None,
                distance: Some(18000.0),
                yaw_deg: Some(-135.0),
                pitch_deg: Some(40.0),
                free: Some(false),
            }),
        );
        round_trip(
            json!({"id": 7, "cmd": "editor_camera", "tile": [12, 40]}),
            Command::EditorCamera(EditorCamera {
                tile: Some([12, 40]),
                ..EditorCamera::default()
            }),
        );
        // A tile is a pair of whole numbers from 0.
        for tile in [json!([-1, 3]), json!([1.5, 3]), json!([3])] {
            let line = json!({"id": 7, "cmd": "editor_camera", "tile": tile});
            assert!(serde_json::from_value::<Request>(line).is_err(), "{tile}");
        }
    }

    #[test]
    fn camera_command_is_checked_before_it_reaches_the_editor() {
        let camera = |c: EditorCamera| Command::EditorCamera(c);
        for ok in [
            EditorCamera {
                target: Some([0.0, 0.0]),
                ..EditorCamera::default()
            },
            EditorCamera {
                tile: Some([MAX_MAP_TILES - 1, 0]),
                ..EditorCamera::default()
            },
            EditorCamera {
                free: Some(true),
                ..EditorCamera::default()
            },
            EditorCamera {
                distance: Some(12000.0),
                yaw_deg: Some(400.0),
                pitch_deg: Some(-10.0),
                ..EditorCamera::default()
            },
        ] {
            assert_eq!(camera(ok.clone()).validate(), Ok(()), "{ok:?}");
        }
        let error = |c: EditorCamera| camera(c).validate().unwrap_err();
        assert!(error(EditorCamera::default()).contains("nothing to set"));
        assert!(
            error(EditorCamera {
                target: Some([10.0, 10.0]),
                tile: Some([1, 1]),
                ..EditorCamera::default()
            })
            .contains("mutually exclusive")
        );
        // Outside every map: below 0, or a tile past the largest map.
        let outside = error(EditorCamera {
            target: Some([-1.0, 500.0]),
            ..EditorCamera::default()
        });
        assert!(outside.contains("outside the map"), "{outside}");
        let outside = error(EditorCamera {
            tile: Some([3, MAX_MAP_TILES]),
            ..EditorCamera::default()
        });
        assert!(outside.contains("outside the map"), "{outside}");
        assert!(
            error(EditorCamera {
                target: Some([f32::NAN, 0.0]),
                ..EditorCamera::default()
            })
            .contains("target")
        );
        for distance in [0.0, -5.0, f32::INFINITY] {
            assert!(
                error(EditorCamera {
                    distance: Some(distance),
                    ..EditorCamera::default()
                })
                .contains("distance")
            );
        }
        assert!(
            error(EditorCamera {
                yaw_deg: Some(f32::NAN),
                ..EditorCamera::default()
            })
            .contains("yaw_deg")
        );
        assert!(
            error(EditorCamera {
                pitch_deg: Some(f32::INFINITY),
                ..EditorCamera::default()
            })
            .contains("pitch_deg")
        );
    }

    #[test]
    fn test_play_commands_are_checked_before_they_reach_the_editor() {
        let set = |paused, speed, fog_off, slot| Command::EditorTestSet {
            paused,
            speed,
            fog_off,
            slot,
        };
        for command in [
            Command::EditorTestStart {
                slot: Some(7),
                paused: false,
            },
            Command::EditorTestStep { steps: 1 },
            Command::EditorTestStep {
                steps: MAX_TEST_STEPS,
            },
            set(None, Some(0), None, None),
            set(None, Some(19), None, Some(0)),
            set(Some(false), None, None, None),
        ] {
            assert_eq!(command.validate(), Ok(()), "{command:?}");
        }
        let error = |command: Command| command.validate().unwrap_err();
        assert!(
            error(Command::EditorTestStart {
                slot: Some(8),
                paused: false
            })
            .contains("slot")
        );
        assert!(error(Command::EditorTestStep { steps: 0 }).contains("steps"));
        assert!(
            error(Command::EditorTestStep {
                steps: MAX_TEST_STEPS + 1
            })
            .contains("steps")
        );
        assert!(error(set(None, Some(20), None, None)).contains("speed"));
        assert!(error(set(None, None, None, Some(8))).contains("slot"));
        assert!(error(set(None, None, None, None)).contains("nothing"));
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
            Command::EditorNewLevel {
                level: NewLevelSpec::Empty {
                    size: 64,
                    base_texture: 5,
                    height: 0.0,
                    water_level: 0.0,
                },
                discard: false,
            },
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
