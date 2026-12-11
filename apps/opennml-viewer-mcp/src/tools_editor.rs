//! Tools `editor_*`: the level editor `opennml-editor` over its control channel (`docs/viewer-control.md`, section
//! "Editor (`editor_*`)"). Parameters and execution; the tool methods are in `tools.rs` after `viewer_log`.
//! Document commands and queries pass through as JSON, so commands and query kinds the editor learns later need no
//! new tool.

use opennml_control::{Command, EditorAnswer, EditorCamera, EditorMode};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

use crate::launch::{Profile, Program};
use crate::session::Session;

/// Entries per answer of the query kinds `objects` and `palette` when the agent gives no `limit` (a level has
/// thousands of objects, the palette some 500 types).
pub const OBJECTS_LIMIT: u64 = 200;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditorStartParams {
    /// Open this original level at start: game path of the .lvl, e.g.
    /// data/levels/multiplayer/[2players]-tintebariver.lvl (without level and own the dialog "Open level" shows)
    pub level: Option<String>,
    /// Open this own level from the user levels folder at start (base name)
    pub own: Option<String>,
    /// Further arguments for opennml-editor, e.g. ["--settings", "<folder>/Engine.ini", "--language", "en"]; the own
    /// levels lie in the folder levels next to the settings file
    #[serde(default)]
    pub args: Vec<String>,
    /// Build profile: release (default) or debug
    #[serde(default)]
    pub profile: Profile,
}

