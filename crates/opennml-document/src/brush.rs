//! Brushes of the terrain: what one stamp of a brush does to the heights, and where a stroke puts its stamps.
//!
//! A stroke is stamped along its points at a fixed spacing (a quarter of the radius), however densely the points lie
//! and whatever the frame rate: the same line gives the same stamps (centers measured along the whole stroke from its
//! start and kept on a fixed grid, see [`StampPath`]). One stamp depends only on the tool, the brush and the distance
//! of a grid point from the stamp's center. [`HeightStroke`] does both; the document carries out
//! [`crate::Command::BrushStroke`] with it, and a view previews a stroke while it is dragged with the same type, point
//! by point, so the result after releasing equals the preview.
//!
//! Positions of a stroke are world coordinates `[x, z]`; stamps work in grid coordinates (grid point `(x, z)` at
//! `(x, z)`, one tile = 1), so the brush is measured in tiles.

use opennml_world::terrain::Terrain;
use serde::{Deserialize, Serialize};

use crate::command::CommandError;

/// Largest radius of a brush in tiles.
pub const MAX_RADIUS: f32 = 32.0;

/// Spacing of the stamps along a stroke as a fraction of the radius.
pub const SPACING: f32 = 0.25;

/// Height change of one stamp of [`BrushTool::Raise`] and [`BrushTool::Lower`] at full strength and weight, in units
/// (half a tile). A straight stroke at full strength passes some 6 full stamps over each grid point on its line, about
/// 380 units: a clearly visible hill in one stroke, against heights of -728 to 1,520 in the original levels.
pub const RAISE_PER_STAMP: f32 = 64.0;

/// Most stamps of one stroke (a stroke of radius 1 can thus be 2,500 tiles long).
pub const MAX_STAMPS: usize = 10_000;

/// What a brush does to the heights of the grid points it hits. Serialized with the field `kind`:
/// `{"kind":"raise"}`, `{"kind":"flatten","height":120.0}`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BrushTool {
    /// Raises by [`RAISE_PER_STAMP`] x strength x weight per stamp.
    Raise,
    /// Lowers by [`RAISE_PER_STAMP`] x strength x weight per stamp.
    Lower,
    /// Moves a grid point towards the mean height of itself and its (up to) eight neighbours, by strength x weight
    /// per stamp.
    Smooth,
    /// Moves a grid point towards `height` by strength x weight per stamp; at full strength and weight it lands on
    /// `height` exactly. The editor takes the height under the first point of the stroke.
    Flatten { height: f32 },
    /// Gives every tile whose center a stamp hits the ground texture `guid` (`TEX_GUID` of the project file), with no
    /// opacity: strength and falloff do not matter ([`PaintStroke`] with [`PaintCells::Tiles`]). The heights stay.
    Texture { guid: u32 },
    /// Gives every grid point a stamp hits the tint `color` (`COLOR_GUID` of the project file; `None` = no tint, so
    /// it removes tints), with no opacity: strength and falloff do not matter ([`PaintStroke`] with
    /// [`PaintCells::GridPoints`]). The heights stay.
    Tint { color: Option<u32> },
}

impl BrushTool {
    /// Does the tool change the heights ([`HeightStroke`])? The others paint values of tiles or grid points
    /// ([`PaintStroke`]).
    pub fn shapes_heights(&self) -> bool {
        match self {
            Self::Raise | Self::Lower | Self::Smooth | Self::Flatten { .. } => true,
            Self::Texture { .. } | Self::Tint { .. } => false,
        }
    }
}

/// Size and effect of a brush.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Brush {
    /// Radius in tiles, more than 0 and at most [`MAX_RADIUS`]. A grid point closer to the center than the radius is
    /// hit.
    pub radius: f32,
    /// Strength of a stamp, more than 0 and at most 1.
    pub strength: f32,
    /// Outer part of the radius over which the effect falls to 0 (smoothly), 0 (hard edge) to 1 (falls from the
    /// center on).
    pub falloff: f32,
}

impl Brush {
    /// [`CommandError::InvalidBrush`] if a value is outside its range.
    pub fn check(&self) -> Result<(), CommandError> {
        let valid = self.radius > 0.0
            && self.radius <= MAX_RADIUS
            && self.strength > 0.0
            && self.strength <= 1.0
            && (0.0..=1.0).contains(&self.falloff);
        if valid {
            Ok(())
        } else {
            Err(CommandError::InvalidBrush)
        }
    }

    /// Weight of a stamp at `distance` tiles from its center: 1 within the inner part, falling smoothly to 0 over
    /// the falloff, 0 from the radius on.
    pub fn weight(&self, distance: f32) -> f32 {
        if distance >= self.radius {
            return 0.0;
        }
        let inner = self.radius * (1.0 - self.falloff);
        if distance <= inner {
            return 1.0;
        }
        let t = (self.radius - distance) / (self.radius - inner);
        t * t * (3.0 - 2.0 * t)
    }

