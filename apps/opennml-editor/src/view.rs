//! Map view of the open document: the scene of the document in the map view of the game, the game camera (keys and
//! mouse wheel like the viewer) and the free camera (F2: WASD, Q/E, look with the right mouse button held). The
//! mouse selects objects and drags the selection; the selection is drawn as rings on the map, with the gizmo
//! ([`opennml_view::gizmo`]) at its center to move it along an axis or freely and to turn it about its center. In the
//! editor mode terrain the mouse drags brush strokes instead ([`crate::terrain`]); the brush shows as a circle on
//! the terrain, the overlay walkability ([`crate::walkability`]) colors the tiles.

use std::collections::BTreeMap;

use anyhow::Result;
use glam::{Affine3A, Vec2, Vec3};
use opennml_client::game::options::{AspectSetting, Controls, ViewOptions, WeatherSetting};
use opennml_control::EditorMode;
use opennml_document::terrain_query::WalkabilityMap;
use opennml_document::{Command, Document, ObjectId};
use opennml_formats::wld::TerrainParams;
use opennml_rda::Vfs;
use opennml_render::scene::ViewParams;
use opennml_view::camera::{
    AspectMode, CameraController, CameraInput, FrameInput, FreeInput, advance_camera,
    toggle_free_camera,
};
use opennml_view::gizmo::{Gizmo, GizmoDrag, GizmoEdit, Handle, plane_point, project};
use opennml_view::map::{MapLoad, MapView};
use opennml_world::level::LevelScene;
use opennml_world::terrain::{Terrain, TerrainChange};

use crate::editor::{Action, Editor};
use crate::players::slot_color;
use crate::terrain::StrokePreview;
use crate::test_play::TestSession;

/// Pointer travel (points) from which a press on an object drags it.
const DRAG_THRESHOLD: f32 = 4.0;
/// Radius of the selection ring on the ground (world units, a quarter tile).
const RING_RADIUS: f32 = 32.0;
const RING_SEGMENTS: usize = 24;
/// Segments of the brush circle.
const BRUSH_SEGMENTS: usize = 48;

/// The document's object of each object of `scene` (a scene of `doc`).
fn object_ids(doc: &Document, scene: &LevelScene) -> Vec<Option<ObjectId>> {
    scene
        .objects
        .iter()
        .map(|o| doc.object_id(o.index))
        .collect()
}

/// View settings of the editor: the level as at its start, without weather (it would hide the objects).
pub fn view_options(text_width: u32) -> ViewOptions {
    ViewOptions {
        weather: WeatherSetting::Off,
        text_width,
        ..ViewOptions::default()
    }
}

/// The map of the open document with its cameras.
pub struct MapPane {
    pub map: MapView,
    controller: CameraController,
    controls: Controls,
    /// Clock of the animations (ms since the map was built).
    clock_ms: f32,
    /// Object under the mouse pointer (index in `map.scene.objects`).
    hovered: Option<usize>,
    /// The selection being dragged.
    drag: Option<Drag>,
    /// World matrices of all model entries before the drag preview moved some of them.
    preview_base: Option<Vec<Affine3A>>,
    /// The Delete key went down while objects were selected: it deletes and does not turn the camera.
    delete_deletes: bool,
    /// Ground point under the mouse pointer while placing (where a click places the type).
    place_target: Option<Vec3>,
    /// Handle of the gizmo under the mouse pointer.
    gizmo_hover: Option<Handle>,
    /// The drag on a handle of the gizmo.
    gizmo_drag: Option<GizmoDrag>,
    /// Ground point under the mouse pointer in the editor mode terrain (center of the brush circle).
    brush_at: Option<Vec3>,
    /// Pointer position (pixels) of the last point added to the stroke being dragged: a pointer held still adds no
    /// points, although the ground under it moves with the preview.
    stroke_cursor: Option<(f64, f64)>,
    /// The map shows a terrain previewed by a stroke or a water value rather than the document's: the overlay
    /// walkability classifies the terrain it shows ([`MapPane::update_walkability`]).
    terrain_previewed: bool,
    /// Walkability of the previewed terrain, computed when the overlay shows it; `None` after a new preview.
    preview_walkability: Option<WalkabilityMap>,
    /// Colors of the overlay walkability per tile for the renderer; empty = no overlay.
    overlay_colors: Vec<[u8; 4]>,
    /// The document's object of each object of `map.scene.objects`: a refresh keeps the effects of the objects it
    /// shows again.
    object_ids: Vec<Option<ObjectId>>,
}

/// Dragging the selection with the left mouse button.
struct Drag {
    /// Pointer position at the press (points).
    press: egui::Pos2,
    /// Ground point at the press.
    start: Vec3,
    /// The dragged objects: id, type and position at the press.
    objects: Vec<(ObjectId, u32, [f32; 3])>,
    /// The object pressed on was already selected: a click without dragging selects only it.
    pressed: Option<ObjectId>,
    /// Offset on the ground (x, z) since the press; `None` until the pointer travelled [`DRAG_THRESHOLD`].
    offset: Option<Vec2>,
}

impl Drag {
    /// Target ground positions `(id, x, z)` of the dragged objects.
    fn targets(&self, offset: Vec2) -> Vec<(ObjectId, f32, f32)> {
        self.objects
            .iter()
            .map(|&(id, _, [x, _, z])| (id, x + offset.x, z + offset.y))
            .collect()
    }
}

