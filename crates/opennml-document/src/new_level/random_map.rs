//! A new level from the random map generator of the game (`opennml_randommap`): the generated map becomes an own
//! level that the game loads like any other and the editor edits freely.
//!
//! What the file set holds:
//! - `[TERRAIN]` as the map script makes it (size, terrain light of the time of day, water of the landscape,
//!   steepness limit), the height of every grid point and the ground texture of every tile as the generator gives
//!   them. A tile whose drawn texture the project file lacks keeps the texture number the generator leaves there
//!   (D-335), as the game's random map does.
//! - Object light and shadow of the time of day from the map script (`ObjectLight`, `ShadowLight` of its light
//!   include), the values the game uses for random maps; a script without such a block gets the defaults of a new
//!   level. Random maps have no `[FOG]`: the block holds black and no range, so the camera's own fog range applies
//!   as without one (the game draws no fog anyway, D-19).
//! - One player per slot up to the player count with the defaults of "add player" (named "Player n", the first
//!   nation, human) and empty `[CONFIGDATA]` and `[UPGRADES]`: the defaults of `default.dat` apply, as on a random map,
//!   which has no `.lvl`.
//! - Every generated object in placement order, standing on the ground as placing puts it. The start object of a
//!   player slot (`TOWN_CENTER`, [`START_POSITION_GUID`], owner = slot) is the slot's start position; a slot whose
//!   start object the generator could not place (D-339) starts at the center of its player area.
//! - The amounts the game gives at the start of a random map match with the setting "resources" at its first stage
//!   ("from the map", W-6), from `resourcenconfig.ini`: deposits get their amount as an object property, the level
//!   its starting resources. A saved level has no setting of its own, so this keeps the amounts of the random map.
//! - Season and time of day: winter for the landscape `WINTER`, night for the time of day `NIGHT`.

use std::collections::BTreeMap;

use opennml_formats::gifcon::{RESOURCE_CONFIG_PATH, ResourceConfig, parse_resource_config};
use opennml_formats::text::decode_cp1252;
use opennml_formats::wld::FogParams;
use opennml_randommap::{RandomMapSpec, load_types};
use opennml_rda::{Vfs, normalize_path};
use opennml_ui::own_texts;
use serde::{Deserialize, Serialize};

use super::{
    LevelValues, NewLevelError, PROJECT_FILE, SIZES, START_RESOURCES, TILE_SIZE, object_light,
    shadow,
};
use crate::command::{Command, CommandError, Resource, START_POSITION_GUID, Season};
use crate::document::Document;

/// Longest seed text: the input field of the game's menu `RANDOMMAP` (`size 30`).
pub const MAX_SEED_LENGTH: usize = 30;

/// Own text "Player %s", the name "add player" gives (`%s` = slot + 1).
const PLAYER_NAME: i32 = 99_418;

/// Game mode of the generator: `NORMAL` (no King of the Hill flags).
const GAME_TYPE: usize = 0;

/// Stage of the setting "resources" whose amounts the level keeps: "from the map".
const RESOURCE_STAGE: usize = 0;

/// The menu values of a random map. Serialized as the control channel takes it:
/// `{"kind": "random_map", "seed": "Islands", "size": 128, "terrain": 3, "landscape": 4, "daytime": 0, "players": 4}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RandomMapLevel {
    /// Seed text, 1 to [`MAX_SEED_LENGTH`] characters: the same text gives the same map.
    pub seed: String,
    /// Tiles along each edge, one of [`SIZES`].
    pub size: u32,
    /// Map type: index into the map types of `randommaptypes.ini` (continental, flatland, Highland, Islands, Lakes,
    /// Rivers in the shipped file).
    pub terrain: usize,
    /// Landscape: index into its landscapes (Caribbean, prairie, desert, winter, meadow).
    pub landscape: usize,
    /// Time of day: index into its times of day (day, night).
    pub daytime: usize,
    /// Players, 2 to [`max_players`] of the size.
    pub players: u32,
}

/// Highest player count of a map of `size` tiles, as the game's menu offers it: 2, 4, 8 for 64, 128, 256.
pub fn max_players(size: u32) -> u32 {
    match size {
        0..=64 => 2,
        65..=128 => 4,
        _ => 8,
    }
}