impl EditorStartParams {
    /// Command line of the editor (before `--control` and `--mute`, which the session adds).
    pub fn args(&self) -> Result<Vec<String>, String> {
        let mut args = Vec::new();
        match (&self.level, &self.own) {
            (Some(_), Some(_)) => return Err("level and own are mutually exclusive".into()),
            (Some(level), None) => args.extend(["--level".to_string(), level.clone()]),
            (None, Some(own)) => args.extend(["--own".to_string(), own.clone()]),
            (None, None) => {}
        }
        if !self.args.iter().any(|a| a == "--window-mode") {
            args.extend(["--window-mode".to_string(), "windowed".to_string()]);
        }
        args.extend(self.args.iter().cloned());
        Ok(args)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditorOpenParams {
    /// Original level: game path of the .lvl (e.g. data/levels/kampagne1/kamp1-1/kamp1-1.lvl)
    pub level: Option<String>,
    /// Own level: base name in the user levels folder
    pub own: Option<String>,
    /// Open even if the open level has unsaved changes (they are lost); default false = refuse
    #[serde(default)]
    pub discard: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditorNewLevelParams {
    /// How the level is made, an object with the field kind: {"kind": "empty", "size": 128, "base_texture": 5,
    /// "height": 100.0, "water_level": 0.0} (size 64, 128 or 256 tiles; base_texture = TEX_GUID from editor_query
    /// ground_textures on any level, the project of every level is the same; every grid point at height, the water
    /// at water_level). Light, fog, shadow and the other values of [TERRAIN] come from a typical original level; no
    /// players, no objects (editor_query check names what is missing for playing). Or the map of the game's random
    /// map generator: {"kind": "random_map", "seed": "Islands", "size": 128, "terrain": 3, "landscape": 4, "daytime":
    /// 0, "players": 4} (seed text 1-30 characters, the same values give the same level; terrain, landscape and
    /// daytime = index into the names of editor_query random_map_choices; players 2 to 2/4/8 for 64/128/256 tiles)
    /// with heights, ground textures, objects, one player and start position per slot, light and shadow of the time
    /// of day.
    pub level: Value,
    /// Create even if the open level has unsaved changes (they are lost); default false = refuse
    #[serde(default)]
    pub discard: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditorQueryParams {
    /// Object with the field kind and the parameters of the kind: {"kind": "editor"} (title, open dialog, status
    /// line, selection, free_camera, camera_target = point the game camera looks at, camera = {distance, pitch_deg,
    /// yaw_deg, target, eye} of the game camera as editor_camera sets it, active_owner = owner of placed
    /// objects 0-7 or 8 neutral, placing = {guid, name, rotation} of the type waiting to be placed or null, mode =
    /// editor mode objects/terrain, tool = raise_lower/smooth/flatten/texture/tint, brush = {radius, strength,
    /// falloff}, texture = TEX_GUID chosen for the texture brush or null, tint = COLOR_GUID chosen for the tint
    /// brush or null for no tint, pipette = true while a click takes a tile's texture or a grid point's tint,
    /// stroke = {tool, points} of a brush stroke being dragged or null, walkability_overlay = the overlay is on,
    /// level_size = {tiles, world}),
    /// {"kind": "document"} (origin,
    /// name, modified, next undo and redo, counts, files),
    /// {"kind": "objects", "ids": [..], "guid": 4200, "area": [x0, z0, x1, z1], "limit": 200} (objects in file order
    /// with id, guid, type_name, position [x, y, z], rotation_y in radians, owner 0-7 or 8 neutral, script_name;
    /// total = number found; without limit at most 200), {"kind": "players"} (slot, name, nation, kind 0 human,
    /// 1 AI, 2 passive AI, resources, start_position), {"kind": "level_defaults"} (resources, season),
    /// {"kind": "palette", "nation": "SPA", "category": "...", "name": "palme", "entry": "object", "limit": 200}
    /// (types to place; without limit at most 200), {"kind": "catalog", "guid": 1001} (properties of a type),
    /// {"kind": "properties", "id": 3} (properties of an object), {"kind": "check"} (the check of the working state:
    /// errors, warnings, findings with severity, kind, args, object, slot and message; errors block the test play),
    /// {"kind": "terrain_at", "x": 1000.0, "z": 640.0} (height, tile [x, z] with texture = TEX_GUID, texture_name and
    /// walkability, the nearest grid_point [x, z] with its tint = COLOR_GUID or null),
    /// {"kind": "terrain_raster", "rect": [x0, z0, x1, z1]} (tiles inclusive, at most 4096: textures per tile, heights
    /// and tints of the grid points x0..=x1+1, z0..=z1+1; rows along z), {"kind": "walkability", "rect": [x0, z0, x1,
    /// z1]} (tiles inclusive, at most 16384: rows of one letter per tile, legend . walkable, ^ steep, ~ shallow
    /// water, = deep water, x not buildable, counts per class), {"kind": "water"} (the set_water fields and
    /// steepness_limit),
    /// {"kind": "ground_textures"} (the ground textures of the project: guid, name, group, bits, palette; the palette
    /// ones first, by name),
    /// {"kind": "tint_colors"} (the colors of the project for tints: guid, name, rgb, by guid),
    /// {"kind": "random_map_choices"} (no level needed: terrains, landscapes, daytimes = names in index order for
    /// editor_new_level random_map, sizes = [{size, max_players}]).
    /// An unknown kind is an error that names all kinds the editor knows.
    pub query: Value,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditorCommandParams {
    /// Document command, one step of the history like a change in the surface (undo there with Ctrl+Z): {"op":
    /// "move_objects", "objects": [{"id": 3, "x": 192.0, "z": 64.0}]} (ground position; the height follows the
    /// terrain), {"op": "rotate_objects", "objects": [{"id": 3, "rotation_y": 1.57}]} (radians about the vertical axis;
    /// an optional "position": [x, z] moves the object along), {"op": "delete_objects", "objects": [3, 4]}, {"op":
    /// "duplicate_objects", "objects": [3, 4], "dx": 48.0, "dz": 48.0} (copies on the ground, without script names; no
    /// start positions; changed names the copies after the originals), {"op": "place_object", "guid": 3636, "x": ..,
    /// "z": .., "rotation_y": 0.0, "owner": 8}, {"op": "set_start_position", "slot": 0, "x": .., "z": ..}, {"op":
    /// "set_object_property", "objects": [3], "property": 14, "value": "500"}, reset_object_property, set_owner,
    /// add_player, remove_player, set_player, set_start_resource, set_level_resource, set_season, {"op": "set_water",
    /// "level": -10.0} (any of level, max_depth, min_alpha, max_alpha, use_texture, base_texture, refraction_texture,
    /// texture_tiling; ships on the water go along with the level), {"op": "set_steepness_limit", "limit": 0.7}, {"op":
    /// "set_height_rect", "rect": [x0, z0, x1, z1], "height": 120.0} (grid points, inclusive; objects on the terrain
    /// follow it), {"op": "set_texture_rect", "rect": [x0, z0, x1, z1], "guid": 12} (tiles, inclusive; guid from
    /// editor_query ground_textures), {"op": "set_tint_rect", "rect": [x0, z0, x1, z1], "color": 21} (grid points,
    /// inclusive; color from editor_query tint_colors, null removes the tint), {"op": "brush_stroke", "tool": {"kind":
    /// "raise"}, "brush": {"radius": 3.0, "strength": 0.5, "falloff": 0.5}, "points": [[x, z], ...]} (tool kinds raise,
    /// lower, smooth, flatten with "height", texture with "guid": paints every tile whose center the brush covers, tint
    /// with "color" (or null): tints every grid point the brush covers; radius in tiles; stamped every quarter radius
    /// along the points) (docs/viewer-control.md). An unknown op is an error that names all commands the editor knows.
    pub command: Value,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditorSaveParams {
    /// Save as own level of this name (letters A-Z, digits, - and _); without it an own level is saved under its
    /// name (an original level always needs a name)
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditorScreenshotParams {
    /// Longest side of the PNG in pixels (default 1280, 0 = full size); the checksum always refers to the full image
    pub max_size: Option<u32>,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AnswerParam {
    /// Save, then close (an original level opens "Save level as" first)
    Save,
    /// Close without saving
    Discard,
    /// Close the warning (and the dialogs "Open level" and "Save level as"), the editor stays open
    Cancel,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditorCloseParams {
    /// Without answer: request closing like the close button of the window (with unsaved changes the warning shows,
    /// result dialog "unsaved"). With answer: answer that warning.
    pub answer: Option<AnswerParam>,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModeParam {
    /// Placing, selecting and moving objects
    Objects,
    /// Shaping the terrain with brushes (clicks hit no objects)
    Terrain,
    /// Locked: comes later (an error)
    Scenario,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditorModeParams {
    /// The editor mode to switch to
    pub mode: ModeParam,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditorOverlayParams {
    /// Show the overlay walkability (tiles colored as walkable, steep, shallow water, deep water, not buildable)
    pub walkability: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditorCameraParams {
    /// Ground point [x, z] in world units for the game camera to look at (0 to level_size.world of editor_query
    /// editor); not together with tile
    pub target: Option<[f32; 2]>,
    /// Tile [x, z] whose center the game camera looks at (0 to level_size.tiles - 1); not together with target
    pub tile: Option<[u32; 2]>,
    /// Distance between eye and target in world units (the game camera allows 11000 to 30000 with the shipped
    /// camerasetup.ini; the start pose is about 18450)
    pub distance: Option<f32>,
    /// Turn: direction from the target to the eye in top view, atan2(x, z) in degrees (the start pose is about -136:
    /// eye toward -x and -z)
    pub yaw_deg: Option<f32>,
    /// Pitch in degrees, the angle of the eye above the ground plane of the target (the game camera allows 20 to 80
    /// with the shipped camerasetup.ini; the start pose is about 38.5)
    pub pitch_deg: Option<f32>,
    /// Free camera (F2) on: it starts at the eye of the game camera; off: the game camera shows the map again
    pub free: Option<bool>,
}

/// The control command of `editor_camera`.
pub fn camera_command(p: &EditorCameraParams) -> Command {
    Command::EditorCamera(EditorCamera {
        target: p.target,
        tile: p.tile,
        distance: p.distance,
        yaw_deg: p.yaw_deg,
        pitch_deg: p.pitch_deg,
        free: p.free,
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditorTestStartParams {
    /// Player slot 0-7 to play (default: the first human player of the level); the other slots follow their type
    pub slot: Option<u8>,
    /// Start paused at step 0 (default false: the match runs in real time in the window)
    #[serde(default)]
    pub paused: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditorTestStepParams {
    /// Simulation steps to run without input (1 to 20000; 20 steps = 1 game second), also while paused
    pub steps: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditorTestSetParams {
    /// Pause the test play (true) or let it run (false)
    pub paused: Option<bool>,
    /// Game speed 0-19 (10 = normal)
    pub speed: Option<u8>,
    /// Fog of war off (true) or on (false)
    pub fog_off: Option<bool>,
    /// Play this occupied slot from now on (view, selection and commands; its control stays as it is)
    pub slot: Option<u8>,
}

/// The control command of `editor_test_set`.
pub fn test_set_command(p: &EditorTestSetParams) -> Command {
    Command::EditorTestSet {
        paused: p.paused,
        speed: p.speed,
        fog_off: p.fog_off,
        slot: p.slot,
    }
}

/// The control command of `editor_open`.
pub fn open_command(p: &EditorOpenParams) -> Command {
    Command::EditorOpen {
        level: p.level.clone(),
        own: p.own.clone(),
        discard: p.discard,
    }
}

/// The control command of `editor_new_level`; an error if `level` is no new level of the protocol.
pub fn new_level_command(p: &EditorNewLevelParams) -> Result<Command, String> {
    let level = serde_json::from_value(p.level.clone()).map_err(|e| format!("level: {e}"))?;
    Ok(Command::EditorNewLevel {
        level,
        discard: p.discard,
    })
}

/// The control command of `editor_query`; the kinds `objects` and `palette` get [`OBJECTS_LIMIT`] if they have no
/// limit.
pub fn query_command(p: &EditorQueryParams) -> Command {
    let mut query = p.query.clone();
    if matches!(
        query.get("kind").and_then(Value::as_str),
        Some("objects" | "palette")
    ) && let Some(fields) = query.as_object_mut()
    {
        fields.entry("limit").or_insert(Value::from(OBJECTS_LIMIT));
    }
    Command::EditorQuery { query }
}

/// The control command of `editor_close`.
pub fn close_command(p: &EditorCloseParams) -> Command {
    match p.answer {
        None => Command::EditorClose,
        Some(answer) => Command::EditorDialog {
            answer: match answer {
                AnswerParam::Save => EditorAnswer::Save,
                AnswerParam::Discard => EditorAnswer::Discard,
                AnswerParam::Cancel => EditorAnswer::Cancel,
            },
        },
    }
}

/// The control command of `editor_mode`.
pub fn mode_command(p: &EditorModeParams) -> Command {
    let mode = match p.mode {
        ModeParam::Objects => EditorMode::Objects,
        ModeParam::Terrain => EditorMode::Terrain,
        ModeParam::Scenario => EditorMode::Scenario,
    };
    Command::EditorMode { mode }
}

/// Starts `opennml-editor` with a control channel (no `--paused`: the editor has no clock to stop).
pub async fn start(session: &mut Session, p: &EditorStartParams) -> Result<String, String> {
    let args = p.args()?;
    session
        .start(args, Program::Editor, p.profile, false, false)
        .await
}

/// Sends `command` (checked first) and gives the response as indented JSON.
pub async fn run(session: &mut Session, command: Command) -> Result<String, String> {
    command.validate()?;
    let value = session.command(command).await?;
    serde_json::to_string_pretty(&value).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn start_arguments_open_the_level_in_a_window() {
        let p: EditorStartParams = serde_json::from_value(json!({
            "level": "data/levels/multiplayer/[2players]-tintebariver.lvl",
            "args": ["--settings", "settings/Engine.ini"]
        }))
        .unwrap();
        assert_eq!(
            p.args().unwrap(),
            [
                "--level",
                "data/levels/multiplayer/[2players]-tintebariver.lvl",
                "--window-mode",
                "windowed",
                "--settings",
                "settings/Engine.ini"
            ]
        );
        let p: EditorStartParams = serde_json::from_value(
            json!({"own": "My_Map", "args": ["--window-mode", "borderless"]}),
        )
        .unwrap();
        assert_eq!(
            p.args().unwrap(),
            ["--own", "My_Map", "--window-mode", "borderless"]
        );
        let both: EditorStartParams =
            serde_json::from_value(json!({"own": "a", "level": "b"})).unwrap();
        assert!(both.args().is_err());
    }

    #[test]
    fn parameters_map_to_editor_commands() {
        let open: EditorOpenParams = serde_json::from_value(json!({"own": "My_Map"})).unwrap();
        assert_eq!(
            open_command(&open),
            Command::EditorOpen {
                level: None,
                own: Some("My_Map".into()),
                discard: false
            }
        );
        let level = json!({"kind": "empty", "size": 64, "base_texture": 5, "height": 0.0, "water_level": 0.0});
        let new: EditorNewLevelParams =
            serde_json::from_value(json!({"level": level.clone()})).unwrap();
        assert_eq!(
            new_level_command(&new),
            Ok(Command::EditorNewLevel {
                level: opennml_control::NewLevelSpec::Empty {
                    size: 64,
                    base_texture: 5,
                    height: 0.0,
                    water_level: 0.0
                },
                discard: false
            })
        );
        let unknown: EditorNewLevelParams =
            serde_json::from_value(json!({"level": {"kind": "flat", "size": 64}})).unwrap();
        assert!(new_level_command(&unknown).unwrap_err().contains("flat"));
        // Objects get a limit unless the agent gives one; other kinds pass through unchanged.
        let objects: EditorQueryParams =
            serde_json::from_value(json!({"query": {"kind": "objects", "guid": 4200}})).unwrap();
        assert_eq!(
            query_command(&objects),
            Command::EditorQuery {
                query: json!({"kind": "objects", "guid": 4200, "limit": 200})
            }
        );
        let all: EditorQueryParams =
            serde_json::from_value(json!({"query": {"kind": "objects", "limit": 5000}})).unwrap();
        assert_eq!(
            query_command(&all),
            Command::EditorQuery {
                query: json!({"kind": "objects", "limit": 5000})
            }
        );
        let palette: EditorQueryParams =
            serde_json::from_value(json!({"query": {"kind": "palette", "nation": "SPA"}})).unwrap();
        assert_eq!(
            query_command(&palette),
            Command::EditorQuery {
                query: json!({"kind": "palette", "nation": "SPA", "limit": 200})
            }
        );
        let catalog: EditorQueryParams =
            serde_json::from_value(json!({"query": {"kind": "catalog", "guid": 1001}})).unwrap();
        assert_eq!(
            query_command(&catalog),
            Command::EditorQuery {
                query: json!({"kind": "catalog", "guid": 1001})
            }
        );
        let mode: EditorModeParams = serde_json::from_value(json!({"mode": "scenario"})).unwrap();
        assert_eq!(
            mode_command(&mode),
            Command::EditorMode {
                mode: EditorMode::Scenario
            }
        );
        let close: EditorCloseParams = serde_json::from_value(json!({})).unwrap();
        assert_eq!(close_command(&close), Command::EditorClose);
        let cancel: EditorCloseParams =
            serde_json::from_value(json!({"answer": "cancel"})).unwrap();
        assert_eq!(
            close_command(&cancel),
            Command::EditorDialog {
                answer: EditorAnswer::Cancel
            }
        );
    }
}
