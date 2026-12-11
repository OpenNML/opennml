//! What a view shows while it previews a change of the terrain that is not a command yet (a brush stroke being
//! dragged): where the objects on the terrain would stand.

use opennml_world::terrain::Terrain;

use super::Document;
use crate::command::ObjectId;

impl Document {
    /// The objects standing on the terrain that a terrain command giving the document the heights of `terrain` would
    /// move, with the position it would give them, in file order. `terrain` is a terrain of the same level with
    /// other heights, e.g. a copy of [`Document::terrain`] with the heights of a stroke being dragged; objects keep
    /// `x` and `z` and get [`Document::ground_height`] on it.
    pub fn objects_following(&self, terrain: &Terrain) -> Vec<(ObjectId, [f32; 3])> {
        self.objects_on_ground()
            .into_iter()
            .filter_map(|(index, guid, before)| {
                let [x, _, z] = self.wld.object(index).ok()?.position;
                let after = self.ground_height_on(terrain, guid, x, z);
                (after.to_bits() != before.to_bits()).then(|| (self.ids[index], [x, after, z]))
            })
            .collect()
    }
}