impl RandomMapLevel {
    /// Checks size, seed text and player count (the indexes are checked against the map types).
    pub(super) fn check(&self) -> Result<(), CommandError> {
        let invalid = |field: &str, value: String, allowed: String| {
            Err(CommandError::InvalidTerrainValue {
                field: field.into(),
                value,
                allowed,
            })
        };
        if !SIZES.contains(&self.size) {
            return invalid(
                "size",
                self.size.to_string(),
                SIZES.map(|s| s.to_string()).join(", "),
            );
        }
        let length = self.seed.chars().count();
        if length == 0 || length > MAX_SEED_LENGTH || self.seed.contains('\0') {
            return invalid(
                "seed",
                format!("\"{}\"", self.seed),
                format!("1-{MAX_SEED_LENGTH} characters"),
            );
        }
        let max = max_players(self.size);
        if !(2..=max).contains(&self.players) {
            return invalid("players", self.players.to_string(), format!("2-{max}"));
        }
        Ok(())
    }

    /// The description the generator takes.
    fn spec(&self) -> RandomMapSpec {
        RandomMapSpec {
            seed_text: self.seed.clone(),
            size: SIZES.iter().position(|&s| s == self.size).unwrap_or(0) as i32,
            players: self.players as i32,
            terrain: self.terrain,
            landscape: self.landscape,
            daytime: self.daytime,
            game_type: GAME_TYPE,
        }
    }
}

/// An object of the generator.
struct Generated {
    guid: u32,
    x: f32,
    z: f32,
    rotation_y: f32,
    owner: i32,
}

/// What goes into the level after its terrain: players, start positions, objects, amounts of the deposits.
pub(super) struct Content {
    names: Vec<String>,
    objects: Vec<Generated>,
    /// Center of the player area of each slot (world position).
    areas: Vec<[f32; 2]>,
    /// Amount property of the deposits by type: (`CONFIG_GUID`, amount).
    deposits: BTreeMap<u32, (u32, i32)>,
}

/// Runs the generator for `level` (checked) and gives the values of the level and what goes into it.
pub(super) fn generate(
    vfs: &Vfs,
    level: &RandomMapLevel,
) -> Result<(LevelValues, Content), NewLevelError> {
    let load = |e: anyhow::Error| NewLevelError::Load(format!("{e:#}"));
    let types = load_types(vfs).map_err(load)?;
    for (field, index, count) in [
        ("terrain", level.terrain, types.map_scripts.len()),
        ("landscape", level.landscape, types.landscape_types.len()),
        ("daytime", level.daytime, types.daytime_types.len()),
    ] {
        if index >= count {
            return Err(NewLevelError::Invalid(CommandError::InvalidTerrainValue {
                field: field.into(),
                value: index.to_string(),
                allowed: format!("0-{}", count.saturating_sub(1)),
            }));
        }
    }
    let map = opennml_randommap::generate(vfs, &types, &level.spec()).map_err(load)?;
    let script_project = map.script.project_file.as_deref().unwrap_or_default();
    if normalize_path(script_project) != normalize_path(PROJECT_FILE) {
        return Err(NewLevelError::Load(format!(
            "the map script {} names the project file \"{script_project}\", a new level has \"{PROJECT_FILE}\"",
            map.script_path
        )));
    }
    let config = vfs
        .read(RESOURCE_CONFIG_PATH)
        .map(|bytes| parse_resource_config(&decode_cp1252(&bytes)))
        .map_err(|e| NewLevelError::Load(format!("{RESOURCE_CONFIG_PATH}: {e}")))?;
    let word = |list: &[String], index: usize| list[index].trim().to_ascii_uppercase();
    let winter = word(&types.landscape_types, level.landscape) == "WINTER";
    let night = word(&types.daytime_types, level.daytime) == "NIGHT";
    let season = match (winter, night) {
        (false, false) => Season::SummerDay,
        (false, true) => Season::SummerNight,
        (true, false) => Season::WinterDay,
        (true, true) => Season::WinterNight,
    };
    let values = LevelValues {
        terrain: map.terrain.clone(),
        heights: map.heights.clone(),
        tiles: map.tiles.clone(),
        light: map.script.object_light.clone().unwrap_or_else(object_light),
        shadow: map.script.shadow.clone().unwrap_or_else(shadow),
        fog: FogParams {
            color: [0; 3],
            start: None,
            end: None,
        },
        resources: start_resources(&config),
        season,
    };
    let version = own_texts::language(vfs);
    let names = (1..=level.players)
        .map(|n| {
            let n = n.to_string();
            own_texts::text(PLAYER_NAME, version)
                .map_or_else(|| format!("Player {n}"), |t| own_texts::fill(t, &[&n]))
        })
        .collect();
    let tile = TILE_SIZE as f32;
    let content = Content {
        names,
        objects: map
            .objects
            .iter()
            .map(|o| Generated {
                guid: o.guid,
                x: o.position[0],
                z: o.position[2],
                rotation_y: o.rotation_y,
                owner: o.owner,
            })
            .collect(),
        areas: map
            .player_areas
            .iter()
            .take(level.players as usize)
            .map(|a| [a.cx as f32 * tile, a.cz as f32 * tile])
            .collect(),
        deposits: deposits(&config),
    };
    Ok((values, content))
}