impl MapPane {
    /// Builds the map of `scene` (the scene of `doc` without its hidden objects, [`Editor::map_scene`]) for targets
    /// of `format`.
    pub fn build(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        vfs: &Vfs,
        doc: &Document,
        scene: LevelScene,
        view: &ViewOptions,
    ) -> Result<Self> {
        let object_ids = object_ids(doc, &scene);
        let map = MapView::build(device, queue, format, vfs, MapLoad::from_scene(scene), view)?;
        Ok(Self {
            map,
            controller: CameraController::default(),
            // No scrolling at the screen edge (the panels lie there); rotating allowed.
            controls: Controls {
                enable_mouse_scroll: false,
                lock_camera: false,
                ..Controls::default()
            },
            clock_ms: 0.0,
            hovered: None,
            drag: None,
            preview_base: None,
            delete_deletes: false,
            place_target: None,
            gizmo_hover: None,
            gizmo_drag: None,
            brush_at: None,
            stroke_cursor: None,
            terrain_previewed: false,
            preview_walkability: None,
            overlay_colors: Vec::new(),
            object_ids,
        })
    }

    /// Shows the objects of `scene` anew after a change (command, undo, redo, objects hidden or shown; the scene of
    /// `doc` without its hidden objects, [`Editor::map_scene`]); camera and view stay, and so do the running effects
    /// of the objects shown before and after the change.
    pub fn refresh_objects(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        doc: &Document,
        scene: LevelScene,
    ) {
        // The entries are built anew: the preview of a drag is gone.
        self.preview_base = None;
        self.drag = None;
        self.gizmo_drag = None;
        self.gizmo_hover = None;
        self.hovered = None;
        let ids = object_ids(doc, &scene);
        let before: BTreeMap<ObjectId, usize> = self
            .object_ids
            .iter()
            .enumerate()
            .filter_map(|(index, id)| Some(((*id)?, index)))
            .collect();
        let sources: Vec<Option<usize>> = ids
            .iter()
            .map(|id| id.and_then(|id| before.get(&id).copied()))
            .collect();
        self.object_ids = ids;
        self.map
            .replace_level_objects(device, queue, vfs, scene, &sources);
    }

    /// Takes the change `change` of the terrain over from `source` (the document's terrain after the change,
    /// [`opennml_document::Document::terrain`]) and rebuilds what it affects ([`MapView::apply_terrain_change`]);
    /// camera and view stay. The objects follow with [`MapPane::refresh_objects`].
    pub fn refresh_terrain(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        source: &Terrain,
        change: &TerrainChange,
    ) {
        if change.water_params {
            let params = &source.params;
            let textures = [params.water_base_texture, params.water_refraction_texture];
            self.map.load_ground_textures(device, queue, vfs, &textures);
        }
        if let Some(tiles) = change.tiles {
            // A painted texture may be new to the level.
            let mut textures: Vec<u32> = tiles
                .points()
                .filter_map(|(x, z)| source.tile(x, z))
                .collect();
            textures.sort_unstable();
            textures.dedup();
            self.map.load_ground_textures(device, queue, vfs, &textures);
        }
        self.map.apply_terrain_change(device, queue, source, change);
        self.terrain_previewed = false;
        self.preview_walkability = None;
    }

    /// Shows a brush stroke being dragged (or the document's heights again where a discarded stroke changed the
    /// view): the heights of the terrain, rebuilt through the same path as a command's change
    /// ([`MapView::terrain_changed`]), and the objects on the terrain of `doc` at the heights the command will give
    /// them ([`Document::objects_following`]; the models only, shadows follow after the command). A texture stroke
    /// shows the ground textures of its tiles (blocks rebuilt the same way); a texture new to the level is loaded
    /// from `vfs` first. A tint stroke shows the lit colors of its grid points (the walkability stays).
    pub fn preview_stroke(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        doc: &Document,
        preview: &StrokePreview,
    ) {
        let change = match preview {
            StrokePreview::Heights(heights) => {
                self.map.scene.terrain.set_heights(heights.iter().copied())
            }
            StrokePreview::Tiles(tiles) => {
                // The painted texture may be new to the level.
                let mut textures: Vec<u32> = tiles.iter().filter_map(|&(_, _, t)| t).collect();
                textures.sort_unstable();
                textures.dedup();
                self.map.load_ground_textures(device, queue, vfs, &textures);
                let change = self.map.scene.terrain.set_tiles(tiles.iter().copied());
                // The objects stay where they are.
                self.map.terrain_changed(device, queue, &change);
                if !change.is_empty() {
                    // Texture bits mark tiles not buildable.
                    self.terrain_previewed = true;
                    self.preview_walkability = None;
                }
                return;
            }
            StrokePreview::Tints(tints) => {
                let change = self.map.scene.terrain.set_tints(tints.iter().copied());
                // The objects stay where they are.
                self.map.terrain_changed(device, queue, &change);
                return;
            }
        };
        if !change.is_empty() {
            self.map.terrain_changed(device, queue, &change);
            self.terrain_previewed = true;
            self.preview_walkability = None;
        }
        let transforms: BTreeMap<usize, Affine3A> = doc
            .objects_following(&self.map.scene.terrain)
            .into_iter()
            .filter_map(|(id, [_, y, _])| {
                let k = self.scene_index(doc, id)?;
                let rise = y - self.map.scene.objects[k].position.y;
                Some((k, Affine3A::from_translation(Vec3::new(0.0, rise, 0.0))))
            })
            .collect();
        if transforms.is_empty() {
            self.clear_preview();
        } else {
            self.move_entries(&transforms);
        }
    }

