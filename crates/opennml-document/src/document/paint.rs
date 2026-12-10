//! Commands that paint a value on cells of the terrain, in a rectangle or with a painting brush: the ground texture
//! of tiles (`TEX_GUID` in the `.tlm`) and the tint of grid points (`COLOR_GUID` of the `.hlm` records; only that
//! field of a record changes, its position and normal keep their bytes).
//!
//! As for the heights ([`super::terrain`]), the document changes the file and its [`Terrain`] alike and adds the
//! change to [`Document::take_terrain_change`]; undo keeps the values from before (also those the project file does
//! not know), so it is byte-identical.
//!
//! [`Terrain`]: opennml_world::terrain::Terrain

use opennml_world::terrain::GridRect;

use super::Document;
use super::tint::NO_TINT;
use crate::brush::{Brush, PaintCells, PaintStroke};
use crate::command::CommandError;

/// What a painting command paints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::document) enum Layer {
    /// The ground texture of tiles.
    Textures,
    /// The tint of grid points.
    Tints,
}

impl Layer {
    /// The cells of the layer.
    fn cells(self) -> PaintCells {
        match self {
            Self::Textures => PaintCells::Tiles,
            Self::Tints => PaintCells::GridPoints,
        }
    }
}

/// What puts the painted cells before a command back.
#[derive(Debug, Clone)]
pub(in crate::document) struct PaintUndo {
    layer: Layer,
    /// Value of the cells before the command (index in the file: `.tlm` tile or `.hlm` record).
    cells: Vec<(usize, u32)>,
}

impl Document {
    /// Paints `value` (a `TEX_GUID`, a `COLOR_GUID` or [`NO_TINT`]) on the cells of `rect` (`[x0, z0, x1, z1]`,
    /// inclusive): [`CommandError::InvalidRect`] for a rectangle outside the cells.
    pub(super) fn paint_rect(
        &mut self,
        layer: Layer,
        rect: [u32; 4],
        value: u32,
    ) -> Result<PaintUndo, CommandError> {
        let rect = self.cell_rect(rect, layer.cells())?;
        self.paint(layer, rect.points().collect(), value)
    }

    /// Stamps the painting brush along `points` ([`PaintStroke`], as a view previews it) and paints `value` on the
    /// cells it hits.
    pub(super) fn paint_stroke(
        &mut self,
        layer: Layer,
        value: u32,
        brush: Brush,
        points: &[[f32; 2]],
    ) -> Result<PaintUndo, CommandError> {
        let mut stroke = PaintStroke::new(layer.cells(), brush, &self.terrain)?;
        for &point in points {
            stroke.push(point)?;
        }
        self.paint(layer, stroke.hits(), value)
    }

    /// Puts the cells before a painting command back.
    pub(super) fn revert_paint(&mut self, undo: PaintUndo) {
        self.write_cells(undo.layer, undo.cells);
    }

    /// The cells of `rect` (`[x0, z0, x1, z1]`, inclusive) if it is a rectangle within the cells of the map.
    pub(super) fn cell_rect(
        &self,
        rect: [u32; 4],
        cells: PaintCells,
    ) -> Result<GridRect, CommandError> {
        let (count_x, count_z) = cells.count(&self.terrain);
        let (max_x, max_z) = (count_x - 1, count_z - 1);
        let [x0, z0, x1, z1] = rect.map(|v| v as usize);
        if x0 > x1 || z0 > z1 || x1 > max_x || z1 > max_z {
            return Err(CommandError::InvalidRect {
                rect,
                max_x: max_x as u32,
                max_z: max_z as u32,
            });
        }
        Ok(GridRect::new(x0, z0, x1, z1))
    }

    /// Paints `value` on cells `(x, z)` (within the map) in the file and the terrain. [`CommandError::UnknownTexture`]
    /// or [`CommandError::UnknownColor`] for a value the project file does not know, [`CommandError::NothingToChange`]
    /// if every cell has it already.
    fn paint(
        &mut self,
        layer: Layer,
        cells: Vec<(usize, usize)>,
        value: u32,
    ) -> Result<PaintUndo, CommandError> {
        match layer {
            Layer::Textures if !self.project.textures.contains_key(&value) => {
                return Err(CommandError::UnknownTexture(value));
            }
            Layer::Tints if value != NO_TINT && !self.project.colors.contains_key(&value) => {
                return Err(CommandError::UnknownColor(value));
            }
            Layer::Textures | Layer::Tints => {}
        }
        let width = layer.cells().count(&self.terrain).0;
        let before: Vec<(usize, u32)> = cells
            .iter()
            .map(|&(x, z)| z * width + x)
            .map(|index| (index, self.cell(layer, index)))
            .filter(|&(_, old)| old != value)
            .collect();
        if before.is_empty() {
            return Err(CommandError::NothingToChange);
        }
        self.write_cells(layer, before.iter().map(|&(index, _)| (index, value)));
        Ok(PaintUndo {
            layer,
            cells: before,
        })
    }

    /// The value of cell `index` in the file.
    fn cell(&self, layer: Layer, index: usize) -> u32 {
        match layer {
            Layer::Textures => self.tlm.guids[index],
            Layer::Tints => self.hlm.records[index].color_guid,
        }
    }

    /// Writes the values `(index, value)` into the file and the terrain and adds the terrain's change.
    fn write_cells(&mut self, layer: Layer, cells: impl IntoIterator<Item = (usize, u32)>) {
        let cells: Vec<(usize, u32)> = cells.into_iter().collect();
        let width = layer.cells().count(&self.terrain).0;
        let at = |index: usize| (index % width, index / width);
        let change = match layer {
            Layer::Textures => {
                let tiles: Vec<_> = cells
                    .iter()
                    .map(|&(index, guid)| {
                        let (x, z) = at(index);
                        (x, z, self.known_texture(guid))
                    })
                    .collect();
                self.terrain.set_tiles(tiles)
            }
            Layer::Tints => {
                let tints: Vec<_> = cells
                    .iter()
                    .map(|&(index, guid)| {
                        let (x, z) = at(index);
                        (x, z, self.color_rgb(guid))
                    })
                    .collect();
                self.terrain.set_tints(tints)
            }
        };
        for (index, value) in cells {
            match layer {
                Layer::Textures => self.tlm.guids[index] = value,
                Layer::Tints => self.hlm.records[index].color_guid = value,
            }
        }
        self.terrain_change.merge(&change);
    }
}