    /// Distance between two stamps of a stroke in tiles.
    pub fn spacing(&self) -> f32 {
        self.radius * SPACING
    }
}

/// Heights a brush reads: a grid of `verts().0` x `verts().1` grid points.
pub trait Heights {
    fn verts(&self) -> (usize, usize);
    fn height(&self, x: usize, z: usize) -> f32;
}

impl Heights for Terrain {
    fn verts(&self) -> (usize, usize) {
        (self.verts_x, self.verts_z)
    }

    fn height(&self, x: usize, z: usize) -> f32 {
        self.vertex(x, z).position.y
    }
}

/// The new heights of the grid points one stamp at `center` (grid coordinates) hits, in file order (z outer, x
/// inner). Reads only the heights before the stamp.
pub fn stamp(
    tool: &BrushTool,
    brush: &Brush,
    center: [f32; 2],
    heights: &impl Heights,
) -> Vec<(usize, usize, f32)> {
    if !tool.shapes_heights() {
        return Vec::new();
    }
    let (verts_x, verts_z) = heights.verts();
    let range = |c: f32, verts: usize| {
        let last = (verts - 1) as f32;
        let low = (c - brush.radius).ceil().clamp(0.0, last + 1.0) as usize;
        let high = (c + brush.radius).floor().clamp(-1.0, last);
        (low, high)
    };
    let ((x0, x1), (z0, z1)) = (range(center[0], verts_x), range(center[1], verts_z));
    if x1 < 0.0 || z1 < 0.0 {
        return Vec::new();
    }
    let (x1, z1) = (x1 as usize, z1 as usize);
    let mut out = Vec::new();
    for z in z0..=z1 {
        for x in x0..=x1 {
            let (dx, dz) = (x as f32 - center[0], z as f32 - center[1]);
            let weight = brush.weight((dx * dx + dz * dz).sqrt());
            if weight <= 0.0 {
                continue;
            }
            let h = heights.height(x, z);
            let new = match *tool {
                BrushTool::Raise => h + RAISE_PER_STAMP * brush.strength * weight,
                BrushTool::Lower => h - RAISE_PER_STAMP * brush.strength * weight,
                BrushTool::Smooth => {
                    let mean = neighbour_mean(heights, x, z);
                    h + (mean - h) * (brush.strength * weight)
                }
                BrushTool::Flatten { height } => {
                    let pull = brush.strength * weight;
                    if pull >= 1.0 {
                        height
                    } else {
                        h + (height - h) * pull
                    }
                }
                BrushTool::Texture { .. } | BrushTool::Tint { .. } => continue,
            };
            out.push((x, z, new));
        }
    }
    out
}

/// Mean height of grid point `(x, z)` and its neighbours within the grid (z outer, x inner).
fn neighbour_mean(heights: &impl Heights, x: usize, z: usize) -> f32 {
    let (verts_x, verts_z) = heights.verts();
    let (mut sum, mut count) = (0.0f32, 0u32);
    for nz in z.saturating_sub(1)..=(z + 1).min(verts_z - 1) {
        for nx in x.saturating_sub(1)..=(x + 1).min(verts_x - 1) {
            sum += heights.height(nx, nz);
            count += 1;
        }
    }
    sum / count as f32
}

/// Stamp centers lie on a grid of this many steps per tile, so points added on a straight line (which change the
/// last bits of the measured distances) give the same centers.
pub const STAMP_STEPS_PER_TILE: f64 = 64.0;

/// Centers of the stamps along a stroke: the first point, then every [`Brush::spacing`] along the line through the
/// points (a rest shorter than the spacing at the end gets no stamp). Stamp `n` lies `n` spacings along the stroke
/// from its start, measured in `f64` and put on the grid of [`STAMP_STEPS_PER_TILE`]: more points on the same line
/// give the same stamps. Counts its stamps up to [`MAX_STAMPS`].
#[derive(Debug, Clone)]
pub struct StampPath {
    spacing: f64,
    /// Size of a tile (`TERRAIN_SIZE_X`, `TERRAIN_SIZE_Z`).
    tile: [f32; 2],
    /// Last point in grid coordinates.
    last: Option<[f64; 2]>,
    /// Length of the stroke up to the last point, in tiles.
    travelled: f64,
    /// Stamps so far.
    stamps: usize,
}

impl StampPath {
    pub fn new(brush: &Brush, tile: [f32; 2]) -> Self {
        Self {
            spacing: f64::from(brush.spacing()),
            tile,
            last: None,
            travelled: 0.0,
            stamps: 0,
        }
    }