    /// Shows the water values and the steepness limit of `params` as a preview (a field of the level panel is being
    /// edited); the next [`MapPane::refresh_terrain`] takes the values of the document again.
    pub fn preview_water(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        params: &TerrainParams,
    ) {
        let textures = [params.water_base_texture, params.water_refraction_texture];
        self.map.load_ground_textures(device, queue, vfs, &textures);
        let change = self.map.scene.terrain.set_water_and_steepness(params);
        self.map.terrain_changed(device, queue, &change);
        self.terrain_previewed = true;
        self.preview_walkability = None;
    }

    fn params(&self, size: (u32, u32)) -> ViewParams {
        self.map.view_params(size, aspect(), false, self.clock_ms)
    }

    /// Index in `map.scene.objects` of the object `id` of `doc`.
    fn scene_index(&self, doc: &Document, id: ObjectId) -> Option<usize> {
        let index = doc.object_index(id)?;
        self.map.scene.objects.iter().position(|o| o.index == index)
    }

    /// Mouse on the map: hover, click to select (Ctrl or Shift: add or remove), drag the selection with the left
    /// button or a handle of its gizmo (Escape cancels); the move or turn is one command when the button is released.
    /// While placing a click places the type; a right-click (not turning the view) ends placing or setting a start
    /// position. In the editor mode terrain the mouse drags brush strokes instead ([`MapPane::stroke_pointer`]).
    /// `size`: pixels of the map.
    pub fn pointer(
        &mut self,
        ctx: &egui::Context,
        editor: &mut Editor,
        size: (u32, u32),
    ) -> Vec<Action> {
        let ppp = ctx.pixels_per_point();
        let free = !ctx.is_pointer_over_egui() && !editor.dialog_open();
        let (pos, press, down, add, lower, escape, right_click) = ctx.input(|i| {
            (
                // The last position of the frame, also if the pointer left the window right after it.
                i.events
                    .iter()
                    .rev()
                    .find_map(|e| match e {
                        egui::Event::PointerMoved(pos) => Some(*pos),
                        _ => None,
                    })
                    .or(i.pointer.hover_pos()),
                // Where the button went down, from the event: also for a press and release in one frame.
                i.events.iter().find_map(|e| match e {
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        ..
                    } => Some(*pos),
                    _ => None,
                }),
                i.pointer.primary_down(),
                i.modifiers.command || i.modifiers.shift,
                i.modifiers.shift,
                i.key_pressed(egui::Key::Escape),
                // Released without travelling or holding long: a click, not looking around.
                i.pointer.secondary_clicked(),
            )
        });
        let params = self.params(size);
        let cursor = pos.map(|p| (f64::from(p.x * ppp), f64::from(p.y * ppp)));
        let mut actions = Vec::new();
        if right_click && free && self.drag.is_none() {
            actions = editor.right_click_on_map();
        }
        if editor.mode == EditorMode::Terrain {
            let at = |p: egui::Pos2| (f64::from(p.x * ppp), f64::from(p.y * ppp));
            actions.extend(self.stroke_pointer(
                editor,
                &params,
                cursor,
                press.filter(|_| free).map(at),
                free,
                down,
                lower,
                size,
            ));
            return actions;
        }
        self.brush_at = None;
        // Placing: a click on the ground places the type, objects are not selected.
        self.place_target = None;
        if editor.placing.is_some() && self.drag.is_none() {
            self.hovered = None;
            self.place_target = cursor
                .filter(|_| free)
                .and_then(|c| self.map.ground_point(&params, c, size));
            if let Some(press) = press.filter(|_| free) {
                let at = (f64::from(press.x * ppp), f64::from(press.y * ppp));
                if let Some(point) = self.map.ground_point(&params, at, size) {
                    return editor.place_at(point.x, point.z);
                }
            }
            return Vec::new();
        }
        if self.gizmo_drag.is_some() {
            return self.gizmo_pointer(editor, &params, cursor, down, escape, size);
        }
        self.gizmo_hover = None;
        if free && self.drag.is_none() && editor.players.placing_start.is_none() {
            let gizmo = self.gizmo(editor, &params, size, ppp);
            self.gizmo_hover = pos.and_then(|p| gizmo.as_ref()?.hit(p));
            let pressed = press.and_then(|p| Some((gizmo.as_ref()?.hit(p)?, p)));
            if let Some((handle, press)) = pressed {
                let center = editor
                    .gizmo_center()
                    .expect("a gizmo stands at the selection");
                let at = (f64::from(press.x * ppp), f64::from(press.y * ppp));
                let ray = self.map.pick_ray(&params, at, size);
                if let Some(point) = plane_point(ray.origin, ray.direction, center.y) {
                    self.hovered = None;
                    self.gizmo_drag = Some(GizmoDrag::start(handle, center, point));
                }
                return Vec::new();
            }
        }
        self.hovered = cursor
            .filter(|_| free && self.drag.is_none() && self.gizmo_hover.is_none())
            .and_then(|c| self.map.hovered(&params, c, size));
        if let Some(slot) = editor.players.placing_start {
            // The next click on the map sets the start position of the slot; nothing is selected meanwhile.
            let target = press.filter(|_| free && self.drag.is_none()).and_then(|p| {
                let at = (f64::from(p.x * ppp), f64::from(p.y * ppp));
                self.map.ground_point(&params, at, size)
            });
            if let Some(point) = target {
                editor.players.placing_start = None;
                return editor.execute(Command::SetStartPosition {
                    slot,
                    x: point.x,
                    z: point.z,
                });
            }
            return Vec::new();
        }
        let Some(doc) = editor.doc.as_ref() else {
            return Vec::new();
        };
        if let Some(press) = press.filter(|_| free && self.drag.is_none()) {
            let at = (f64::from(press.x * ppp), f64::from(press.y * ppp));
            let hit = self
                .map
                .hovered(&params, at, size)
                .and_then(|k| doc.object_id(self.map.scene.objects[k].index));
            let already = hit.is_some_and(|id| editor.selection.contains(&id));
            if !already || add {
                editor.click(hit, add);
            }
            let start = self.map.ground_point(&params, at, size);
            if let (Some(id), false, Some(start), Some(level)) =
                (hit, add, start, editor.level.as_ref())
            {
                self.drag = Some(Drag {
                    press,
                    start,
                    objects: editor
                        .map_selection()
                        .filter_map(|id| level.object(id))
                        .map(|o| (o.id, o.guid, o.position))
                        .collect(),
                    pressed: already.then_some(id),
                    offset: None,
                });
            }
            return Vec::new();
        }
        let Some(drag) = &mut self.drag else {
            return Vec::new();
        };
        if escape {
            self.drag = None;
            self.clear_preview();
            return Vec::new();
        }
        let travelled = pos.is_some_and(|p| p.distance(drag.press) >= DRAG_THRESHOLD);
        if (drag.offset.is_some() || travelled)
            && let Some(point) = cursor.and_then(|c| self.map.ground_point(&params, c, size))
        {
            drag.offset = Some(Vec2::new(point.x - drag.start.x, point.z - drag.start.z));
        }
        if down {
            self.preview(editor);
            return Vec::new();
        }
        // Released.
        let drag = self.drag.take().expect("drag");
        self.clear_preview();
        match drag.offset {
            Some(offset) if offset != Vec2::ZERO => {
                editor.execute(Command::move_objects(drag.targets(offset)))
            }
            Some(_) => Vec::new(),
            None => {
                if let Some(id) = drag.pressed {
                    editor.click(Some(id), false);
                }
                Vec::new()
            }
        }
    }

    /// The mouse in the editor mode terrain (`cursor` and `press` in pixels, `press` only over the map, `free`: the
    /// pointer is over the map): the brush circle follows the ground point under the pointer; a press starts a stroke
    /// there (`lower`: Shift held), dragging adds the ground points under the pointer, releasing ends the stroke with
    /// one command. Objects are neither hovered nor selected.
    #[allow(clippy::too_many_arguments)]
    fn stroke_pointer(
        &mut self,
        editor: &mut Editor,
        params: &ViewParams,
        cursor: Option<(f64, f64)>,
        press: Option<(f64, f64)>,
        free: bool,
        down: bool,
        lower: bool,
        size: (u32, u32),
    ) -> Vec<Action> {
        if self.drag.take().is_some() || self.gizmo_drag.take().is_some() {
            self.clear_preview();
        }
        self.hovered = None;
        self.place_target = None;
        self.gizmo_hover = None;
        // While a stroke runs the circle follows the pointer also over a panel.
        self.brush_at = cursor
            .filter(|_| free || editor.stroke.is_some())
            .and_then(|c| self.map.ground_point(params, c, size));
        let mut actions = Vec::new();
        if let Some((p, point)) =
            press.and_then(|p| Some((p, self.map.ground_point(params, p, size)?)))
        {
            actions.extend(editor.press_stroke([point.x, point.z], lower));
            self.stroke_cursor = Some(p);
        }
        if editor.stroke.is_some() {
            if let (Some(point), true) = (self.brush_at, cursor != self.stroke_cursor) {
                actions.extend(editor.drag_stroke([point.x, point.z]));
                self.stroke_cursor = cursor;
            }
            if !down {
                actions.extend(editor.release_stroke());
            }
        }
        actions
    }

    /// A drag on the gizmo: follows the pointer on the plane through the center and shows a preview; at the release
    /// the change becomes one command; Escape (or a selection gone meanwhile) cancels it.
    fn gizmo_pointer(
        &mut self,
        editor: &mut Editor,
        params: &ViewParams,
        cursor: Option<(f64, f64)>,
        down: bool,
        escape: bool,
        size: (u32, u32),
    ) -> Vec<Action> {
        let drag = self.gizmo_drag.as_mut().expect("gizmo drag");
        if escape || editor.selection.is_empty() {
            self.gizmo_drag = None;
            self.clear_preview();
            return Vec::new();
        }
        if let Some(cursor) = cursor {
            let ray = self.map.pick_ray(params, cursor, size);
            if let Some(point) = plane_point(ray.origin, ray.direction, drag.center.y) {
                drag.update(point);
            }
        }
        if down {
            self.preview(editor);
            return Vec::new();
        }
        // Released: one command.
        let drag = self.gizmo_drag.take().expect("gizmo drag");
        self.clear_preview();
        match drag.edit() {
            Some(edit) => editor.apply_gizmo(&edit),
            None => Vec::new(),
        }
    }

    /// The gizmo of the selection on the screen (at its target while the selection is dragged); `None` without a
    /// selection, while placing or setting a start position, or behind the camera.
    fn gizmo(
        &self,
        editor: &Editor,
        params: &ViewParams,
        size: (u32, u32),
        ppp: f32,
    ) -> Option<Gizmo> {
        if editor.placing.is_some()
            || editor.players.placing_start.is_some()
            || editor.mode == EditorMode::Terrain
        {
            return None;
        }
        let mut center = editor.gizmo_center()?;
        let offset = match (
            self.gizmo_drag.as_ref().and_then(GizmoDrag::edit),
            &self.drag,
        ) {
            (Some(GizmoEdit::Move(offset)), _) => Some(offset),
            (_, Some(drag)) => drag.offset,
            _ => None,
        };
        if let Some(offset) = offset {
            center += Vec3::new(offset.x, 0.0, offset.y);
        }
        Gizmo::layout(center, params.view, params.projection, size, ppp)
    }

    /// The change of the selection the preview shows: a drag of the selection or on the gizmo.
    fn preview_edit(&self) -> Option<GizmoEdit> {
        match &self.drag {
            Some(drag) => drag.offset.map(GizmoEdit::Move),
            None => self.gizmo_drag.as_ref()?.edit(),
        }
    }

    /// Change of the world matrix of every previewed object (index in `map.scene.objects` -> transform applied after
    /// its world matrix): moved and turned to its target, the height on the terrain.
    fn preview_transforms(&self, editor: &Editor) -> BTreeMap<usize, Affine3A> {
        let (Some(doc), Some(level)) = (editor.doc.as_ref(), editor.level.as_ref()) else {
            return BTreeMap::new();
        };
        let Some(edit) = self.preview_edit() else {
            return BTreeMap::new();
        };
        editor
            .selection
            .iter()
            .filter_map(|&id| level.object(id))
            .filter_map(|o| {
                let [x, y, z] = o.position;
                let (to, _) = edit.apply(Vec2::new(x, z), 0.0);
                let height = doc.ground_height(o.guid, to.x, to.y);
                let turn = match edit {
                    GizmoEdit::Move(_) => Affine3A::IDENTITY,
                    GizmoEdit::Rotate { angle, .. } => {
                        Affine3A::from_mat3(opennml_world::math::game_rotation_y(angle))
                    }
                };
                let transform = Affine3A::from_translation(Vec3::new(to.x, height, to.y))
                    * turn
                    * Affine3A::from_translation(-Vec3::new(x, y, z));
                Some((self.scene_index(doc, o.id)?, transform))
            })
            .collect()
    }

    /// Draws the dragged objects at their targets (the models only; shadows and effects follow after the command).
    fn preview(&mut self, editor: &Editor) {
        let transforms = self.preview_transforms(editor);
        self.move_entries(&transforms);
    }

    /// Draws the objects of `transforms` (index in `map.scene.objects` -> transform applied after its world matrix)
    /// moved, all others where they are; [`MapPane::clear_preview`] puts them back.
    fn move_entries(&mut self, transforms: &BTreeMap<usize, Affine3A>) {
        let entries = self.map.renderer.entries_mut();
        let base = self
            .preview_base
            .get_or_insert_with(|| entries.iter().map(|e| e.world).collect());
        for (entry, world) in entries.iter_mut().zip(base.iter()) {
            entry.world = *world;
            if let Some(transform) = entry.object.and_then(|o| transforms.get(&o)) {
                entry.world = *transform * *world;
            }
        }
    }

    /// Puts the models moved by the drag preview back.
    fn clear_preview(&mut self) {
        if let Some(base) = self.preview_base.take() {
            for (entry, world) in self.map.renderer.entries_mut().iter_mut().zip(base) {
                entry.world = world;
            }
        }
    }

    /// Number of objects drawn in the last frame (performance display).
    pub fn drawn_objects(&self) -> usize {
        self.map.renderer.drawn_object_count()
    }

    /// Rings on the ground around the selected objects (at their drag targets) and, thinner, around the object
    /// under the mouse pointer; the gizmo at the selection. Only within `map_area`, the part of the window the panels
    /// leave. `size`: pixels of the map.
    pub fn draw_selection(
        &self,
        ctx: &egui::Context,
        editor: &Editor,
        size: (u32, u32),
        map_area: egui::Rect,
    ) {
        let Some(doc) = editor.doc.as_ref() else {
            return;
        };
        let params = self.params(size);
        let view_projection = params.projection * params.view;
        let ppp = ctx.pixels_per_point();
        let painter = map_painter(ctx, map_area);
        let transforms = self.preview_transforms(editor);
        let ring = |center: Vec3, stroke: egui::Stroke| {
            let points: Option<Vec<egui::Pos2>> = (0..=RING_SEGMENTS)
                .map(|k| {
                    let angle = k as f32 / RING_SEGMENTS as f32 * std::f32::consts::TAU;
                    let p = center + Vec3::new(angle.cos(), 0.0, angle.sin()) * RING_RADIUS;
                    project(view_projection, p, size, ppp)
                })
                .collect();
            if let Some(points) = points {
                painter.add(egui::Shape::line(points, stroke));
            }
        };
        if let Some(target) = self.place_target {
            ring(
                target,
                egui::Stroke::new(2.0, egui::Color32::from_rgb(120, 255, 120)),
            );
        }
        if let Some(k) = self.hovered {
            let object = &self.map.scene.objects[k];
            ring(
                object.position,
                egui::Stroke::new(1.0, egui::Color32::from_gray(220)),
            );
        }
        let selected = egui::Stroke::new(2.5, egui::Color32::from_rgb(255, 210, 40));
        for &id in &editor.selection {
            if let Some(k) = self.scene_index(doc, id) {
                let position = self.map.scene.objects[k].position;
                let transform = transforms.get(&k).copied().unwrap_or(Affine3A::IDENTITY);
                ring(transform.transform_point3(position), selected);
            }
        }
        if let Some(gizmo) = self.gizmo(editor, &params, size, ppp) {
            let highlighted = self
                .gizmo_drag
                .as_ref()
                .map(|d| d.handle)
                .or(self.gizmo_hover);
            gizmo.paint(&painter, highlighted);
        }
    }

    /// The brush on the terrain under the mouse pointer in the editor mode terrain: a circle of its radius and,
    /// thinner, the inner part the falloff leaves at full effect; over water on the water surface. Only within
    /// `map_area`.
    pub fn draw_brush(
        &self,
        ctx: &egui::Context,
        editor: &Editor,
        size: (u32, u32),
        map_area: egui::Rect,
    ) {
        let (EditorMode::Terrain, Some(center)) = (editor.mode, self.brush_at) else {
            return;
        };
        if editor.terrain_tools.pipette {
            return;
        }
        let params = self.params(size);
        let view_projection = params.projection * params.view;
        let ppp = ctx.pixels_per_point();
        let painter = map_painter(ctx, map_area);
        let terrain = &self.map.scene.terrain;
        let (tile_x, tile_z) = (terrain.params.size_x, terrain.params.size_z);
        let circle = |radius: f32, stroke: egui::Stroke| {
            let points: Option<Vec<egui::Pos2>> = (0..=BRUSH_SEGMENTS)
                .map(|k| {
                    let angle = k as f32 / BRUSH_SEGMENTS as f32 * std::f32::consts::TAU;
                    let x = center.x + angle.cos() * radius * tile_x;
                    let z = center.z + angle.sin() * radius * tile_z;
                    let y = terrain.height_at(x, z).max(terrain.params.water_level);
                    project(view_projection, Vec3::new(x, y, z), size, ppp)
                })
                .collect();
            if let Some(points) = points {
                painter.add(egui::Shape::line(points, stroke));
            }
        };
        let brush = editor.terrain_tools.brush;
        let color = egui::Color32::from_rgb(255, 235, 150);
        circle(brush.radius, egui::Stroke::new(2.0, color));
        let inner = brush.radius * (1.0 - brush.falloff);
        if inner > 0.0 && brush.falloff > 0.0 {
            circle(inner, egui::Stroke::new(1.0, color.gamma_multiply(0.6)));
        }
    }

    /// The overlay walkability in the editor mode terrain: every tile filled half transparent in the color of its
    /// class ([`crate::walkability::color`]), on the terrain or the water surface above it, drawn by the renderer
    /// with the depth test at the next [`MapPane::render`] ([`MapView::set_tile_overlay`]). It shows the editor's
    /// walkability of the document; while the map previews a stroke or a water value, that of the previewed terrain.
    pub fn update_walkability(&mut self, editor: &Editor) {
        self.overlay_colors.clear();
        let (EditorMode::Terrain, Some(doc), Some(document)) = (
            editor.mode,
            editor.doc.as_ref(),
            editor.walkability.map.as_ref(),
        ) else {
            return;
        };
        let terrain = &self.map.scene.terrain;
        let map = if self.terrain_previewed {
            self.preview_walkability
                .get_or_insert_with(|| WalkabilityMap::new(terrain, doc.project_textures()))
        } else {
            document
        };
        if (map.dim_x, map.dim_z) != (terrain.dim_x(), terrain.dim_z()) {
            return;
        }
        for z in 0..map.dim_z {
            for x in 0..map.dim_x {
                self.overlay_colors
                    .push(crate::walkability::color(map.get(x, z)));
            }
        }
    }

    /// The start positions (no objects of the scene): a disc in the color of the slot with its number, on the ground.
    /// Every start position object is drawn, also one of a slot without a player, unless it is hidden. Only within
    /// `map_area`, the part of the window the panels leave.
    pub fn draw_start_positions(
        &self,
        ctx: &egui::Context,
        editor: &Editor,
        size: (u32, u32),
        map_area: egui::Rect,
    ) {
        let Some(level) = editor.level.as_ref() else {
            return;
        };
        let params = self.params(size);
        let view_projection = params.projection * params.view;
        let ppp = ctx.pixels_per_point();
        let painter = map_painter(ctx, map_area);
        for object in level
            .start_positions()
            .filter(|o| !editor.hidden.contains(&o.id))
        {
            let Some(slot) = object.owner else {
                continue;
            };
            let Some(at) = project(view_projection, Vec3::from(object.position), size, ppp) else {
                continue;
            };
            painter.circle(
                at,
                11.0,
                slot_color(slot),
                egui::Stroke::new(2.0, egui::Color32::BLACK),
            );
            painter.text(
                at,
                egui::Align2::CENTER_CENTER,
                slot.to_string(),
                egui::FontId::proportional(13.0),
                egui::Color32::WHITE,
            );
        }
    }

    pub fn free_camera(&self) -> bool {
        self.map.free.is_some()
    }

    /// Direction the active camera looks along on the ground (unit vector `[x, z]`); `None` looking straight down.
    pub fn ground_forward(&self) -> Option<[f32; 2]> {
        let direction = match &self.map.free {
            Some(free) => free.direction(),
            None => self.map.camera.target - self.map.camera.eye,
        };
        Vec2::new(direction.x, direction.z)
            .try_normalize()
            .map(|d| d.to_array())
    }

    pub fn toggle_free_camera(&mut self) {
        toggle_free_camera(&mut self.map.free, &self.map.camera);
    }

    /// Moves the game camera to look at the ground point `(x, z)` (distance and angles stay); the free camera, if
    /// active, starts anew from there.
    pub fn look_at(&mut self, x: f32, z: f32) {
        let map = &mut self.map;
        map.camera.move_to_keeping_offset(x, z, &map.scene.terrain);
        if map.free.is_some() {
            map.free = None;
            toggle_free_camera(&mut map.free, &map.camera);
        }
    }

    /// Camera inputs of a frame from egui: keys ([`camera_keys`]) only if no text field has the focus and Ctrl is not
    /// held, mouse wheel and look only if the pointer is over the map (not over a panel or dialog). The Delete key
    /// turns the game camera (as in the viewer) unless it went down while objects were selected (`selected`, before
    /// the pass): then it deletes them.
    pub fn input(&mut self, ctx: &egui::Context, selected: bool) -> FrameInput {
        use egui::Key;
        let keys = !ctx.egui_wants_keyboard_input();
        let delete_down = ctx.input(|i| i.key_down(Key::Delete));
        self.delete_deletes = delete_down && (self.delete_deletes || selected);
        let axis = camera_keys(ctx, !self.delete_deletes);
        let over_map = !ctx.is_pointer_over_egui();
        let ppp = ctx.pixels_per_point();
        let (wheel, look, fast) = ctx.input(|i| {
            let wheel: f32 = i
                .raw
                .events
                .iter()
                .filter(|_| over_map)
                .filter_map(|e| match e {
                    egui::Event::MouseWheel { delta, .. } => Some(delta.y),
                    _ => None,
                })
                .sum();
            let look = if over_map && i.pointer.secondary_down() {
                i.pointer.delta() * ppp
            } else {
                egui::Vec2::ZERO
            };
            (wheel, look, keys && i.modifiers.shift)
        });
        if wheel != 0.0 && self.map.free.is_none() {
            self.controller
                .wheel(&self.map.camera, wheel > 0.0, &self.controls);
        }
        FrameInput {
            camera: CameraInput {
                keys: Vec2::new(f32::from(axis[0]), f32::from(axis[1])),
                zoom: axis[2],
                pitch: axis[3],
                yaw: axis[4],
                ..CameraInput::default()
            },
            free: FreeInput {
                movement: glam::Vec3::new(
                    f32::from(axis[5]),
                    f32::from(axis[6]),
                    f32::from(axis[7]),
                ),
                look: Vec2::new(look.x, look.y),
                fast,
            },
        }
    }

    /// Moves the active camera and the clock by `dt_ms`.
    pub fn advance(&mut self, vfs: &Vfs, input: FrameInput, size: (u32, u32), dt_ms: f32) {
        self.clock_ms += dt_ms;
        let map = &mut self.map;
        advance_camera(
            &mut self.controller,
            &mut map.camera,
            map.free.as_mut(),
            &map.scene.terrain,
            input,
            &self.controls,
            dt_ms,
        );
        let params = map.view_params(size, aspect(), false, self.clock_ms);
        map.advance_effects(
            vfs,
            params.projection * params.view,
            dt_ms,
            Some(self.clock_ms),
        );
    }

    /// Draws the world into `target` of size `size`.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: (u32, u32),
    ) {
        let map = &mut self.map;
        map.update(device, queue, vfs, self.clock_ms, true);
        map.set_tile_overlay(device, queue, &self.overlay_colors);
        let params = map.view_params(size, aspect(), false, self.clock_ms);
        map.prepare_shadows(device, queue, &params);
        map.prepare_effects(device, queue, vfs, &params, Some(self.clock_ms));
        map.render_world(device, queue, encoder, target, size, &params);
    }
}

