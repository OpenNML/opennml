//! Queries of the terrain of a document: height, ground texture and tint at a place, the same values of a rect as a
//! raster, and the walkability of the tiles.
//!
//! The walkability comes from the classification of the tiles the simulation makes when it loads a level
//! ([`opennml_sim::path::terrain::classify_tile`]: highest corner against the water level, mean normal against the
//! steepness limit `PATH_NORMAL`, texture bits); [`Walkability::of_class`] sums its bits up in five classes.
//!
//! Rects are tiles `[x0, z0, x1, z1]`, inclusive, `0..DIM_X` x `0..DIM_Z`; values of grid points (heights, tints)
//! cover the grid points around those tiles, `x0..=x1 + 1` x `z0..=z1 + 1`.

use std::collections::BTreeMap;

use opennml_formats::prj::ProjectTexture;
use opennml_sim::path::terrain::{class, classify_tile, classify_tiles};
use opennml_world::terrain::Terrain;
use serde::Serialize;

/// Most tiles of a [`crate::Document::terrain_raster`] (64 x 64).
pub const MAX_RASTER_TILES: u32 = 4096;
/// Most tiles of a [`crate::Document::walkability`] (128 x 128).
pub const MAX_WALKABILITY_TILES: u32 = 16_384;

/// What units can do on a tile. Serialized in snake case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Walkability {
    /// Land units walk and build here.
    Walkable,
    /// Steeper than the steepness limit: land units do not walk here.
    Steep,
    /// Under water, but not deeper than land units wade.
    ShallowWater,
    /// Deeper than land units wade: only ships and swimmers.
    DeepWater,
    /// Walkable, but the ground texture forbids building (`TEX_BITS` 4, or the bit 2 "impassable").
    NotBuildable,
}

impl Walkability {
    /// The classes in the order of the legend.
    pub const ALL: [Walkability; 5] = [
        Self::Walkable,
        Self::Steep,
        Self::ShallowWater,
        Self::DeepWater,
        Self::NotBuildable,
    ];

    /// The walkability of a tile class of the simulation (bits of [`class`]). Deep water before shallow water
    /// before steep before not buildable: a tile under water is water, whatever its slope.
    pub fn of_class(bits: u8) -> Self {
        if bits & class::DEEP != 0 {
            Self::DeepWater
        } else if bits & class::UNDER_WATER != 0 {
            Self::ShallowWater
        } else if bits & class::STEEP != 0 {
            Self::Steep
        } else if bits & (class::NO_BUILD | class::IMPASSABLE) != 0 {
            Self::NotBuildable
        } else {
            Self::Walkable
        }
    }

    /// The name of the class, as it is serialized: `walkable`, `steep`, `shallow_water`, `deep_water`,
    /// `not_buildable`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Walkable => "walkable",
            Self::Steep => "steep",
            Self::ShallowWater => "shallow_water",
            Self::DeepWater => "deep_water",
            Self::NotBuildable => "not_buildable",
        }
    }

    /// One letter per class for compact rows: `.` walkable, `^` steep, `~` shallow water, `=` deep water, `x` not
    /// buildable.
    pub fn letter(self) -> char {
        match self {
            Self::Walkable => '.',
            Self::Steep => '^',
            Self::ShallowWater => '~',
            Self::DeepWater => '=',
            Self::NotBuildable => 'x',
        }
    }
}

/// The walkability of every tile of a map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkabilityMap {
    pub dim_x: usize,
    pub dim_z: usize,
    /// Row by row (z outer, x inner).
    pub tiles: Vec<Walkability>,
}

impl WalkabilityMap {
    /// The walkability of the tiles of `terrain` with the texture bits of `textures` (the project file of the level);
    /// the same as [`crate::Document::walkability_map`], also for a terrain previewed in a view.
    pub fn new(terrain: &Terrain, textures: &BTreeMap<u32, ProjectTexture>) -> Self {
        let tiles = classify_tiles(terrain, texture_bits(textures))
            .into_iter()
            .map(Walkability::of_class)
            .collect();
        Self {
            dim_x: terrain.dim_x(),
            dim_z: terrain.dim_z(),
            tiles,
        }
    }

