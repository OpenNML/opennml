//! Commands on the terrain: heights of grid points (`.hlm`), with the objects that stand on the terrain.
//!
//! The document keeps its [`Terrain`] in step with its files: every terrain command, undo and redo changes the file
//! models and the terrain alike ([`Terrain::set_heights`] recomputes only what the change affects) and adds the
//! change to [`Document::take_terrain_change`], from which views of the document rebuild what changed. Undo keeps
//! the `.hlm` records and object blocks from before, so it is byte-identical.

use opennml_formats::hlm::HlmRecord;
use opennml_formats::wld::ObjectBlock;
use opennml_world::terrain::{Terrain, TerrainChange};

use super::Document;
use super::history::Undo;
use super::paint::{Layer, PaintUndo};
use super::tint::NO_TINT;
use crate::brush::{Brush, BrushTool, HeightStroke, PaintCells};
use crate::command::{Command, CommandError};

/// An object stands on the terrain if its height differs from [`Document::ground_height`] by less than this, as the
/// format check of the shipped levels measures it.
pub(crate) const ON_GROUND_TOLERANCE: f32 = 0.5;

/// The grid points whose normal depends on the height of grid point `(x, z)`: the corners of the six triangles
/// around it (tile `(x,z)` A, `(x-1,z)` A+B, `(x,z-1)` A+B, `(x-1,z-1)` B), as offsets.
const NORMAL_NEIGHBOURS: [(isize, isize); 6] = [(1, 0), (0, 1), (-1, 0), (-1, 1), (0, -1), (1, -1)];

/// What puts the state before a terrain command back.
#[derive(Debug, Clone, Default)]
pub(in crate::document) struct TerrainUndo {
    /// `.hlm` records before the command (index in the file).
    records: Vec<(usize, HlmRecord)>,
    /// Blocks of the objects that followed the terrain (index in the `.wld`).
    objects: Vec<(usize, ObjectBlock)>,
}

impl Document {
    /// The terrain of the document's files (`.wld` `[TERRAIN]`, `.hlm`, `.tlm`), always in step with them: it gives
    /// the heights objects are set to, and views of the document copy changes from it
    /// ([`Document::take_terrain_change`], [`Terrain::apply_change`]).
    pub fn terrain(&self) -> &Terrain {
        &self.terrain
    }

    /// What changed in [`Document::terrain`] through commands, undo and redo since the last call (empty if nothing).
    /// Views that show the terrain take it to rebuild only that part.
    pub fn take_terrain_change(&mut self) -> TerrainChange {
        std::mem::take(&mut self.terrain_change)
    }

    /// Carries out a command on the terrain's surface (heights, ground textures, tints; [`super::paint`] for the
    /// latter two); `None` for other commands. Checks everything before changing anything.
    pub(super) fn apply_terrain(
        &mut self,
        command: &Command,
    ) -> Option<Result<Undo, CommandError>> {
        let paint = |result: Result<PaintUndo, CommandError>| result.map(Undo::Paint);
        Some(match command {
            Command::SetHeightRect { rect, height } => {
                self.set_height_rect(*rect, *height).map(Undo::Terrain)
            }
            Command::SetTextureRect { rect, guid } => {
                paint(self.paint_rect(Layer::Textures, *rect, *guid))
            }
            Command::SetTintRect { rect, color } => {
                paint(self.paint_rect(Layer::Tints, *rect, color.unwrap_or(NO_TINT)))
            }
            Command::BrushStroke {
                tool,
                brush,
                points,
            } => match *tool {
                BrushTool::Raise
                | BrushTool::Lower
                | BrushTool::Smooth
                | BrushTool::Flatten { .. } => {
                    self.brush_stroke(*tool, *brush, points).map(Undo::Terrain)
                }
                BrushTool::Texture { guid } => {
                    paint(self.paint_stroke(Layer::Textures, guid, *brush, points))
                }
                BrushTool::Tint { color } => {
                    paint(self.paint_stroke(Layer::Tints, color.unwrap_or(NO_TINT), *brush, points))
                }
            },
            _ => return None,
        })
    }

    /// Puts the state before a terrain command back.
    pub(super) fn revert_terrain(&mut self, undo: TerrainUndo) {
        for (index, block) in undo.objects.into_iter().rev() {
            self.wld.replace_object_block(index, block);
        }
        let verts_x = self.hlm.verts_x;
        let change = self.terrain.set_heights(
            undo.records
                .iter()
                .map(|(index, record)| (index % verts_x, index / verts_x, record.position[1])),
        );
        self.terrain_change.merge(&change);
        for (index, record) in undo.records {
            self.hlm.records[index] = record;
        }
    }