/// The camera keys held in this pass, each axis -1, 0 or 1: game camera forward, right, zoom, pitch, turn (Insert and,
/// if `delete_turns`, Delete), free camera forward (W/S), right (D/A), up (E/Q). None while a text field has the
/// focus or Ctrl is held (Ctrl+D duplicates, Ctrl+S saves ...).
fn camera_keys(ctx: &egui::Context, delete_turns: bool) -> [i8; 8] {
    use egui::Key;
    let keys = !ctx.egui_wants_keyboard_input() && !ctx.input(|i| i.modifiers.command);
    ctx.input(|i| {
        let axis = |plus: Key, minus: Key| {
            if keys {
                i8::from(i.key_down(plus)) - i8::from(i.key_down(minus))
            } else {
                0
            }
        };
        [
            axis(Key::ArrowUp, Key::ArrowDown),
            axis(Key::ArrowRight, Key::ArrowLeft),
            axis(Key::PageDown, Key::PageUp),
            axis(Key::Home, Key::End),
            if delete_turns {
                axis(Key::Insert, Key::Delete)
            } else {
                i8::from(keys && i.key_down(Key::Insert))
            },
            axis(Key::W, Key::S),
            axis(Key::D, Key::A),
            axis(Key::E, Key::Q),
        ]
    })
}

