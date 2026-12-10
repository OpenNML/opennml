//! Commands on the tints of the grid points (`COLOR_GUID` of the `.hlm` records): in a rectangle and with the tint
//! brush.
//!
//! As for the ground textures ([`super::texture`]), the document changes the `.hlm` and its [`Terrain`] alike and
//! adds the change to [`Document::take_terrain_change`]; only the color GUID of a record changes, its position and
//! normal keep their bytes. Undo keeps the GUIDs from before (also those the project file does not know), so it is
//! byte-identical.
//!
//! [`Terrain`]: opennml_world::terrain::Terrain

use std::collections::BTreeMap;

use opennml_formats::prj::ProjectColor;

use super::Document;
use super::history::Undo;
use crate::brush::{Brush, BrushTool, PaintCells, PaintStroke};
use crate::command::{Command, CommandError};

/// `COLOR_GUID` of a grid point without a tint.
const NO_TINT: u32 = u32::MAX;

/// What puts the tints before a command back.
#[derive(Debug, Clone, Default)]
pub(in crate::document) struct TintUndo {
    /// `COLOR_GUID` of the grid points before the command (index in the `.hlm`).
    points: Vec<(usize, u32)>,
}

impl Document {
    /// The colors of the project file (`[COLOR]`, by `COLOR_GUID`): the tints a grid point can take.
    pub fn project_colors(&self) -> &BTreeMap<u32, ProjectColor> {
        &self.project.colors
    }

    /// The tint of grid point `(x, z)` as the `.hlm` holds it: its `COLOR_GUID`, also one the project file does not
    /// know; `None` without a tint. Panics outside the grid.
    pub fn tint(&self, x: usize, z: usize) -> Option<u32> {
        let guid = self.hlm.record(x, z).color_guid;
        (guid != NO_TINT).then_some(guid)
    }

    /// The tint of the grid point nearest to the world position `[x, z]`: `Some(Some(color))` with the `COLOR_GUID`
    /// of the project file, `Some(None)` without a tint (also for a GUID the project file does not know: the game
    /// draws it white), `None` outside the map. The pipette of the editor takes it.
    pub fn tint_at(&self, x: f32, z: f32) -> Option<Option<u32>> {
        let params = &self.terrain.params;
        let inside = |v: f32, size: f32, dim: usize| v >= 0.0 && v <= size * dim as f32;
        if !(inside(x, params.size_x, self.terrain.dim_x())
            && inside(z, params.size_z, self.terrain.dim_z()))
        {
            return None;
        }
        let (gx, gz) = (
            (x / params.size_x).round() as usize,
            (z / params.size_z).round() as usize,
        );
        let guid = self.hlm.record(gx, gz).color_guid;
        Some(self.known_color(guid))
    }

    /// Carries out a tint command; `None` for other commands. Checks everything before changing anything.
    pub(super) fn apply_tints(&mut self, command: &Command) -> Option<Result<Undo, CommandError>> {
        let result = match command {
            Command::SetTintRect { rect, color } => self.set_tint_rect(*rect, *color),
            Command::BrushStroke {
                tool: BrushTool::Tint { color },
                brush,
                points,
            } => self.tint_stroke(*color, *brush, points),
            _ => return None,
        };
        Some(result.map(Undo::Tints))
    }

    /// Puts the tints before a command back.
    pub(super) fn revert_tints(&mut self, undo: TintUndo) {
        let verts_x = self.hlm.verts_x;
        let tints: Vec<(usize, usize, Option<[u8; 3]>)> = undo
            .points
            .iter()
            .map(|&(index, guid)| (index % verts_x, index / verts_x, self.color_rgb(guid)))
            .collect();
        let change = self.terrain.set_tints(tints);
        self.terrain_change.merge(&change);
        for (index, guid) in undo.points {
            self.hlm.records[index].color_guid = guid;
        }
    }

    /// `Some(guid)` if the project file knows the color, `None` for no tint or an unknown GUID.
    fn known_color(&self, guid: u32) -> Option<u32> {
        self.project.colors.contains_key(&guid).then_some(guid)
    }

    /// The color a `COLOR_GUID` gives a grid point, as the terrain holds it (`None`: white).
    fn color_rgb(&self, guid: u32) -> Option<[u8; 3]> {
        self.project.colors.get(&guid).map(ProjectColor::rgb)
    }

    fn set_tint_rect(
        &mut self,
        rect: [u32; 4],
        color: Option<u32>,
    ) -> Result<TintUndo, CommandError> {
        let rect = self.grid_rect(rect)?;
        self.set_tints(rect.points().collect(), color)
    }

    /// Stamps the tint brush along `points` ([`PaintStroke`] on the grid points, as a view previews it) and gives
    /// the grid points it hits the tint.
    fn tint_stroke(
        &mut self,
        color: Option<u32>,
        brush: Brush,
        points: &[[f32; 2]],
    ) -> Result<TintUndo, CommandError> {
        let mut stroke = PaintStroke::new(PaintCells::GridPoints, brush, &self.terrain)?;
        for &point in points {
            stroke.push(point)?;
        }
        self.set_tints(stroke.hits(), color)
    }

    /// Gives grid points `(x, z)` (within the grid) the tint `color` in the `.hlm` and the terrain.
    /// [`CommandError::UnknownColor`] for a color the project file does not know, [`CommandError::NothingToChange`]
    /// if every grid point has it already.
    fn set_tints(
        &mut self,
        points: Vec<(usize, usize)>,
        color: Option<u32>,
    ) -> Result<TintUndo, CommandError> {
        if let Some(guid) = color
            && !self.project.colors.contains_key(&guid)
        {
            return Err(CommandError::UnknownColor(guid));
        }
        let guid = color.unwrap_or(NO_TINT);
        let verts_x = self.hlm.verts_x;
        let before: Vec<(usize, u32)> = points
            .iter()
            .map(|&(x, z)| z * verts_x + x)
            .filter(|&index| self.hlm.records[index].color_guid != guid)
            .map(|index| (index, self.hlm.records[index].color_guid))
            .collect();
        if before.is_empty() {
            return Err(CommandError::NothingToChange);
        }
        let rgb = self.color_rgb(guid);
        let change = self.terrain.set_tints(
            before
                .iter()
                .map(|&(index, _)| (index % verts_x, index / verts_x, rgb)),
        );
        for &(index, _) in &before {
            self.hlm.records[index].color_guid = guid;
        }
        self.terrain_change.merge(&change);
        Ok(TintUndo { points: before })
    }
}
