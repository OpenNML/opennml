//! A new level made from values instead of files ([`Document::new_level`]).
//!
//! The level has no name yet ([`crate::Origin::New`]): the first save needs one and makes it an own level in the user
//! levels folder. Everything a new level does not ask for comes from fixed defaults, the values of a typical original
//! level: `[2players]-battlebeach`, whose values are the most frequent ones of the shipped levels for nearly every key
//! (terrain light direction and intensity, water textures, depth and alpha, object light, shadow intensity, fog; the
//! public format documentation `docs/formats/wld.md` lists them). Like every multiplayer map it has no cameras, the
//! project file of every shipped level and starting resources of 1000 each in summer by day.
//!
//! [`LevelValues`] builds the file models of a level from heights per grid point and textures per tile. An empty level
//! ([`EmptyLevel`]) takes the defaults; a level from a random map ([`RandomMapLevel`], module `random_map`) takes
//! terrain, light and amounts from the game's random map generator and its data and keeps the defaults only where
//! those have no value.

use std::collections::BTreeMap;

use opennml_formats::hlm::{Heightmap, HlmFile, HlmPoint};
use opennml_formats::lvl::{ConfigEntry, LvlFile};
use opennml_formats::prj::{Project, ProjectTexture};
use opennml_formats::tlm::TextureMap;
use opennml_formats::wld::{FogParams, ObjectLight, ShadowParams, TerrainParams, WldFile};
use opennml_world::terrain::Terrain;
use serde::{Deserialize, Serialize};

use crate::command::{CommandError, Resource, Season};
use crate::document::Document;

mod random_map;

pub use random_map::{
    MAX_SEED_LENGTH, RandomMapChoices, RandomMapLevel, max_players, random_map_choices,
};

/// Edge lengths of a new map in tiles (square maps, as every shipped map).
pub const SIZES: [u32; 3] = [64, 128, 256];

/// Edge length of a tile in world units (all shipped levels).
pub const TILE_SIZE: u32 = 128;

/// `PROJECT_FILE` of a new level: the project file of every shipped level.
pub const PROJECT_FILE: &str = r"Data\Projects\nml-wiese.prj";

/// Starting resources (wood, food, gold) of a new level.
pub const START_RESOURCES: i32 = 1000;

/// Season and time of day of a new level.
pub const SEASON: Season = Season::SummerDay;

/// How a new level is made. Serialized with the field `kind`, as the control channel takes it
/// (`{"kind": "empty", "size": 128, ...}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NewLevel {
    /// A flat map of one ground texture, without players and objects.
    Empty(EmptyLevel),
    /// The map the random map generator of the game makes from a seed text and the menu values, with its objects, a
    /// player and a start position per player slot ([`RandomMapLevel`]).
    RandomMap(RandomMapLevel),
}

/// Values of an empty new level.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EmptyLevel {
    /// Tiles along each edge, one of [`SIZES`].
    pub size: u32,
    /// Ground texture of every tile (`TEX_GUID` of the project file).
    pub base_texture: u32,
    /// Height of every grid point.
    pub height: f32,
    /// `WATER_LEVEL`.
    pub water_level: f32,
}

/// Why no new level was made.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum NewLevelError {
    /// A value the level does not take.
    #[error(transparent)]
    Invalid(CommandError),
    /// The game data needed for a level (project file, type data) could not be read.
    #[error("{0}")]
    Load(String),
}

/// `[TERRAIN]` of a new level of `size` tiles with `water_level`; every other value from the typical original level.
pub fn terrain_params(size: u32, water_level: f32) -> TerrainParams {
    TerrainParams {
        dim_x: size,
        dim_z: size,
        size_x: TILE_SIZE as f32,
        size_z: TILE_SIZE as f32,
        light_position: [800.0, 400.0, -1300.0],
        light_color: [255, 241, 193],
        light_intensity: 20,
        water_level,
        water_use_texture: true,
        water_base_texture: 34,
        water_refraction_texture: 35,
        water_texture_tiling: 8,
        water_max_depth: 500,
        water_min_alpha: 0,
        water_max_alpha: 250,
        path_normal: 0.7,
        chunk_size: 16,
        texture_base_size: [8, 8],
        texture_alpha_size: [32, 32],
        texture_tiling: 4,
    }
}

/// `[LIGHT]` of a new level.
pub fn object_light() -> ObjectLight {
    ObjectLight {
        position: [800.0, 400.0, -1300.0],
        color: [255, 241, 193],
        intensity: 40,
    }
}

/// `[SHADOW]` of a new level.
pub fn shadow() -> ShadowParams {
    ShadowParams {
        light_position: [400.0, 1300.0, -400.0],
        intensity: 128,
    }
}

/// `[FOG]` of a new level.
pub fn fog() -> FogParams {
    FogParams {
        color: [0, 0, 0],
        start: Some(2000.0),
        end: Some(2500.0),
    }
}

/// The values a level is built from: `[TERRAIN]`, the height of every grid point (`(DIM_X + 1) * (DIM_Z + 1)`, row
/// by row, `z` outer) and the ground texture of every tile (`DIM_X * DIM_Z`, the same order), light, shadow, fog and
/// the level defaults. No players, no objects.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LevelValues {
    pub terrain: TerrainParams,
    pub heights: Vec<f32>,
    pub tiles: Vec<u32>,
    pub light: ObjectLight,
    pub shadow: ShadowParams,
    pub fog: FogParams,
    /// Starting resources in the order of [`Resource::ALL`].
    pub resources: [i32; 3],
    pub season: Season,
}

