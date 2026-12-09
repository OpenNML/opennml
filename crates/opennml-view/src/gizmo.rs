//! Gizmo of a selection in the map view: two arrows along the ground axes X and Z, a square between them to move
//! freely on the ground, and a ring to turn about the vertical axis. The handles have a fixed size on the screen,
//! whatever the distance of the camera.
//!
//! [`Gizmo::layout`] projects the handles onto the screen (points), [`Gizmo::hit`] finds the handle under the
//! pointer and [`Gizmo::paint`] draws them. [`GizmoDrag`] follows a drag on a handle on the horizontal plane through
//! the center ([`plane_point`]); [`GizmoDrag::edit`] is the change at the release, [`GizmoEdit::apply`] its effect on
//! one object. The drag changes nothing by itself: the host previews the edit and turns it into one command when the
//! button is released.

use glam::{Mat4, Vec2, Vec3, Vec4};
use opennml_world::math::game_rotation_y;

/// Length of the arrows (points).
pub const ARROW_LENGTH: f32 = 90.0;
/// Gap between the center and the start of the arrows (points).
const ARROW_START: f32 = 16.0;
/// Corners of the square between the arrows along both axes (points from the center).
const PLANE_FROM: f32 = 22.0;
const PLANE_TO: f32 = 46.0;
/// Radius of the ring (points, across the screen).
pub const RING_RADIUS: f32 = 112.0;
const RING_SEGMENTS: usize = 64;
/// Distance from a handle within which the pointer hits it (points).
const HIT_TOLERANCE: f32 = 7.0;

/// A handle of the gizmo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    /// Arrow along the ground axis X: moves along X only.
    AxisX,
    /// Arrow along the ground axis Z: moves along Z only.
    AxisZ,
    /// Square between the arrows: moves freely on the ground.
    Plane,
    /// Ring: turns about the vertical axis.
    Ring,
}

/// The handles of a gizmo projected onto the screen (points).
#[derive(Debug, Clone, PartialEq)]
pub struct Gizmo {
    pub center: egui::Pos2,
    /// Start and end of the arrows.
    pub axis_x: [egui::Pos2; 2],
    pub axis_z: [egui::Pos2; 2],
    /// Corners of the square between the arrows, in order.
    pub plane: [egui::Pos2; 4],
    /// Closed line of the ring.
    pub ring: Vec<egui::Pos2>,
}

/// Screen point (points) of the world point `p`; `None` behind the camera. `size`: pixels of the view, `ppp`: pixels
/// per point.
pub fn project(view_projection: Mat4, p: Vec3, size: (u32, u32), ppp: f32) -> Option<egui::Pos2> {
    let clip = view_projection * Vec4::new(p.x, p.y, p.z, 1.0);
    (clip.w > 0.0).then(|| {
        let ndc = clip.truncate() / clip.w;
        egui::pos2(
            (ndc.x + 1.0) * 0.5 * size.0 as f32 / ppp,
            (1.0 - ndc.y) * 0.5 * size.1 as f32 / ppp,
        )
    })
}

impl Gizmo {
    /// The gizmo at the world point `center` seen with `view` and `projection`; `None` if it lies behind the camera.
    /// One world length is taken for all handles: the one that spans a point across the screen at the center, so the
    /// gizmo keeps its size on the screen and is foreshortened like the ground.
    pub fn layout(
        center: Vec3,
        view: Mat4,
        projection: Mat4,
        size: (u32, u32),
        ppp: f32,
    ) -> Option<Self> {
        let view_projection = projection * view;
        let at = |p: Vec3| project(view_projection, p, size, ppp);
        let screen_center = at(center)?;
        let right = view.inverse().x_axis.truncate().normalize_or_zero();
        let across = at(center + right)?.distance(screen_center);
        if !(across.is_finite() && across > 0.0) {
            return None;
        }
        // World units per point at the center.
        let unit = 1.0 / across;
        let ground = |x: f32, z: f32| at(center + Vec3::new(x * unit, 0.0, z * unit));
        let ring = (0..=RING_SEGMENTS)
            .map(|k| {
                let angle = k as f32 / RING_SEGMENTS as f32 * std::f32::consts::TAU;
                ground(angle.cos() * RING_RADIUS, angle.sin() * RING_RADIUS)
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            center: screen_center,
            axis_x: [ground(ARROW_START, 0.0)?, ground(ARROW_LENGTH, 0.0)?],
            axis_z: [ground(0.0, ARROW_START)?, ground(0.0, ARROW_LENGTH)?],
            plane: [
                ground(PLANE_FROM, PLANE_FROM)?,
                ground(PLANE_TO, PLANE_FROM)?,
                ground(PLANE_TO, PLANE_TO)?,
                ground(PLANE_FROM, PLANE_TO)?,
            ],
            ring,
        })
    }