    /// Adds the world position `[x, z]`; gives the centers (grid coordinates) of the stamps it adds.
    /// [`CommandError::NotFinite`] for a position that is not finite, [`CommandError::TooManyStamps`] beyond
    /// [`MAX_STAMPS`]; the path is unchanged then.
    pub fn push(&mut self, point: [f32; 2]) -> Result<Vec<[f32; 2]>, CommandError> {
        if !point.iter().all(|v| v.is_finite()) {
            return Err(CommandError::NotFinite);
        }
        let point = [
            f64::from(point[0]) / f64::from(self.tile[0]),
            f64::from(point[1]) / f64::from(self.tile[1]),
        ];
        let Some(last) = self.last else {
            self.last = Some(point);
            self.stamps = 1;
            return Ok(vec![on_stamp_grid(point)]);
        };
        let (dx, dz) = (point[0] - last[0], point[1] - last[1]);
        let length = (dx * dx + dz * dz).sqrt();
        if length == 0.0 {
            return Ok(Vec::new());
        }
        let end = self.travelled + length;
        let mut centers = Vec::new();
        let mut next = self.stamps;
        loop {
            let along = next as f64 * self.spacing;
            if along > end {
                break;
            }
            if next >= MAX_STAMPS {
                return Err(CommandError::TooManyStamps {
                    max: MAX_STAMPS as u32,
                });
            }
            let t = (along - self.travelled) / length;
            centers.push(on_stamp_grid([last[0] + dx * t, last[1] + dz * t]));
            next += 1;
        }
        self.stamps = next;
        self.travelled = end;
        self.last = Some(point);
        Ok(centers)
    }
}

/// `center` on the grid of [`STAMP_STEPS_PER_TILE`].
fn on_stamp_grid(center: [f64; 2]) -> [f32; 2] {
    center.map(|c| ((c * STAMP_STEPS_PER_TILE).round() / STAMP_STEPS_PER_TILE) as f32)
}

/// The grid cells (grid points or tiles) a stroke hit, in file order.
#[derive(Debug, Clone)]
struct Hits {
    width: usize,
    hit: Vec<bool>,
}

impl Hits {
    fn new(width: usize, depth: usize) -> Self {
        Self {
            width,
            hit: vec![false; width * depth],
        }
    }

    /// Marks cell `(x, z)`; gives its index if it was not hit before.
    fn mark(&mut self, x: usize, z: usize) -> Option<usize> {
        let index = z * self.width + x;
        (!std::mem::replace(&mut self.hit[index], true)).then_some(index)
    }

    fn indexes(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.hit.len()).filter(|&index| self.hit[index])
    }

    fn cell(&self, index: usize) -> (usize, usize) {
        (index % self.width, index / self.width)
    }
}

/// A stroke of a height tool: stamps along its points ([`StampPath`]) on its own copy of the heights it started
/// from. The document executes [`crate::Command::BrushStroke`] with it; a view previews a stroke being dragged with
/// it (apply what [`HeightStroke::push`] gives to its terrain, e.g. [`Terrain::set_heights`]), with the same result.
#[derive(Debug, Clone)]
pub struct HeightStroke {
    tool: BrushTool,
    brush: Brush,
    path: StampPath,
    verts_x: usize,
    verts_z: usize,
    heights: Vec<f32>,
    /// Grid points a stamp hit.
    hits: Hits,
}

impl Heights for HeightStroke {
    fn verts(&self) -> (usize, usize) {
        (self.verts_x, self.verts_z)
    }

    fn height(&self, x: usize, z: usize) -> f32 {
        self.heights[z * self.verts_x + x]
    }
}

impl HeightStroke {
    /// A stroke on the heights of `terrain`. [`CommandError::InvalidBrush`], or [`CommandError::NotFinite`] for a
    /// target height that is not finite.
    pub fn new(tool: BrushTool, brush: Brush, terrain: &Terrain) -> Result<Self, CommandError> {
        brush.check()?;
        if let BrushTool::Flatten { height } = tool
            && !height.is_finite()
        {
            return Err(CommandError::NotFinite);
        }
        let heights = terrain.vertices.iter().map(|v| v.position.y).collect();
        Ok(Self {
            tool,
            brush,
            path: StampPath::new(&brush, [terrain.params.size_x, terrain.params.size_z]),
            verts_x: terrain.verts_x,
            verts_z: terrain.verts_z,
            heights,
            hits: Hits::new(terrain.verts_x, terrain.verts_z),
        })
    }

    /// Adds the world position `[x, z]` and stamps along the line to it: gives the new heights of the grid points
    /// these stamps hit, in file order. Errors as [`StampPath::push`]; the stroke is unchanged then.
    pub fn push(&mut self, point: [f32; 2]) -> Result<Vec<(usize, usize, f32)>, CommandError> {
        let mut touched = Vec::new();
        for center in self.path.push(point)? {
            for (x, z, height) in stamp(&self.tool, &self.brush, center, self) {
                let index = z * self.verts_x + x;
                self.heights[index] = height;
                self.hits.mark(x, z);
                touched.push(index);
            }
        }
        touched.sort_unstable();
        touched.dedup();
        Ok(touched.into_iter().map(|index| self.point(index)).collect())
    }