/// Starting resources of the first stage of `resourcenconfig.ini` in the order of [`Resource::ALL`]; there the
/// resource index is 0 gold, 1 wood, 2 food. A resource without a record keeps the default of a new level.
fn start_resources(config: &ResourceConfig) -> [i32; 3] {
    let mut amounts = [START_RESOURCES; 3];
    for record in config.start_records() {
        let resource = match record.config_guid {
            0 => Resource::Gold,
            1 => Resource::Wood,
            2 => Resource::Food,
            _ => continue,
        };
        if let Some(i) = Resource::ALL.iter().position(|&r| r == resource) {
            amounts[i] = record.values[RESOURCE_STAGE];
        }
    }
    amounts
}

/// Amount property and amount of the first stage per deposit type of `resourcenconfig.ini`.
fn deposits(config: &ResourceConfig) -> BTreeMap<u32, (u32, i32)> {
    config
        .objects
        .keys()
        .filter_map(|&guid| {
            let record = config.object_record(guid)?;
            Some((
                u32::try_from(guid).ok()?,
                (
                    u32::try_from(record.config_guid).ok()?,
                    record.values[RESOURCE_STAGE],
                ),
            ))
        })
        .collect()
}

impl Content {
    /// Puts players, objects, start positions and deposit amounts into `doc` (no history step).
    pub(super) fn place(self, doc: &mut Document) -> Result<(), NewLevelError> {
        let build = |doc: &mut Document, command: Command| {
            doc.build(&command)
                .map_err(|e| NewLevelError::Load(format!("random map: {command:?}: {e}")))
        };
        let players = self.names.len() as i32;
        for (slot, name) in (0..).zip(self.names) {
            let command = Command::add_player(slot, name, doc.players().last());
            build(doc, command)?;
        }
        for o in self.objects {
            let command = if o.guid == START_POSITION_GUID {
                if !(0..players).contains(&o.owner) {
                    continue;
                }
                Command::SetStartPosition {
                    slot: o.owner,
                    x: o.x,
                    z: o.z,
                }
            } else {
                Command::PlaceObject {
                    guid: o.guid,
                    x: o.x,
                    z: o.z,
                    rotation_y: o.rotation_y,
                    owner: o.owner,
                }
            };
            build(doc, command)?;
        }
        // D-339: a start object the generator could not place.
        for (slot, [x, z]) in (0..).zip(self.areas) {
            if doc.start_position(slot).is_none() {
                build(doc, Command::SetStartPosition { slot, x, z })?;
            }
        }
        for (guid, (property, amount)) in self.deposits {
            let objects: Vec<_> = doc
                .objects()
                .into_iter()
                .filter(|o| o.guid == guid)
                .map(|o| o.id)
                .collect();
            if !objects.is_empty() {
                let command = Command::SetObjectProperty {
                    objects,
                    property,
                    value: amount.to_string(),
                };
                build(doc, command)?;
            }
        }
        Ok(())
    }
}

/// What a random map can be made of on an installation, from `randommaptypes.ini`: the names of the map types (file
/// stem of the map script, `Islands`), the landscape words (`CARIBBEAN`) and the time-of-day words (`DAY`), each list
/// in file order, so the index of a name is its value in [`RandomMapLevel`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RandomMapChoices {
    pub terrains: Vec<String>,
    pub landscapes: Vec<String>,
    pub daytimes: Vec<String>,
}

/// The [`RandomMapChoices`] of the installation `vfs`.
pub fn random_map_choices(vfs: &Vfs) -> Result<RandomMapChoices, NewLevelError> {
    let types = load_types(vfs).map_err(|e| NewLevelError::Load(format!("{e:#}")))?;
    let words = |list: &[String]| list.iter().map(|w| w.trim().to_string()).collect();
    Ok(RandomMapChoices {
        terrains: types
            .map_scripts
            .iter()
            .map(|path| {
                let file = path.trim().rsplit(['/', '\\']).next().unwrap_or_default();
                file.rsplit_once('.')
                    .map_or(file, |(stem, _)| stem)
                    .to_string()
            })
            .collect(),
        landscapes: words(&types.landscape_types),
        daytimes: words(&types.daytime_types),
    })
}
