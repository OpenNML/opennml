//! Mouse picking in the map view. The searches are methods of [`MapView`](crate::map::MapView):
//! `hovered` (object under the mouse: with a simulation its click target, without one the ray test of all objects
//! with triangles), `pick_target` and `pick_right_click_target` (the two target searches of the game), `pick_ray`
//! (sight ray through a window pixel) and `ground_point` (terrain or water surface under the mouse). Here: the
//! description of the object found, as an overlay line and for the state snapshot.

pub use opennml_render::pick::PickRay;
pub use opennml_world::level::PlacedObject;

use opennml_control::HoveredObject;

/// Overlay line of the game object under the mouse.
pub fn describe_object(o: &PlacedObject) -> String {
    let player = o.player.map_or("-".to_string(), |p| p.to_string());
    format!(
        "{} (GUID {}) #{} | Player {player} | ({:.0}, {:.0}, {:.0}) | {}",
        o.type_name, o.guid, o.index, o.position.x, o.position.y, o.position.z, o.model
    )
}

/// The same object, structured for the state snapshot, with base module and shadow kind.
pub fn object_state(o: &PlacedObject, base_module: Option<&str>, shadow_kind: u8) -> HoveredObject {
    HoveredObject {
        type_name: o.type_name.clone(),
        guid: o.guid,
        index: o.index,
        player: o.player,
        position: o.position.to_array(),
        model: o.model.clone(),
        base_module: base_module.map(str::to_string),
        parts: o.parts.clone(),
        shadow_kind,
        sim_id: o.sim_id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Affine3A, Vec3};
    use opennml_world::level::ObjectClass;

    fn palm() -> PlacedObject {
        PlacedObject {
            index: 12,
            guid: 1234,
            class: ObjectClass::Game,
            type_name: "Palm".into(),
            name: None,
            model: "data/r3d/palme.rdo".into(),
            player: Some(8),
            parts: vec![1234],
            no_shadow: false,
            position: Vec3::new(4100.4, 120.0, 2049.6),
            rotation: Vec3::ZERO,
            transform: Affine3A::IDENTITY,
            sim_id: None,
        }
    }

    #[test]
    fn hovered_object_line_and_state_describe_the_same_object() {
        assert_eq!(
            describe_object(&palm()),
            "Palm (GUID 1234) #12 | Player 8 | (4100, 120, 2050) | data/r3d/palme.rdo"
        );
        let state = object_state(&palm(), Some("Natur"), 1);
        assert_eq!(state.base_module.as_deref(), Some("Natur"));
        assert_eq!((state.parts.clone(), state.shadow_kind), (vec![1234], 1));
        assert_eq!(
            (
                state.type_name.as_str(),
                state.guid,
                state.index,
                state.player
            ),
            ("Palm", 1234, 12, Some(8))
        );
        assert_eq!(state.position, [4100.4, 120.0, 2049.6]);
        let neutral = PlacedObject {
            player: None,
            ..palm()
        };
        assert!(describe_object(&neutral).contains("Player -"));
    }
}