/// One pass of the editor over `ui`: the surface ([`Editor::ui`]), then the camera inputs, the mouse on the map
/// and the selection rings; during a test play (`test`) the mouse and keys go to the match instead. Returns what the
/// host has to do and the camera inputs of the frame. `size`: pixels of the map. The window and the scripted runs
/// without a window use it alike.
pub fn surface(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    pane: Option<&mut MapPane>,
    test: Option<&mut TestSession>,
    size: (u32, u32),
) -> (Vec<Action>, FrameInput) {
    let selected = !editor.selection.is_empty();
    let mut actions = editor.ui(ui);
    // What the panels leave of the window: the visible area of the map.
    let map_area = ui.available_rect_before_wrap();
    let mut input = FrameInput::default();
    if let Some(test) = test {
        if let Some((rect, _)) = editor.test_area {
            test.input(ui.ctx(), rect, !editor.dialog_open());
        }
        return (actions, input);
    }
    if let Some(pane) = pane {
        let ctx = ui.ctx();
        input = pane.input(ctx, selected);
        actions.extend(pane.pointer(ctx, editor, size));
        pane.update_walkability(editor);
        pane.draw_selection(ctx, editor, size, map_area);
        pane.draw_brush(ctx, editor, size, map_area);
        pane.draw_start_positions(ctx, editor, size, map_area);
        crate::performance::draw(ctx, map_area, editor, pane.drawn_objects());
    }
    (actions, input)
}

