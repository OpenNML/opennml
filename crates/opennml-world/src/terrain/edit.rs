//! Changing the terrain (level editor): set values of grid points, recompute only the derived values they affect,
//! and report the change ([`TerrainChange`]) so views derived from the terrain (renderer, quadtree) rebuild only
//! that part.
//!
//! The derived values use the same functions as [`Terrain::new`], so a changed terrain equals the terrain built from
//! the changed files.

use glam::Vec3;

use super::{Terrain, lit_color, tile_face_normals, vertex_normal, water_alpha};

/// Inclusive rectangle of grid points or tiles: `x0..=x1`, `z0..=z1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GridRect {
    pub x0: usize,
    pub z0: usize,
    pub x1: usize,
    pub z1: usize,
}

impl GridRect {
    /// The rectangle `x0..=x1`, `z0..=z1` (`x0 <= x1`, `z0 <= z1`).
    pub fn new(x0: usize, z0: usize, x1: usize, z1: usize) -> Self {
        debug_assert!(x0 <= x1 && z0 <= z1, "empty rectangle {x0},{z0}..{x1},{z1}");
        Self { x0, z0, x1, z1 }
    }

    /// The rectangle of one grid point or tile.
    pub fn point(x: usize, z: usize) -> Self {
        Self::new(x, z, x, z)
    }

    /// The smallest rectangle holding both.
    pub fn union(self, other: Self) -> Self {
        Self {
            x0: self.x0.min(other.x0),
            z0: self.z0.min(other.z0),
            x1: self.x1.max(other.x1),
            z1: self.z1.max(other.z1),
        }
    }

    /// Grown by `n` on every side, cut to `0..=max_x`, `0..=max_z`.
    pub fn grow(self, n: usize, max_x: usize, max_z: usize) -> Self {
        Self {
            x0: self.x0.saturating_sub(n),
            z0: self.z0.saturating_sub(n),
            x1: (self.x1 + n).min(max_x),
            z1: (self.z1 + n).min(max_z),
        }
    }

    pub fn contains(&self, x: usize, z: usize) -> bool {
        (self.x0..=self.x1).contains(&x) && (self.z0..=self.z1).contains(&z)
    }

    /// All points, `z` outer, `x` inner (file order of `.hlm` and `.tlm`).
    pub fn points(self) -> impl Iterator<Item = (usize, usize)> {
        (self.z0..=self.z1).flat_map(move |z| (self.x0..=self.x1).map(move |x| (x, z)))
    }
}

/// What changed in a [`Terrain`]: the edited values, as bounding rectangles. Views derived from a terrain take it to
/// rebuild only what changed ([`TerrainChange::vertices`], [`TerrainChange::water`]); [`Terrain::apply_change`]
/// takes the edited values over into another terrain of the same level. Several changes add up with
/// [`TerrainChange::merge`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TerrainChange {
    /// Grid points whose height changed; `None` if no height changed.
    pub heights: Option<GridRect>,
}

impl TerrainChange {
    /// Nothing changed.
    pub fn is_empty(&self) -> bool {
        self.heights.is_none()
    }

    /// Adds `other` (a later change of the same terrain).
    pub fn merge(&mut self, other: &Self) {
        self.heights = union(self.heights, other.heights);
    }

    /// Grid points whose vertex values (position, normal, lit color, water alpha) may differ: the edited heights and
    /// the ring of grid points around them (their normals follow the adjoining triangles). `None` if none.
    pub fn vertices(&self, terrain: &Terrain) -> Option<GridRect> {
        self.heights
            .map(|rect| rect.grow(1, terrain.dim_x(), terrain.dim_z()))
    }

    /// Must the water be drawn anew? Its tiles and their alpha follow the heights.
    pub fn water(&self) -> bool {
        self.heights.is_some()
    }
}

fn union(a: Option<GridRect>, b: Option<GridRect>) -> Option<GridRect> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.union(b)),
        (a, b) => a.or(b),
    }
}

impl Terrain {
    /// Sets the height of grid points `(x, z, height)` and recomputes normal, lit color and water alpha of the
    /// changed points and the ring around them. A height that stays (same bits) is no change. Panics on a point
    /// outside the grid.
    pub fn set_heights(
        &mut self,
        heights: impl IntoIterator<Item = (usize, usize, f32)>,
    ) -> TerrainChange {
        let mut changed = None;
        for (x, z, height) in heights {
            assert!(
                x < self.verts_x && z < self.verts_z,
                "grid point ({x}, {z}) outside the terrain"
            );
            let position = &mut self.vertices[z * self.verts_x + x].position;
            if position.y.to_bits() != height.to_bits() {
                position.y = height;
                changed = union(changed, Some(GridRect::point(x, z)));
            }
        }
        let change = TerrainChange { heights: changed };
        self.recompute(&change);
        change
    }

    /// Takes the edited values of `change` over from `source`, the same level's terrain after that change (e.g. the
    /// editor document's), and recomputes the derived values with the own light and parameters. Both terrains must
    /// have the same grid.
    pub fn apply_change(&mut self, source: &Terrain, change: &TerrainChange) {
        assert_eq!(
            (self.verts_x, self.verts_z),
            (source.verts_x, source.verts_z),
            "terrains of different size"
        );
        if let Some(rect) = change.heights {
            for (x, z) in rect.points() {
                let index = z * self.verts_x + x;
                self.vertices[index].position.y = source.vertices[index].position.y;
            }
        }
        self.recompute(change);
    }

    /// Normal, lit color and water alpha of the grid points of [`TerrainChange::vertices`], as [`Terrain::new`]
    /// computes them.
    fn recompute(&mut self, change: &TerrainChange) {
        let Some(points) = change.vertices(self) else {
            return;
        };
        let (dim_x, dim_z) = (self.dim_x(), self.dim_z());
        // The normals of these points use the triangles of the tiles left of and below them too.
        let tiles = GridRect::new(
            points.x0.saturating_sub(1),
            points.z0.saturating_sub(1),
            points.x1.min(dim_x - 1),
            points.z1.min(dim_z - 1),
        );
        let width = tiles.x1 - tiles.x0 + 1;
        let at = |x: usize, z: usize| self.vertices[z * self.verts_x + x].position;
        let faces: Vec<(Vec3, Vec3)> = tiles
            .points()
            .map(|(x, z)| tile_face_normals(at(x, z), at(x, z + 1), at(x + 1, z), at(x + 1, z + 1)))
            .collect();
        let face = |x: usize, z: usize| faces[(z - tiles.z0) * width + (x - tiles.x0)];
        let light_dir = Vec3::from(self.params.light_position).normalize_or_zero();
        for (x, z) in points.points() {
            let normal = vertex_normal(face, dim_x, dim_z, x, z);
            let vertex = &mut self.vertices[z * self.verts_x + x];
            vertex.normal = normal;
            vertex.lit_color = lit_color(normal, vertex.color, light_dir, &self.params);
            vertex.water_alpha = water_alpha(vertex.position.y, &self.params);
        }
    }
}