    /// The tool of the stroke.
    pub fn tool(&self) -> BrushTool {
        self.tool
    }

    /// Every grid point a stamp of the stroke hit with its height now, in file order.
    pub fn heights(&self) -> Vec<(usize, usize, f32)> {
        self.hits.indexes().map(|index| self.point(index)).collect()
    }

    fn point(&self, index: usize) -> (usize, usize, f32) {
        let (x, z) = self.hits.cell(index);
        (x, z, self.heights[index])
    }
}

/// What a painting brush paints: the tiles whose center a stamp hits (ground textures) or the grid points it hits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaintCells {
    Tiles,
    GridPoints,
}

impl PaintCells {
    /// Position of cell `(0, 0)` in grid coordinates (cell `(x, z)` lies at `(x, z)` plus this).
    fn offset(self) -> f32 {
        match self {
            Self::Tiles => 0.5,
            Self::GridPoints => 0.0,
        }
    }

    /// Number of cells in x and z on `terrain`.
    pub(crate) fn count(self, terrain: &Terrain) -> (usize, usize) {
        match self {
            Self::Tiles => (terrain.dim_x(), terrain.dim_z()),
            Self::GridPoints => (terrain.verts_x, terrain.verts_z),
        }
    }
}

/// The cells `(x, z)` of a grid of `count` cells that one stamp of `radius` tiles at `center` (grid coordinates)
/// hits: those whose position is closer to the center than the radius, in file order (z outer, x inner). There is
/// no opacity: a hit cell takes the painted value whole.
pub fn paint_stamp(
    cells: PaintCells,
    radius: f32,
    center: [f32; 2],
    count: (usize, usize),
) -> Vec<(usize, usize)> {
    let offset = cells.offset();
    let range = |c: f32, n: usize| {
        let low = (c - radius - offset).ceil().clamp(0.0, n as f32) as usize;
        let high = (c + radius - offset).floor().min(n as f32 - 1.0);
        (low, high)
    };
    let ((x0, x1), (z0, z1)) = (range(center[0], count.0), range(center[1], count.1));
    if x1 < 0.0 || z1 < 0.0 {
        return Vec::new();
    }
    let (x1, z1) = (x1 as usize, z1 as usize);
    let mut out = Vec::new();
    for z in z0..=z1 {
        for x in x0..=x1 {
            let (dx, dz) = (x as f32 + offset - center[0], z as f32 + offset - center[1]);
            if (dx * dx + dz * dz).sqrt() < radius {
                out.push((x, z));
            }
        }
    }
    out
}

/// A stroke of a painting tool (ground texture, tint): stamps along its points ([`StampPath`]) and collects the
/// cells they hit. The document executes [`crate::Command::BrushStroke`] with a painting tool with it; a view
/// previews the stroke being dragged with it (paint what [`PaintStroke::push`] gives), with the same result.
#[derive(Debug, Clone)]
pub struct PaintStroke {
    cells: PaintCells,
    radius: f32,
    path: StampPath,
    count: (usize, usize),
    /// Cells a stamp hit.
    hits: Hits,
}

impl PaintStroke {
    /// A stroke on the cells of `terrain`. [`CommandError::InvalidBrush`].
    pub fn new(cells: PaintCells, brush: Brush, terrain: &Terrain) -> Result<Self, CommandError> {
        brush.check()?;
        let count = cells.count(terrain);
        Ok(Self {
            cells,
            radius: brush.radius,
            path: StampPath::new(&brush, [terrain.params.size_x, terrain.params.size_z]),
            count,
            hits: Hits::new(count.0, count.1),
        })
    }

    /// Adds the world position `[x, z]` and stamps along the line to it: gives the cells these stamps hit for the
    /// first time in the stroke, in file order. Errors as [`StampPath::push`]; the stroke is unchanged then.
    pub fn push(&mut self, point: [f32; 2]) -> Result<Vec<(usize, usize)>, CommandError> {
        let mut new = Vec::new();
        for center in self.path.push(point)? {
            for (x, z) in paint_stamp(self.cells, self.radius, center, self.count) {
                new.extend(self.hits.mark(x, z));
            }
        }
        new.sort_unstable();
        Ok(new.into_iter().map(|index| self.hits.cell(index)).collect())
    }

    /// Every cell a stamp of the stroke hit, in file order.
    pub fn hits(&self) -> Vec<(usize, usize)> {
        self.hits
            .indexes()
            .map(|index| self.hits.cell(index))
            .collect()
    }
}