/// Painter of the overlays on the map (rings, gizmo, start positions) within `map_area`, the part of the window the
/// panels leave.
fn map_painter(ctx: &egui::Context, map_area: egui::Rect) -> egui::Painter {
    ctx.layer_painter(egui::LayerId::background())
        .with_clip_rect(map_area)
}

/// Undistorted projection.
fn aspect() -> AspectMode {
    AspectSetting::Correct.into()
}

/// Clears `target` (no map: the surface below egui).
pub fn clear(encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
    let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("clear"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color {
                    r: 0.08,
                    g: 0.08,
                    b: 0.09,
                    a: 1.0,
                }),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    drop(pass);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The camera keys of one egui pass in which `key` goes down with `modifiers` held.
    fn keys_with(key: egui::Key, modifiers: egui::Modifiers) -> [i8; 8] {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            events: vec![
                egui::Event::ModifiersChanged(modifiers),
                crate::testkit::key(key, modifiers),
            ],
            ..Default::default()
        };
        let mut axes = [0; 8];
        let mut output = ctx.run_ui(input, |ui| axes = camera_keys(ui.ctx(), true));
        output.textures_delta.clear();
        axes
    }

    /// Rings, gizmo and start position discs are painted only in the map area, never over a panel, the menu or the
    /// toolbar around it.
    #[test]
    fn overlays_stay_in_the_map_area() {
        let ctx = egui::Context::default();
        let area = egui::Rect::from_min_max(egui::pos2(300.0, 60.0), egui::pos2(1260.0, 900.0));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 1000.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let painter = map_painter(ui.ctx(), area);
            // On the map, then over the right bar.
            painter.circle_filled(egui::pos2(800.0, 400.0), 11.0, egui::Color32::GREEN);
            painter.circle_filled(egui::pos2(1400.0, 400.0), 11.0, egui::Color32::RED);
        });
        output.textures_delta.clear();
        let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
        let points: Vec<egui::Pos2> = primitives
            .iter()
            .filter_map(|p| match &p.primitive {
                egui::epaint::Primitive::Mesh(mesh) => Some(mesh.vertices.iter().map(|v| v.pos)),
                egui::epaint::Primitive::Callback(_) => None,
            })
            .flatten()
            .collect();
        assert!(!points.is_empty(), "the ring on the map is drawn");
        assert!(
            points.iter().all(|&p| area.contains(p)),
            "nothing outside the map area"
        );
    }

    /// A command keeps the effects of the objects it leaves alone running (the torch flames of the river level burn
    /// on with their particles); only what it removes or adds changes.
    #[test]
    fn a_command_keeps_the_effects_of_the_other_objects_running() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = crate::testkit::river(dir.path()) else {
            return;
        };
        let Ok((device, queue, _)) =
            opennml_render::headless_device(opennml_render::BackendChoice::Auto)
        else {
            eprintln!("No graphics device - test skipped");
            return;
        };
        let size = (1600, 1000);
        let scene = editor.map_scene().unwrap();
        let mut pane = MapPane::build(
            &device,
            &queue,
            opennml_render::CAPTURE_FORMAT,
            &editor.vfs,
            editor.doc.as_ref().unwrap(),
            scene,
            &view_options(size.0),
        )
        .unwrap();
        for _ in 0..40 {
            pane.advance(&editor.vfs, FrameInput::default(), size, 25.0);
        }
        let before = pane.map.effects.counts();
        assert!(before.particles > 0, "{before:?}");

        // Delete the first object of the level (a type without effects) and place a palm: the objects after it move
        // up in the list, a new one joins.
        let doc = editor.doc.as_ref().unwrap();
        let first = doc.object_id(0).unwrap();
        let palm = doc.objects()[0].guid;
        editor.execute(Command::DeleteObjects {
            objects: vec![first],
        });
        editor.execute(Command::PlaceObject {
            guid: palm,
            x: 300.0,
            z: 300.0,
            rotation_y: 0.0,
            owner: 8,
        });
        let scene = editor.map_scene().unwrap();
        let doc = editor.doc.as_ref().unwrap();
        pane.refresh_objects(&device, &queue, &editor.vfs, doc, scene);

        let after = pane.map.effects.counts();
        assert_eq!(after.particles, before.particles, "{after:?}");
        assert_eq!(after.owned, before.owned, "{after:?}");
    }

    /// D strafes the free camera to the right, but Ctrl+D duplicates and leaves the camera alone; so do the other
    /// Ctrl shortcuts (Ctrl+S, Ctrl+Z, ...) and the camera keys of the game camera.
    #[test]
    fn ctrl_shortcuts_do_not_move_the_camera() {
        let none = egui::Modifiers::NONE;
        let ctrl = egui::Modifiers::COMMAND;
        assert_eq!(keys_with(egui::Key::D, none), [0, 0, 0, 0, 0, 0, 1, 0]);
        assert_eq!(keys_with(egui::Key::W, none), [0, 0, 0, 0, 0, 1, 0, 0]);
        for key in [
            egui::Key::D,
            egui::Key::S,
            egui::Key::A,
            egui::Key::E,
            egui::Key::Q,
        ] {
            assert_eq!(keys_with(key, ctrl), [0; 8], "Ctrl+{key:?}");
        }
        assert_eq!(keys_with(egui::Key::ArrowUp, ctrl), [0; 8]);
    }
}