    /// The handle under the pointer `pos` (points): arrows first, then the square, then the ring.
    pub fn hit(&self, pos: egui::Pos2) -> Option<Handle> {
        let near = |[a, b]: [egui::Pos2; 2]| segment_distance(pos, a, b) <= HIT_TOLERANCE;
        if near(self.axis_x) {
            Some(Handle::AxisX)
        } else if near(self.axis_z) {
            Some(Handle::AxisZ)
        } else if inside(pos, &self.plane) {
            Some(Handle::Plane)
        } else if self
            .ring
            .windows(2)
            .any(|w| segment_distance(pos, w[0], w[1]) <= HIT_TOLERANCE)
        {
            Some(Handle::Ring)
        } else {
            None
        }
    }

    /// Draws the gizmo; `highlighted`: the handle under the pointer or being dragged.
    pub fn paint(&self, painter: &egui::Painter, highlighted: Option<Handle>) {
        use egui::{Color32, Shape, Stroke};
        let lit = Color32::from_rgb(255, 235, 80);
        let color = |handle: Handle, base: Color32| {
            if highlighted == Some(handle) {
                lit
            } else {
                base
            }
        };
        let width = |handle: Handle| {
            if highlighted == Some(handle) {
                4.0
            } else {
                2.5
            }
        };
        let ring = color(Handle::Ring, Color32::from_rgb(80, 200, 90));
        painter.add(Shape::line(
            self.ring.clone(),
            Stroke::new(width(Handle::Ring), ring),
        ));
        let plane = color(Handle::Plane, Color32::from_rgb(230, 190, 60));
        painter.add(Shape::convex_polygon(
            self.plane.to_vec(),
            plane.gamma_multiply(0.35),
            Stroke::new(1.5, plane),
        ));
        for (handle, [start, end], base) in [
            (Handle::AxisX, self.axis_x, Color32::from_rgb(225, 65, 60)),
            (Handle::AxisZ, self.axis_z, Color32::from_rgb(70, 120, 235)),
        ] {
            let color = color(handle, base);
            let direction = (end - start).normalized();
            let side = direction.rot90();
            let base = end - direction * 13.0;
            painter.line_segment([start, base], Stroke::new(width(handle), color));
            painter.add(Shape::convex_polygon(
                vec![end, base + side * 6.0, base - side * 6.0],
                color,
                Stroke::NONE,
            ));
        }
        painter.circle_filled(self.center, 3.0, Color32::WHITE);
    }
}

/// Distance of `p` from the segment `a`-`b`.
fn segment_distance(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() > 0.0 {
        ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + ab * t)
}

/// Is `p` inside the convex polygon `corners` (either orientation)?
fn inside(p: egui::Pos2, corners: &[egui::Pos2]) -> bool {
    let sides: Vec<f32> = corners
        .iter()
        .zip(corners.iter().cycle().skip(1))
        .map(|(&a, &b)| (b - a).x * (p - a).y - (b - a).y * (p - a).x)
        .collect();
    sides.iter().all(|&s| s >= 0.0) || sides.iter().all(|&s| s <= 0.0)
}

/// Ground point `(x, z)` where the ray from `origin` along `direction` meets the horizontal plane at `height`; `None`
/// if the ray runs parallel to it or away from it.
pub fn plane_point(origin: Vec3, direction: Vec3, height: f32) -> Option<Vec2> {
    if direction.y.abs() < 1e-6 {
        return None;
    }
    let t = (height - origin.y) / direction.y;
    (t > 0.0).then(|| {
        let p = origin + direction * t;
        Vec2::new(p.x, p.z)
    })
}

/// The change a drag on the gizmo makes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GizmoEdit {
    /// Move by `(x, z)` on the ground.
    Move(Vec2),
    /// Turn by `angle` (radians, the sense of `OBJ_YROT`) about the vertical axis through the ground point `center`.
    Rotate { center: Vec2, angle: f32 },
}

