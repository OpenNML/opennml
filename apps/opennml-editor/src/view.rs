//! Map view of the open document: the scene of the document in the map view of the game, the game camera (keys and
//! mouse wheel like the viewer) and the free camera (F2: WASD, Q/E, look with the right mouse button held).

use anyhow::Result;
use glam::Vec2;
use opennml_client::game::options::{AspectSetting, Controls, ViewOptions, WeatherSetting};
use opennml_document::Document;
use opennml_rda::Vfs;
use opennml_view::camera::{
    AspectMode, CameraController, CameraInput, FrameInput, FreeInput, advance_camera,
    toggle_free_camera,
};
use opennml_view::map::{MapLoad, MapView};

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
        })
    }

    pub fn free_camera(&self) -> bool {
        self.map.free.is_some()
    }

    pub fn toggle_free_camera(&mut self) {
        toggle_free_camera(&mut self.map.free, &self.map.camera);
    }

    /// Camera inputs of a frame from egui: keys only if no text field has the focus, mouse wheel and look only if
    /// the pointer is over the map (not over a panel or dialog).
    pub fn input(&mut self, ctx: &egui::Context) -> FrameInput {
        use egui::Key;
        let keys = !ctx.egui_wants_keyboard_input();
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
                axis(Key::Insert, Key::Delete),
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
