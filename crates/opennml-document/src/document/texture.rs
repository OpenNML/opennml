//! Commands on the ground textures of the tiles (`.tlm`): in a rectangle and with the texture brush.
//!
//! As for the heights ([`super::terrain`]), the document changes the `.tlm` and its [`Terrain`] alike and adds the
//! change to [`Document::take_terrain_change`]; undo keeps the GUIDs from before (also those the project file does not
//! know), so it is byte-identical.
//!
//! [`Terrain`]: opennml_world::terrain::Terrain

use opennml_world::terrain::GridRect;

use super::Document;
use super::history::Undo;
use crate::brush::{Brush, BrushTool, PaintCells, PaintStroke};
use crate::command::{Command, CommandError};

/// What puts the ground textures before a command back.
#[derive(Debug, Clone, Default)]
pub(in crate::document) struct TextureUndo {
    /// `TEX_GUID` of the tiles before the command (index in the `.tlm`).
    tiles: Vec<(usize, u32)>,
}

impl Document {
    /// Carries out a ground texture command; `None` for other commands. Checks everything before changing anything.
    pub(super) fn apply_textures(
        &mut self,
        command: &Command,
    ) -> Option<Result<Undo, CommandError>> {
        let result = match command {
            Command::SetTextureRect { rect, guid } => self.set_texture_rect(*rect, *guid),
            Command::BrushStroke {
                tool: BrushTool::Texture { guid },
                brush,
                points,
            } => self.texture_stroke(*guid, *brush, points),
            _ => return None,
        };
        Some(result.map(Undo::Textures))
    }

    /// Puts the ground textures before a command back.
    pub(super) fn revert_textures(&mut self, undo: TextureUndo) {
        let dim_x = self.tlm.dim_x;
        let tiles: Vec<(usize, usize, Option<u32>)> = undo
            .tiles
            .iter()
            .map(|&(index, guid)| (index % dim_x, index / dim_x, self.known_texture(guid)))
            .collect();
        let change = self.terrain.set_tiles(tiles);
        self.terrain_change.merge(&change);
        for (index, guid) in undo.tiles {
            self.tlm.guids[index] = guid;
        }
    }

    /// The ground texture of the tile under the world position `[x, z]`: `TEX_GUID` of the project file, `None`
    /// outside the map or for a GUID the project file does not know. The pipette of the editor takes it.
    pub fn texture_at(&self, x: f32, z: f32) -> Option<u32> {
        let (tx, tz) = self.tile_at(x, z)?;
        self.terrain.tile(tx, tz)
    }

    /// The tile under the world position `[x, z]`, `None` outside the map.
    fn tile_at(&self, x: f32, z: f32) -> Option<(usize, usize)> {
        let params = &self.terrain.params;
        let (tx, tz) = ((x / params.size_x).floor(), (z / params.size_z).floor());
        let inside = |t: f32, dim: usize| t >= 0.0 && t < dim as f32;
        (inside(tx, self.terrain.dim_x()) && inside(tz, self.terrain.dim_z()))
            .then_some((tx as usize, tz as usize))
    }

    /// `Some(guid)` if the project file knows the texture (as the terrain holds it).
    fn known_texture(&self, guid: u32) -> Option<u32> {
        self.project.textures.contains_key(&guid).then_some(guid)
    }

    /// The tiles of `rect` (`[x0, z0, x1, z1]`, inclusive) if it is a rectangle within the map.
    fn tile_rect(&self, rect: [u32; 4]) -> Result<GridRect, CommandError> {
        let (max_x, max_z) = (self.terrain.dim_x() - 1, self.terrain.dim_z() - 1);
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

    fn set_texture_rect(&mut self, rect: [u32; 4], guid: u32) -> Result<TextureUndo, CommandError> {
        let rect = self.tile_rect(rect)?;
        self.set_textures(rect.points().collect(), guid)
    }

    /// Stamps the texture brush along `points` ([`PaintStroke`] on the tiles, as a view previews it) and gives the
    /// tiles it hits the texture.
    fn texture_stroke(
        &mut self,
        guid: u32,
        brush: Brush,
        points: &[[f32; 2]],
    ) -> Result<TextureUndo, CommandError> {
        let mut stroke = PaintStroke::new(PaintCells::Tiles, brush, &self.terrain)?;
        for &point in points {
            stroke.push(point)?;
        }
        self.set_textures(stroke.hits(), guid)
    }

    /// Gives tiles `(x, z)` (within the map) the texture `guid` in the `.tlm` and the terrain.
    /// [`CommandError::UnknownTexture`] for a texture the project file does not know,
    /// [`CommandError::NothingToChange`] if every tile has it already.
    fn set_textures(
        &mut self,
        tiles: Vec<(usize, usize)>,
        guid: u32,
    ) -> Result<TextureUndo, CommandError> {
        if !self.project.textures.contains_key(&guid) {
            return Err(CommandError::UnknownTexture(guid));
        }
        let dim_x = self.tlm.dim_x;
        let before: Vec<(usize, u32)> = tiles
            .iter()
            .map(|&(x, z)| z * dim_x + x)
            .filter(|&index| self.tlm.guids[index] != guid)
            .map(|index| (index, self.tlm.guids[index]))
            .collect();
        if before.is_empty() {
            return Err(CommandError::NothingToChange);
        }
        let change = self.terrain.set_tiles(
            before
                .iter()
                .map(|&(index, _)| (index % dim_x, index / dim_x, Some(guid))),
        );
        for &(index, _) in &before {
            self.tlm.guids[index] = guid;
        }
        self.terrain_change.merge(&change);
        Ok(TextureUndo { tiles: before })
    }
}
