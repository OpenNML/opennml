//! Cameras of the map view: the game camera (`GameCamera`, moved by [`CameraController`] like
//! `GameEngine_UpdateCamera` `0x0043C7C0`) and the free camera ([`FreeCamera`], switched with
//! [`toggle_free_camera`]). [`advance_camera`] moves the active one for a frame. The types live in `opennml_world`
//! and `opennml_client` (the game uses them too); the conversions into the state snapshot are here.

pub use opennml_client::game::input::{
    CameraController, CameraInput, CameraKeys, FreeCamera, FreeInput,
};
pub use opennml_client::game_session::{FrameInput, advance_camera};
pub use opennml_world::camera::{AspectMode, GameCamera};

use opennml_control::{CameraState, FreeCameraState};

/// Switches between the game camera and the free camera (F2 in the viewer): without a free camera one starts at
/// the eye and in the view direction of `camera`; with one it is dropped and the game camera shows the map again,
/// unchanged.
pub fn toggle_free_camera(free: &mut Option<FreeCamera>, camera: &GameCamera) {
    *free = match free {
        Some(_) => None,
        None => Some(FreeCamera::from_game(camera)),
    };
}

/// Original camera: distance, pitch, rotation (direction target -> eye, `atan2(x, z)` in degrees),
/// target and eye.
pub fn camera_state(camera: &GameCamera) -> CameraState {
    let offset = camera.eye - camera.target;
    CameraState {
        distance: camera.distance(),
        pitch_deg: camera.pitch_deg(),
        yaw_deg: offset.x.atan2(offset.z).to_degrees(),
        target: camera.target.to_array(),
        eye: camera.eye.to_array(),
    }
}

pub fn free_camera_state(free: &FreeCamera) -> FreeCameraState {
    FreeCameraState {
        position: free.position.to_array(),
        yaw_deg: free.yaw.to_degrees(),
        pitch_deg: free.pitch.to_degrees(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn the_free_camera_starts_where_the_game_camera_looks_and_toggles_off_again() {
        let (camera, _) = opennml_client::game::input::testkit::setup();
        let mut free = None;
        toggle_free_camera(&mut free, &camera);
        let started = free.clone().expect("free camera on");
        assert_eq!(started.position, camera.eye);
        let toward_target = (camera.target - camera.eye).normalize();
        assert!(
            started.direction().distance(toward_target) < 1e-4,
            "{:?} vs {toward_target:?}",
            started.direction()
        );
        toggle_free_camera(&mut free, &camera);
        assert_eq!(free, None);
    }

    #[test]
    fn camera_yaw_follows_the_eye_around_the_target() {
        let (mut camera, _) = opennml_client::game::input::testkit::setup();
        let before = camera_state(&camera);
        assert!((before.distance - camera.distance()).abs() < 1e-3);
        assert_eq!(before.target, camera.target.to_array());
        // `GameCamera::yaw` rotates by angle * 1.5 with the game's rotation matrix (+x -> +z, quirk O-331); `yaw_deg`
        // (`atan2(x, z)`) decreases in the process.
        assert!(camera.yaw(0.1));
        let after = camera_state(&camera);
        let turned = (after.yaw_deg - before.yaw_deg + 540.0) % 360.0 - 180.0;
        assert!((turned + 0.15_f32.to_degrees()).abs() < 1e-2, "{turned}");
        assert!((after.pitch_deg - before.pitch_deg).abs() < 1e-3);
    }

    #[test]
    fn free_camera_angles_are_degrees() {
        let free = FreeCamera {
            position: Vec3::new(1.0, 2.0, 3.0),
            yaw: std::f32::consts::FRAC_PI_2,
            pitch: -0.5,
        };
        let state = free_camera_state(&free);
        assert_eq!(state.position, [1.0, 2.0, 3.0]);
        assert!((state.yaw_deg - 90.0).abs() < 1e-4);
        assert!((state.pitch_deg + 0.5_f32.to_degrees()).abs() < 1e-4);
    }
}