    /// Tile `(x, z)` (inside the map).
    pub fn get(&self, x: usize, z: usize) -> Walkability {
        self.tiles[z * self.dim_x + x]
    }
}

/// `TEX_BITS` of a tile's texture as the rules of the simulation read them (unknown texture: 0).
pub(crate) fn texture_bits(
    textures: &BTreeMap<u32, ProjectTexture>,
) -> impl Fn(Option<u32>) -> u32 + '_ {
    |guid| guid.and_then(|g| textures.get(&g)).map_or(0, |t| t.bits)
}

/// Class bits of tile `(x, z)` of `terrain` ([`classify_tile`] with the texture bits of `textures`).
pub(crate) fn tile_class(
    terrain: &Terrain,
    textures: &BTreeMap<u32, ProjectTexture>,
    x: usize,
    z: usize,
) -> u8 {
    classify_tile(terrain, x, z, texture_bits(textures))
}

/// The terrain at a place ([`crate::Document::terrain_at`]).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TerrainPoint {
    /// Height of the terrain at the place (linear on the triangles of the tile).
    pub height: f32,
    /// The tile `[x, z]` the place lies on (the last tile for a place on the far edge).
    pub tile: [u32; 2],
    /// `TEX_GUID` of the tile (`.tlm`).
    pub texture: u32,
    /// Walkability of the tile.
    pub walkability: Walkability,
    /// The grid point `[x, z]` nearest to the place.
    pub grid_point: [u32; 2],
    /// `COLOR_GUID` of the tint of that grid point (`.hlm`); `None` without a tint.
    pub tint: Option<u32>,
}

/// Heights, ground textures and tints of a rect ([`crate::Document::terrain_raster`]). Rows run along z from `z0`,
/// columns along x from `x0`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TerrainRaster {
    /// The rect of tiles `[x0, z0, x1, z1]`.
    pub rect: [u32; 4],
    /// Heights of the grid points `x0..=x1 + 1` x `z0..=z1 + 1` (`.hlm`).
    pub heights: Vec<Vec<f32>>,
    /// `TEX_GUID` of the tiles `x0..=x1` x `z0..=z1` (`.tlm`).
    pub textures: Vec<Vec<u32>>,
    /// `COLOR_GUID` of the tints of the grid points like `heights`; `None` without a tint.
    pub tints: Vec<Vec<Option<u32>>>,
}

/// A terrain query that cannot be answered.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum QueryError {
    /// The place is not on the map.
    #[error("({x}, {z}) is outside the map: x 0 to {width}, z 0 to {depth}")]
    OutsideMap {
        x: f32,
        z: f32,
        width: f32,
        depth: f32,
    },
    /// The rect is not a rect of tiles of the map.
    #[error("rect {rect:?} invalid: tiles x0 <= x1 < {dim_x}, z0 <= z1 < {dim_z}")]
    InvalidRect {
        rect: [u32; 4],
        dim_x: u32,
        dim_z: u32,
    },
    /// The rect has more tiles than the query answers at once.
    #[error("rect {rect:?} too large: {tiles} tiles, at most {max} tiles per query")]
    RectTooLarge {
        rect: [u32; 4],
        tiles: u64,
        max: u32,
    },
}

impl QueryError {
    /// [`QueryError::RectTooLarge`] if `rect` (valid corners) has more than `max` tiles.
    pub fn too_large(rect: [u32; 4], max: u32) -> Option<Self> {
        let [x0, z0, x1, z1] = rect.map(u64::from);
        let tiles = (x1.saturating_sub(x0) + 1) * (z1.saturating_sub(z0) + 1);
        (tiles > u64::from(max)).then_some(Self::RectTooLarge { rect, tiles, max })
    }
}
