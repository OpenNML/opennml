//! Effect and shadow counts of the map view and the browsers for the state snapshot (`opennml_control`).

use opennml_control::{EffectState, ShadowState};
use opennml_effects::world::EffectCounts;
use opennml_render::ShadowStats;

/// `particles_quality` reported by the model and effect browsers: they create all effects
/// regardless of the setting.
pub const BROWSER_EFFECT_QUALITY: u8 = 2;

/// Effect counts for the state snapshot.
pub fn effect_state(
    quality: u8,
    counts: &EffectCounts,
    quads: usize,
    models: usize,
) -> EffectState {
    EffectState {
        quality,
        owned: counts.owned,
        world: counts.world,
        surf: counts.surf,
        fish: counts.fish,
        eagles: counts.eagles,
        particles: counts.particles,
        frozen: counts.frozen,
        quads,
        models,
    }
}

/// Shadow counts for the state snapshot.
pub fn shadow_state(quality: u8, stats: &ShadowStats) -> ShadowState {
    ShadowState {
        quality,
        kinds: stats.kinds,
        decals: stats.decals,
        groundplanes: stats.groundplanes,
        specials: stats.specials,
        persistent: stats.persistent,
        per_frame: stats.per_frame,
        rendered: stats.rendered,
        atlas_used: stats.atlas_used,
        atlas_capacity: stats.atlas_capacity,
        atlas_full: stats.atlas_full,
    }
}