impl GizmoEdit {
    /// Ground position `(x, z)` and rotation about the vertical axis (radians) of an object after the edit.
    pub fn apply(&self, position: Vec2, rotation_y: f32) -> (Vec2, f32) {
        match *self {
            Self::Move(offset) => (position + offset, rotation_y),
            Self::Rotate { center, angle } => {
                // The turn of the world matrix of an object about the vertical axis.
                let d = position - center;
                let turned = game_rotation_y(angle) * Vec3::new(d.x, 0.0, d.y);
                (
                    center + Vec2::new(turned.x, turned.z),
                    (rotation_y + angle).rem_euclid(std::f32::consts::TAU),
                )
            }
        }
    }
}

/// A drag on a handle of the gizmo, followed on the horizontal plane through the center.
#[derive(Debug, Clone, PartialEq)]
pub struct GizmoDrag {
    pub handle: Handle,
    /// Center of the gizmo at the press (world).
    pub center: Vec3,
    /// Ground point at the press and the last one.
    press: Vec2,
    current: Vec2,
}

impl GizmoDrag {
    /// Starts a drag on `handle` of the gizmo at `center`, pressed at the ground point `press`.
    pub fn start(handle: Handle, center: Vec3, press: Vec2) -> Self {
        Self {
            handle,
            center,
            press,
            current: press,
        }
    }

    /// The pointer is over the ground point `point` now.
    pub fn update(&mut self, point: Vec2) {
        self.current = point;
    }

