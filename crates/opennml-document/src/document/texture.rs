//! The ground textures of the tiles (`.tlm`) as the document reads them; painting them is in [`super::paint`].

use super::Document;

impl Document {
    /// The ground texture of the tile under the world position `[x, z]`: `TEX_GUID` of the project file, `None`
    /// outside the map or for a GUID the project file does not know. The pipette of the editor takes it.
    pub fn texture_at(&self, x: f32, z: f32) -> Option<u32> {
        let [tx, tz] = self.tile_at(x, z)?;
        self.terrain.tile(tx, tz)
    }

    /// `Some(guid)` if the project file knows the texture (as the terrain holds it).
    pub(super) fn known_texture(&self, guid: u32) -> Option<u32> {
        self.project.textures.contains_key(&guid).then_some(guid)
    }
}