    fn set_height_rect(
        &mut self,
        rect: [u32; 4],
        height: f32,
    ) -> Result<TerrainUndo, CommandError> {
        if !height.is_finite() {
            return Err(CommandError::NotFinite);
        }
        let rect = self.cell_rect(rect, PaintCells::GridPoints)?;
        self.set_heights(rect.points().map(|(x, z)| (x, z, height)).collect())
    }

    /// Stamps a height brush along `points` on the heights of the terrain ([`HeightStroke`], as a view previews it)
    /// and sets the heights it gives.
    fn brush_stroke(
        &mut self,
        tool: BrushTool,
        brush: Brush,
        points: &[[f32; 2]],
    ) -> Result<TerrainUndo, CommandError> {
        let mut stroke = HeightStroke::new(tool, brush, &self.terrain)?;
        for &point in points {
            stroke.push(point)?;
        }
        self.set_heights(stroke.heights())
    }

    /// Sets the heights of grid points `(x, z, height)` (within the grid, finite): in the `.hlm` with the normals of
    /// the game's formula for the changed grid points and those around them, in the terrain, and for the objects on
    /// the terrain. [`CommandError::NothingToChange`] if every grid point has its height already.
    pub(super) fn set_heights(
        &mut self,
        heights: Vec<(usize, usize, f32)>,
    ) -> Result<TerrainUndo, CommandError> {
        let verts_x = self.hlm.verts_x;
        let changed: Vec<(usize, usize, f32)> = heights
            .into_iter()
            .filter(|&(x, z, height)| {
                self.hlm.record(x, z).position[1].to_bits() != height.to_bits()
            })
            .collect();
        if changed.is_empty() {
            return Err(CommandError::NothingToChange);
        }
        let on_ground = self.objects_on_ground();
        let change = self.terrain.set_heights(changed.iter().copied());
        let ring = change
            .vertices(&self.terrain)
            .expect("a changed height changes vertices");

        let mut is_changed = vec![false; verts_x * self.hlm.verts_z];
        for &(x, z, _) in &changed {
            is_changed[z * verts_x + x] = true;
        }
        // The normal of a grid point changes with its own height and the heights of its neighbours.
        let verts_z = self.hlm.verts_z;
        let normal_changes = |x: usize, z: usize| {
            std::iter::once((0, 0))
                .chain(NORMAL_NEIGHBOURS)
                .any(
                    |(dx, dz)| match (x.checked_add_signed(dx), z.checked_add_signed(dz)) {
                        (Some(nx), Some(nz)) if nx < verts_x && nz < verts_z => {
                            is_changed[nz * verts_x + nx]
                        }
                        _ => false,
                    },
                )
        };
        let mut records = Vec::new();
        for (x, z) in ring.points() {
            if !normal_changes(x, z) {
                continue;
            }
            let index = z * verts_x + x;
            let vertex = self.terrain.vertex(x, z);
            records.push((index, self.hlm.records[index].clone()));
            let record = &mut self.hlm.records[index];
            record.position[1] = vertex.position.y;
            record.normal = vertex.normal.to_array();
        }

        let mut objects = Vec::new();
        for (index, guid, before) in on_ground {
            let [x, _, z] = self.wld.object(index).map_or([0.0; 3], |o| o.position);
            let after = self.ground_height(guid, x, z);
            if after.to_bits() != before.to_bits() {
                objects.push((index, self.wld.object_block(index).clone()));
                self.wld.set_object_position(index, [x, after, z]);
            }
        }
        self.terrain_change.merge(&change);
        Ok(TerrainUndo { records, objects })
    }

    /// The objects standing on the terrain: index in the `.wld`, type and [`Document::ground_height`].
    pub(super) fn objects_on_ground(&self) -> Vec<(usize, u32, f32)> {
        (0..self.ids.len())
            .filter_map(|index| {
                let object = self.wld.object(index).ok()?;
                let [x, y, z] = object.position;
                let ground = self.ground_height(object.guid, x, z);
                ((y - ground).abs() < ON_GROUND_TOLERANCE).then_some((index, object.guid, ground))
            })
            .collect()
    }
}
