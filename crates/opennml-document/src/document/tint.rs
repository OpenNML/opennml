//! The tints of the grid points (`COLOR_GUID` of the `.hlm` records) as the document reads them, and the colors of
//! the project file they come from; painting them is in [`super::paint`].

use std::collections::BTreeMap;

use opennml_formats::prj::ProjectColor;

use super::Document;

/// `COLOR_GUID` of a grid point without a tint.
pub(super) const NO_TINT: u32 = u32::MAX;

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
        let [gx, gz] = self.grid_point_at(x, z)?;
        let guid = self.hlm.record(gx, gz).color_guid;
        Some(self.known_color(guid))
    }

    /// `Some(guid)` if the project file knows the color, `None` for no tint or an unknown GUID.
    fn known_color(&self, guid: u32) -> Option<u32> {
        self.project.colors.contains_key(&guid).then_some(guid)
    }

    /// The color a `COLOR_GUID` gives a grid point, as the terrain holds it (`None`: white).
    pub(super) fn color_rgb(&self, guid: u32) -> Option<[u8; 3]> {
        self.project.colors.get(&guid).map(ProjectColor::rgb)
    }
}