    /// The change since the press; `None` while there is none.
    pub fn edit(&self) -> Option<GizmoEdit> {
        let delta = self.current - self.press;
        let edit = match self.handle {
            Handle::AxisX => GizmoEdit::Move(Vec2::new(delta.x, 0.0)),
            Handle::AxisZ => GizmoEdit::Move(Vec2::new(0.0, delta.y)),
            Handle::Plane => GizmoEdit::Move(delta),
            Handle::Ring => {
                let center = Vec2::new(self.center.x, self.center.z);
                let (from, to) = (self.press - center, self.current - center);
                if from == Vec2::ZERO || to == Vec2::ZERO {
                    return None;
                }
                GizmoEdit::Rotate {
                    center,
                    angle: to.y.atan2(to.x) - from.y.atan2(from.x),
                }
            }
        };
        match edit {
            GizmoEdit::Move(offset) if offset == Vec2::ZERO => None,
            GizmoEdit::Rotate { angle: 0.0, .. } => None,
            edit => Some(edit),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A camera at `distance` from the ground point (500, 0, 500), looking down at 45 degrees from the south.
    fn camera(distance: f32) -> (Mat4, Mat4) {
        let target = Vec3::new(500.0, 0.0, 500.0);
        let eye = target + Vec3::new(0.0, 1.0, -1.0).normalize() * distance;
        // The matrices of the game camera (left-handed, Direct3D).
        let view = opennml_world::camera::look_at_lh(eye, target, Vec3::Y);
        let projection = opennml_world::camera::game_projection(0.8, 1.0 / 1.6, distance);
        (view, projection)
    }

    const SIZE: (u32, u32) = (1600, 1000);

    fn gizmo(distance: f32) -> Gizmo {
        let (view, projection) = camera(distance);
        Gizmo::layout(Vec3::new(500.0, 0.0, 500.0), view, projection, SIZE, 1.25).unwrap()
    }

    #[test]
    fn the_handles_keep_their_size_on_the_screen_at_any_distance() {
        for distance in [200.0, 800.0, 3000.0] {
            let g = gizmo(distance);
            // The center is in the middle of the view (points: pixels / 1.25).
            assert!(g.center.distance(egui::pos2(640.0, 400.0)) < 0.01, "{g:?}");
            // The X arrow runs across the screen: its end lies ARROW_LENGTH points from the center.
            let end = g.axis_x[1].distance(g.center);
            assert!((end - ARROW_LENGTH).abs() < 1.0, "{distance}: {end}");
            // The ring spans RING_RADIUS points to the side.
            let widest = g
                .ring
                .iter()
                .map(|p| (p.x - g.center.x).abs())
                .fold(0.0, f32::max);
            assert!((widest - RING_RADIUS).abs() < 1.0, "{distance}: {widest}");
        }
    }

    #[test]
    fn the_pointer_hits_the_handle_it_is_over() {
        let g = gizmo(800.0);
        let along = |[a, b]: [egui::Pos2; 2]| a + (b - a) * 0.6;
        assert_eq!(g.hit(along(g.axis_x)), Some(Handle::AxisX));
        assert_eq!(g.hit(along(g.axis_z)), Some(Handle::AxisZ));
        let middle = g
            .plane
            .iter()
            .fold(egui::Vec2::ZERO, |s, p| s + p.to_vec2())
            / 4.0;
        assert_eq!(g.hit(middle.to_pos2()), Some(Handle::Plane));
        assert_eq!(g.hit(g.ring[10] + egui::vec2(0.0, 3.0)), Some(Handle::Ring));
        // The center and a point far outside hit nothing.
        assert_eq!(g.hit(g.center), None);
        assert_eq!(g.hit(g.center + egui::vec2(400.0, 0.0)), None);
    }

    #[test]
    fn a_ray_meets_the_horizontal_plane_through_the_center() {
        let origin = Vec3::new(0.0, 100.0, 0.0);
        assert_eq!(
            plane_point(origin, Vec3::new(1.0, -1.0, 2.0), 40.0),
            Some(Vec2::new(60.0, 120.0))
        );
        assert_eq!(plane_point(origin, Vec3::new(1.0, 1.0, 0.0), 40.0), None);
        assert_eq!(plane_point(origin, Vec3::X, 40.0), None);
    }

    #[test]
    fn an_arrow_moves_along_its_axis_only_and_the_square_freely() {
        let center = Vec3::new(100.0, 20.0, 100.0);
        let drag = |handle| {
            let mut drag = GizmoDrag::start(handle, center, Vec2::new(110.0, 100.0));
            drag.update(Vec2::new(125.0, 90.0));
            drag.update(Vec2::new(140.0, 130.0));
            drag.edit()
        };
        assert_eq!(
            drag(Handle::AxisX),
            Some(GizmoEdit::Move(Vec2::new(30.0, 0.0)))
        );
        assert_eq!(
            drag(Handle::AxisZ),
            Some(GizmoEdit::Move(Vec2::new(0.0, 30.0)))
        );
        assert_eq!(
            drag(Handle::Plane),
            Some(GizmoEdit::Move(Vec2::new(30.0, 30.0)))
        );
    }

    #[test]
    fn a_drag_back_to_the_press_or_across_the_other_axis_changes_nothing() {
        let center = Vec3::new(100.0, 20.0, 100.0);
        let mut drag = GizmoDrag::start(Handle::Plane, center, Vec2::new(110.0, 100.0));
        assert_eq!(drag.edit(), None);
        drag.update(Vec2::new(150.0, 80.0));
        drag.update(Vec2::new(110.0, 100.0));
        assert_eq!(drag.edit(), None);
        let mut drag = GizmoDrag::start(Handle::AxisX, center, Vec2::new(110.0, 100.0));
        drag.update(Vec2::new(110.0, 160.0));
        assert_eq!(drag.edit(), None);
    }

    #[test]
    fn the_ring_turns_by_the_angle_swept_about_the_center() {
        let center = Vec3::new(100.0, 20.0, 100.0);
        // From the +X side to the +Z side of the center: a quarter turn in the sense of OBJ_YROT.
        let mut drag = GizmoDrag::start(Handle::Ring, center, Vec2::new(150.0, 100.0));
        drag.update(Vec2::new(100.0, 170.0));
        let Some(GizmoEdit::Rotate { center: c, angle }) = drag.edit() else {
            panic!("{:?}", drag.edit());
        };
        assert_eq!(c, Vec2::new(100.0, 100.0));
        assert!(
            (angle - std::f32::consts::FRAC_PI_2).abs() < 1e-6,
            "{angle}"
        );
    }

    #[test]
    fn a_turn_about_the_center_carries_the_objects_around_it() {
        let quarter = GizmoEdit::Rotate {
            center: Vec2::new(100.0, 100.0),
            angle: std::f32::consts::FRAC_PI_2,
        };
        // An object east of the center goes north (+Z) and turns a quarter more.
        let (position, rotation) = quarter.apply(Vec2::new(140.0, 100.0), 0.5);
        assert!(
            (position - Vec2::new(100.0, 140.0)).length() < 1e-4,
            "{position}"
        );
        assert!((rotation - (0.5 + std::f32::consts::FRAC_PI_2)).abs() < 1e-6);
        // An object at the center stays there; the rotation wraps into 0..2 pi.
        let (position, rotation) = quarter.apply(Vec2::new(100.0, 100.0), 6.0);
        assert_eq!(position, Vec2::new(100.0, 100.0));
        assert!(
            (rotation - (6.0 + std::f32::consts::FRAC_PI_2 - std::f32::consts::TAU)).abs() < 1e-5
        );
        // A move only moves.
        assert_eq!(
            GizmoEdit::Move(Vec2::new(5.0, -3.0)).apply(Vec2::new(1.0, 1.0), 0.25),
            (Vec2::new(6.0, -2.0), 0.25)
        );
    }
}