/// The file models of a level, and `[TERRAIN]` as the `.wld` gives it.
pub(crate) struct LevelModels {
    pub lvl: LvlFile,
    pub wld: WldFile,
    pub hlm: HlmFile,
    pub tlm: TextureMap,
    pub params: TerrainParams,
}

impl LevelValues {
    /// The values of an empty level, checked against `project`.
    fn empty(level: &EmptyLevel, project: &Project) -> Result<Self, CommandError> {
        if !SIZES.contains(&level.size) {
            return Err(CommandError::InvalidTerrainValue {
                field: "size".into(),
                value: level.size.to_string(),
                allowed: SIZES.map(|s| s.to_string()).join(", "),
            });
        }
        if !project.textures.contains_key(&level.base_texture) {
            return Err(CommandError::UnknownTexture(level.base_texture));
        }
        if !level.height.is_finite() || !level.water_level.is_finite() {
            return Err(CommandError::NotFinite);
        }
        let points = (level.size as usize + 1).pow(2);
        Ok(Self {
            terrain: terrain_params(level.size, level.water_level),
            heights: vec![level.height; points],
            tiles: vec![level.base_texture; (level.size as usize).pow(2)],
            light: object_light(),
            shadow: shadow(),
            fog: fog(),
            resources: [START_RESOURCES; 3],
            season: SEASON,
        })
    }

    /// The file models in the layout of the original files. The `.hlm` holds the normals of the game's formula; the
    /// values of `[TERRAIN]` are those the written `.wld` gives back (floats as `%f`). `labels` are the
    /// `CONFIG_LABEL`s of the level defaults by `CONFIG_GUID`.
    pub fn models(
        &self,
        project: &Project,
        labels: &BTreeMap<i32, String>,
    ) -> Result<LevelModels, String> {
        let wld = WldFile::new(&self.terrain, &self.light, &self.shadow, &self.fog);
        let params = wld.runtime().map_err(|e| e.to_string())?.terrain;
        let (verts_x, verts_z) = (params.dim_x as usize + 1, params.dim_z as usize + 1);
        let tlm = TextureMap {
            dim_x: params.dim_x as usize,
            dim_z: params.dim_z as usize,
            guids: self.tiles.clone(),
        };
        let mut map = Heightmap {
            verts_x,
            verts_z,
            points: (0..verts_z)
                .flat_map(|z| (0..verts_x).map(move |x| (x, z)))
                .zip(&self.heights)
                .map(|((x, z), &height)| HlmPoint {
                    position: [x as f32 * params.size_x, height, z as f32 * params.size_z],
                    normal: [0.0, 1.0, 0.0],
                    color_guid: None,
                })
                .collect(),
        };
        let terrain = Terrain::new(&params, &map, &tlm, project).map_err(|e| format!("{e:#}"))?;
        for (i, point) in map.points.iter_mut().enumerate() {
            point.normal = terrain.vertex(i % verts_x, i / verts_x).normal.to_array();
        }
        let entry = |guid: i32, value: String| ConfigEntry {
            guid,
            label: labels.get(&guid).cloned(),
            enabled: Some(true),
            value: Some(value),
        };
        let mut resources: Vec<ConfigEntry> = Resource::ALL
            .into_iter()
            .zip(self.resources)
            .map(|(r, amount)| entry(r.config_guid(), amount.to_string()))
            .collect();
        resources.push(entry(
            Season::CONFIG_GUID,
            self.season.lvl_value().to_string(),
        ));
        let lvl = LvlFile::new(PROJECT_FILE, &resources).map_err(|e| e.to_string())?;
        Ok(LevelModels {
            lvl,
            wld,
            hlm: HlmFile::from_heightmap(&map),
            tlm,
            params,
        })
    }
}

/// The ground textures of the project file of a new level ([`PROJECT_FILE`]) by `TEX_GUID`: what a base texture can
/// be.
pub fn project_textures(
    vfs: &opennml_rda::Vfs,
) -> Result<BTreeMap<u32, ProjectTexture>, NewLevelError> {
    crate::document::load_project(vfs, PROJECT_FILE)
        .map(|project| project.project.textures)
        .map_err(|e| NewLevelError::Load(format!("{e:#}")))
}

impl Document {
    /// A new level made from `level`, without a file: an empty level has no players and no objects, a level from a
    /// random map what the generator makes ([`random_map`]); the values a level does not ask for come from the fixed
    /// defaults of this module. Its origin is [`crate::Origin::New`]; it has no unsaved changes until the first
    /// command, and saving it needs a name ([`Document::save_as`]). The same `level` on the same installation gives
    /// the same file set, byte for byte.
    pub fn new_level(vfs: &opennml_rda::Vfs, level: &NewLevel) -> Result<Self, NewLevelError> {
        let load = |e: anyhow::Error| NewLevelError::Load(format!("{e:#}"));
        if let NewLevel::RandomMap(random) = level {
            random.check().map_err(NewLevelError::Invalid)?;
        }
        let project = crate::document::load_project(vfs, PROJECT_FILE).map_err(load)?;
        let (values, content) = match level {
            NewLevel::Empty(empty) => (
                LevelValues::empty(empty, &project.project).map_err(NewLevelError::Invalid)?,
                None,
            ),
            NewLevel::RandomMap(random) => {
                let (values, content) = random_map::generate(vfs, random)?;
                (values, Some(content))
            }
        };
        let labels = crate::catalog::level_resource_labels(vfs);
        let models = values
            .models(&project.project, &labels)
            .map_err(NewLevelError::Load)?;
        let mut doc = Document::assemble(vfs, crate::Origin::New, models, project).map_err(load)?;
        if let Some(content) = content {
            content.place(&mut doc)?;
        }
        Ok(doc)
    }
}
