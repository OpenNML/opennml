//! Map view of the open document: the scene of the document in the map view of the game, the game camera (keys and
//! mouse wheel like the viewer) and the free camera (F2: WASD, Q/E, look with the right mouse button held). The
//! mouse selects objects and drags the selection; the selection is drawn as rings on the map.

use std::collections::BTreeMap;

use anyhow::Result;
use glam::{Affine3A, Vec2, Vec3, Vec3A, Vec4};
use opennml_client::game::options::{AspectSetting, Controls, ViewOptions, WeatherSetting};
use opennml_document::{Command, Document, ObjectId};
use opennml_rda::Vfs;
use opennml_render::scene::ViewParams;
use opennml_view::camera::{
    AspectMode, CameraController, CameraInput, FrameInput, FreeInput, advance_camera,
    toggle_free_camera,
};
use opennml_view::map::{MapLoad, MapView};

use crate::editor::{Action, Editor};
use crate::test_play::TestSession;

/// Pointer travel (points) from which a press on an object drags it.
const DRAG_THRESHOLD: f32 = 4.0;
/// Radius of the selection ring on the ground (world units, a quarter tile).
const RING_RADIUS: f32 = 32.0;
const RING_SEGMENTS: usize = 24;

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
    /// Builds the map of `doc` (its scene through the memory layer, [`Document::scene`]) for targets of `format`.
    pub fn build(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        vfs: &Vfs,
        doc: &Document,
        view: &ViewOptions,
    ) -> Result<Self> {
        let scene = doc.scene(vfs)?;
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
        })
    }

    /// Shows the objects of `doc` anew after a change (command, undo, redo); camera and view stay.
    pub fn refresh_objects(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        doc: &Document,
    ) -> Result<()> {
        let scene = doc.scene(vfs)?;
        // The entries are built anew: the preview of a drag is gone.
        self.preview_base = None;
        self.drag = None;
        self.hovered = None;
        self.map.replace_level_objects(device, queue, vfs, scene);
        Ok(())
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
    /// button (Escape cancels); the move is one command when the button is released. While placing a click places
    /// the type; a right click (not turning the view) ends placing or setting a start position. `size`: pixels of
    /// the map.
    pub fn pointer(
        &mut self,
        ctx: &egui::Context,
        editor: &mut Editor,
        size: (u32, u32),
    ) -> Vec<Action> {
        let ppp = ctx.pixels_per_point();
        let free = !ctx.is_pointer_over_egui() && !editor.dialog_open();
        let (pos, press, down, add, escape, right_click) = ctx.input(|i| {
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
                i.key_pressed(egui::Key::Escape),
                // Released without travelling or holding long: a click, not looking around.
                i.pointer.secondary_clicked(),
            )
        });
        let params = self.params(size);
        let cursor = pos.map(|p| (f64::from(p.x * ppp), f64::from(p.y * ppp)));
        if right_click && free && self.drag.is_none() {
            editor.right_click_on_map();
        }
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
        self.hovered = cursor
            .filter(|_| free && self.drag.is_none())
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
            if let (Some(id), false, Some(start)) = (hit, add, start) {
                let doc = editor.doc.as_ref().expect("document");
                self.drag = Some(Drag {
                    press,
                    start,
                    objects: editor
                        .selection
                        .iter()
                        .filter_map(|&id| doc.object(id))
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

    /// Ground offset of every dragged object (index in `map.scene.objects` -> offset including the new height).
    fn drag_offsets(&self, doc: &Document) -> BTreeMap<usize, Vec3> {
        let Some(drag) = &self.drag else {
            return BTreeMap::new();
        };
        let Some(offset) = drag.offset else {
            return BTreeMap::new();
        };
        drag.objects
            .iter()
            .filter_map(|&(id, guid, [x, y, z])| {
                let (nx, nz) = (x + offset.x, z + offset.y);
                let ny = doc.ground_height(guid, nx, nz);
                Some((
                    self.scene_index(doc, id)?,
                    Vec3::new(nx - x, ny - y, nz - z),
                ))
            })
            .collect()
    }

    /// Draws the dragged objects at their targets (the models only; shadows and effects follow after the move).
    fn preview(&mut self, editor: &Editor) {
        let Some(doc) = editor.doc.as_ref() else {
            return;
        };
        let offsets = self.drag_offsets(doc);
        let entries = self.map.renderer.entries_mut();
        let base = self
            .preview_base
            .get_or_insert_with(|| entries.iter().map(|e| e.world).collect());
        for (entry, world) in entries.iter_mut().zip(base.iter()) {
            entry.world = *world;
            if let Some(offset) = entry.object.and_then(|o| offsets.get(&o)) {
                entry.world.translation += Vec3A::from(*offset);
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
    /// under the mouse pointer. `size`: pixels of the map.
    pub fn draw_selection(&self, ctx: &egui::Context, editor: &Editor, size: (u32, u32)) {
        let Some(doc) = editor.doc.as_ref() else {
            return;
        };
        let params = self.params(size);
        let view_projection = params.projection * params.view;
        let ppp = ctx.pixels_per_point();
        let painter = ctx.layer_painter(egui::LayerId::background());
        let offsets = self.drag_offsets(doc);
        let ring = |center: Vec3, stroke: egui::Stroke| {
            let points: Option<Vec<egui::Pos2>> = (0..=RING_SEGMENTS)
                .map(|k| {
                    let angle = k as f32 / RING_SEGMENTS as f32 * std::f32::consts::TAU;
                    let p = center + Vec3::new(angle.cos(), 0.0, angle.sin()) * RING_RADIUS;
                    let clip = view_projection * Vec4::new(p.x, p.y, p.z, 1.0);
                    (clip.w > 0.0).then(|| {
                        let ndc = clip.truncate() / clip.w;
                        egui::pos2(
                            (ndc.x + 1.0) * 0.5 * size.0 as f32 / ppp,
                            (1.0 - ndc.y) * 0.5 * size.1 as f32 / ppp,
                        )
                    })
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
                let offset = offsets.get(&k).copied().unwrap_or(Vec3::ZERO);
                ring(self.map.scene.objects[k].position + offset, selected);
            }
        }
    }

    /// The start positions (no objects of the scene): a disc in the color of the slot with its number, on the ground.
    /// Every start position object is drawn, also one of a slot without a player.
    pub fn draw_start_positions(&self, ctx: &egui::Context, editor: &Editor, size: (u32, u32)) {
        let Some(level) = editor.level.as_ref() else {
            return;
        };
        let params = self.params(size);
        let view_projection = params.projection * params.view;
        let ppp = ctx.pixels_per_point();
        let painter = ctx.layer_painter(egui::LayerId::background());
        for object in level.start_positions() {
            let Some(slot) = object.owner else {
                continue;
            };
            let [x, y, z] = object.position;
            let clip = view_projection * Vec4::new(x, y, z, 1.0);
            if clip.w <= 0.0 {
                continue;
            }
            let ndc = clip.truncate() / clip.w;
            let at = egui::pos2(
                (ndc.x + 1.0) * 0.5 * size.0 as f32 / ppp,
                (1.0 - ndc.y) * 0.5 * size.1 as f32 / ppp,
            );
            let [r, g, b, _] = opennml_world::markers::marker_color(slot);
            painter.circle(
                at,
                11.0,
                egui::Color32::from_rgb(r, g, b),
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

    /// Camera inputs of a frame from egui: keys only if no text field has the focus, mouse wheel and look only if
    /// the pointer is over the map (not over a panel or dialog). The Delete key turns the game camera (as in the
    /// viewer) unless it went down while objects were selected (`selected`, before the pass): then it deletes them.
    pub fn input(&mut self, ctx: &egui::Context, selected: bool) -> FrameInput {
        use egui::Key;
        let keys = !ctx.egui_wants_keyboard_input();
        let delete_down = ctx.input(|i| i.key_down(Key::Delete));
        self.delete_deletes = delete_down && (self.delete_deletes || selected);
        let delete_turns = !self.delete_deletes;
        let over_map = !ctx.is_pointer_over_egui();
        let ppp = ctx.pixels_per_point();
        let (axis, wheel, look, fast) = ctx.input(|i| {
            let axis = |plus: Key, minus: Key| {
                if keys {
                    i8::from(i.key_down(plus)) - i8::from(i.key_down(minus))
                } else {
                    0
                }
            };
            let axes = [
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
            ];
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
            (axes, wheel, look, keys && i.modifiers.shift)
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
        let params = map.view_params(size, aspect(), false, self.clock_ms);
        map.prepare_shadows(device, queue, &params);
        map.prepare_effects(device, queue, vfs, &params, Some(self.clock_ms));
        map.render_world(device, queue, encoder, target, size, &params);
    }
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
        pane.draw_selection(ctx, editor, size);
        pane.draw_start_positions(ctx, editor, size);
        crate::performance::draw(ctx, map_area, editor, pane.drawn_objects());
    }
    (actions, input)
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
