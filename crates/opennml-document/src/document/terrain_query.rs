//! Terrain queries of the document ([`crate::terrain_query`]): they read the file models (`.hlm`, `.tlm`) and the
//! terrain kept in step with them, so they answer what a reloaded file set holds.

use std::ops::RangeInclusive;

use crate::command::WaterValues;
use crate::terrain_query::{
    MAX_RASTER_TILES, MAX_WALKABILITY_TILES, QueryError, TerrainPoint, TerrainRaster, Walkability,
    WalkabilityMap, tile_class,
};

use super::Document;

impl Document {
    /// Height, ground texture, walkability and tint at the world position `(x, z)`: the tile it lies on and the grid
    /// point nearest to it. [`QueryError::OutsideMap`] off the map (`0 <= x < width`, `0 <= z < depth`, as the check
    /// counts objects outside the map).
    pub fn terrain_at(&self, x: f32, z: f32) -> Result<TerrainPoint, QueryError> {
        let [tx, tz] = self.tile_at(x, z).ok_or_else(|| {
            let p = &self.terrain.params;
            QueryError::OutsideMap {
                x,
                z,
                width: p.width(),
                depth: p.depth(),
            }
        })?;
        let [gx, gz] = self
            .grid_point_at(x, z)
            .expect("a position on a tile is on the map");
        Ok(TerrainPoint {
            height: self.terrain.height_at(x, z),
            tile: [tx as u32, tz as u32],
            texture: self.tlm.guid(tx, tz),
            walkability: Walkability::of_class(self.tile_class(tx, tz)),
            grid_point: [gx as u32, gz as u32],
            tint: self.tint(gx, gz),
        })
    }

    /// Heights and tints of the grid points and ground textures of the tiles of `rect` (tiles `[x0, z0, x1, z1]`,
    /// inclusive), at most [`MAX_RASTER_TILES`] tiles.
    pub fn terrain_raster(&self, rect: [u32; 4]) -> Result<TerrainRaster, QueryError> {
        let [x0, z0, x1, z1] = self.check_rect(rect, MAX_RASTER_TILES)?;
        Ok(TerrainRaster {
            rect,
            heights: rows(x0..=x1 + 1, z0..=z1 + 1, |x, z| {
                self.hlm.record(x, z).position[1]
            }),
            textures: rows(x0..=x1, z0..=z1, |x, z| self.tlm.guid(x, z)),
            tints: rows(x0..=x1 + 1, z0..=z1 + 1, |x, z| self.tint(x, z)),
        })
    }

    /// Walkability of the tiles of `rect` (tiles `[x0, z0, x1, z1]`, inclusive), rows along z from `z0`, at most
    /// [`MAX_WALKABILITY_TILES`] tiles.
    pub fn walkability(&self, rect: [u32; 4]) -> Result<Vec<Vec<Walkability>>, QueryError> {
        let [x0, z0, x1, z1] = self.check_rect(rect, MAX_WALKABILITY_TILES)?;
        Ok(rows(x0..=x1, z0..=z1, |x, z| {
            Walkability::of_class(self.tile_class(x, z))
        }))
    }

    /// Walkability of every tile of the level.
    pub fn walkability_map(&self) -> WalkabilityMap {
        WalkabilityMap::new(&self.terrain, &self.project.textures)
    }

    /// Class bits of tile `(x, z)` (inside the map) as the simulation computes them when it loads the level
    /// (`opennml_sim::path::terrain::class`).
    pub fn tile_class(&self, x: usize, z: usize) -> u8 {
        tile_class(&self.terrain, &self.project.textures, x, z)
    }

    /// Tile `(x, z)` (inside the map) is steep: its mean normal points up by at most the steepness limit
    /// ([`Walkability::Steep`] unless under water).
    pub fn steep_tile(&self, x: usize, z: usize) -> bool {
        self.tile_class(x, z) & opennml_sim::path::terrain::class::STEEP != 0
    }

    /// The tile under the world position `(x, z)` is steep ([`Document::steep_tile`]); `false` off the map.
    pub fn steep_at(&self, x: f32, z: f32) -> bool {
        self.tile_at(x, z)
            .is_some_and(|[tx, tz]| self.steep_tile(tx, tz))
    }

    /// The tile `[x, z]` under the world position `(x, z)`; `None` off the map (`0 <= x < width`, `0 <= z < depth`).
    pub fn tile_at(&self, x: f32, z: f32) -> Option<[usize; 2]> {
        let p = &self.terrain.params;
        let (tx, tz) = ((x / p.size_x).floor(), (z / p.size_z).floor());
        let inside = |t: f32, dim: usize| t >= 0.0 && t < dim as f32;
        (inside(tx, self.terrain.dim_x()) && inside(tz, self.terrain.dim_z()))
            .then_some([tx as usize, tz as usize])
    }

    /// The grid point `[x, z]` nearest to the world position `(x, z)`; `None` off the map (`0 <= x <= width`,
    /// `0 <= z <= depth`: the grid points on the far edges belong to it).
    pub(super) fn grid_point_at(&self, x: f32, z: f32) -> Option<[usize; 2]> {
        let p = &self.terrain.params;
        ((0.0..=p.width()).contains(&x) && (0.0..=p.depth()).contains(&z)).then(|| {
            [
                ((x / p.size_x).round() as usize).min(self.terrain.dim_x()),
                ((z / p.size_z).round() as usize).min(self.terrain.dim_z()),
            ]
        })
    }

    /// The water values of the level (`[TERRAIN] WATER_*`), all set, as [`crate::Command::SetWater`] takes them.
    pub fn water_values(&self) -> WaterValues {
        let p = &self.terrain.params;
        WaterValues {
            level: Some(p.water_level),
            max_depth: Some(p.water_max_depth),
            min_alpha: Some(p.water_min_alpha),
            max_alpha: Some(p.water_max_alpha),
            use_texture: Some(p.water_use_texture),
            base_texture: Some(p.water_base_texture),
            refraction_texture: Some(p.water_refraction_texture),
            texture_tiling: Some(p.water_texture_tiling),
        }
    }

    /// The steepness limit of the level (`[TERRAIN] PATH_NORMAL`).
    pub fn steepness_limit(&self) -> f32 {
        self.terrain.params.path_normal
    }

    /// `rect` as tile ranges if it lies on the map with `x0 <= x1`, `z0 <= z1` and at most `max` tiles.
    fn check_rect(&self, rect: [u32; 4], max: u32) -> Result<[usize; 4], QueryError> {
        let (dim_x, dim_z) = (self.terrain.dim_x() as u32, self.terrain.dim_z() as u32);
        let [x0, z0, x1, z1] = rect;
        if x0 > x1 || z0 > z1 || x1 >= dim_x || z1 >= dim_z {
            return Err(QueryError::InvalidRect { rect, dim_x, dim_z });
        }
        if let Some(error) = QueryError::too_large(rect, max) {
            return Err(error);
        }
        Ok(rect.map(|v| v as usize))
    }
}

/// `value` of every `(x, z)`, rows along `zs`, columns along `xs`.
fn rows<T>(
    xs: RangeInclusive<usize>,
    zs: RangeInclusive<usize>,
    value: impl Fn(usize, usize) -> T,
) -> Vec<Vec<T>> {
    zs.map(|z| xs.clone().map(|x| value(x, z)).collect())
        .collect()
}
