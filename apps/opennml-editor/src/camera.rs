//! The camera of the map set over the control channel (`editor_camera`), without window and GPU: the request checked
//! against the open level and the limits of the game camera ([`resolve`]), the pose set on the cameras of the map
//! view ([`set`]) and the editor's mirror of those cameras ([`mirror`]).

use glam::{Vec2, Vec3};
use opennml_control::EditorCamera;
use opennml_view::camera::{FreeCamera, GameCamera, camera_state};
use opennml_world::camera::CameraSetup;
use opennml_world::terrain::Terrain;

use crate::editor::Editor;
use crate::query::NO_LEVEL;

/// How far inside its distance limits [`set`] keeps the game camera (world units).
const DISTANCE_MARGIN: f32 = 0.02;
/// How far above its lowest pitch [`set`] keeps the game camera (degrees).
const PITCH_MARGIN_DEG: f32 = 0.001;

/// A camera request checked against the level: the ground point `[x, z]` to look at (a tile resolved to its
/// center), distance, yaw and pitch in degrees (as in `opennml_control::CameraState`), free camera on or off; `None` stays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraPose {
    pub target: Option<[f32; 2]>,
    pub distance: Option<f32>,
    pub yaw_deg: Option<f32>,
    pub pitch_deg: Option<f32>,
    pub free: Option<bool>,
}

/// Checks `request` (already checked with `Command::validate`) against the open level of `editor`: the target on
/// the map, distance and pitch within the limits of the game camera (`camerasetup.ini`). An error without a level
/// and during a test play (its match has its own camera).
pub fn resolve(editor: &Editor, request: &EditorCamera) -> Result<CameraPose, String> {
    let doc = editor.doc.as_ref().ok_or(NO_LEVEL)?;
    if editor.test.is_some() {
        return Err(
            "a test play is running: its match has its own camera, end it first (editor_test_end)"
                .into(),
        );
    }
    let terrain = doc.terrain();
    let params = &terrain.params;
    let (width, depth) = (params.width(), params.depth());
    let target = match (request.target, request.tile) {
        (Some([x, z]), _) => {
            if x > width || z > depth {
                return Err(format!(
                    "target = {:?} outside the map: allowed 0 to {width} along x, 0 to {depth} along z",
                    [x, z]
                ));
            }
            Some([x, z])
        }
        (None, Some([x, z])) => {
            let tiles = [terrain.dim_x(), terrain.dim_z()];
            if x as usize >= tiles[0] || z as usize >= tiles[1] {
                return Err(format!(
                    "tile = [{x}, {z}] outside the map: allowed 0 to {} along x, 0 to {} along z",
                    tiles[0] - 1,
                    tiles[1] - 1
                ));
            }
            Some([
                (x as f32 + 0.5) * params.size_x,
                (z as f32 + 0.5) * params.size_z,
            ])
        }
        (None, None) => None,
    };
    let setup = CameraSetup::load(&editor.vfs);
    if let Some(d) = request
        .distance
        .filter(|d| !(setup.min_zoom..=setup.max_zoom).contains(d))
    {
        return Err(format!(
            "distance = {d} invalid: the game camera allows {} to {}",
            setup.min_zoom, setup.max_zoom
        ));
    }
    if let Some(p) = request
        .pitch_deg
        .filter(|p| !(setup.min_pitch_deg..=setup.max_pitch_deg).contains(p))
    {
        return Err(format!(
            "pitch_deg = {p} invalid: the game camera allows {} to {}",
            setup.min_pitch_deg, setup.max_pitch_deg
        ));
    }
    Ok(CameraPose {
        target,
        distance: request.distance,
        yaw_deg: request.yaw_deg,
        pitch_deg: request.pitch_deg,
        free: request.free,
    })
}

/// Sets `pose` on the game camera `camera` over `terrain`: the target first (distance and angles stay), then
/// distance, yaw and pitch, each left out from the current pose. Then the free camera: on starts it at the eye of the
/// game camera, off drops it; left out, an active free camera starts anew from the moved game camera (as after a
/// jump to an object).
pub fn set(
    camera: &mut GameCamera,
    free: &mut Option<FreeCamera>,
    terrain: &Terrain,
    pose: &CameraPose,
) {
    if let Some([x, z]) = pose.target {
        camera.move_to_keeping_offset(x, z, terrain);
    }
    let reorients = pose.distance.is_some() || pose.yaw_deg.is_some() || pose.pitch_deg.is_some();
    if reorients {
        let current = camera_state(camera);
        // A pose at a limit of the game camera can land just outside it by the rounding of f32 (the pitch counts
        // truncated); its own steps would then refuse every turn and pitch (`GameCamera::is_valid_eye`).
        let setup = &camera.setup;
        let distance = pose
            .distance
            .unwrap_or(current.distance)
            .max(setup.min_zoom + DISTANCE_MARGIN)
            .min(setup.max_zoom - DISTANCE_MARGIN);
        let pitch = pose
            .pitch_deg
            .unwrap_or(current.pitch_deg)
            .max(setup.min_pitch_deg + PITCH_MARGIN_DEG)
            .min(setup.max_pitch_deg)
            .to_radians();
        let yaw = pose.yaw_deg.unwrap_or(current.yaw_deg).to_radians();
        let horizontal = distance * pitch.cos();
        camera.eye = camera.target
            + Vec3::new(
                horizontal * yaw.sin(),
                distance * pitch.sin(),
                horizontal * yaw.cos(),
            );
    }
    let moved = reorients || pose.target.is_some();
    match pose.free.unwrap_or(free.is_some()) {
        false => *free = None,
        true if free.is_none() || moved => *free = Some(FreeCamera::from_game(camera)),
        true => {}
    }
}

/// Mirrors the cameras of the map view (`None` without a map) into `editor`: free camera on, the pose of the game
/// camera and the direction the active camera looks along on the ground.
pub fn mirror(editor: &mut Editor, view: Option<(&GameCamera, Option<&FreeCamera>)>) {
    editor.free_camera = view.is_some_and(|(_, free)| free.is_some());
    editor.camera = view.map(|(camera, _)| camera_state(camera));
    editor.camera_target = editor.camera.as_ref().map(|c| c.target);
    editor.camera_forward = view.and_then(|(camera, free)| ground_forward(camera, free));
}

/// Direction the active camera looks along on the ground (unit vector `[x, z]`); `None` looking straight down.
fn ground_forward(camera: &GameCamera, free: Option<&FreeCamera>) -> Option<[f32; 2]> {
    let direction = match free {
        Some(free) => free.direction(),
        None => camera.target - camera.eye,
    };
    Vec2::new(direction.x, direction.z)
        .try_normalize()
        .map(|d| d.to_array())
}
