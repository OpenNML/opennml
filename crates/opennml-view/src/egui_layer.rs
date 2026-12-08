//! egui on window and GPU for the tools (viewer, editor): input from the window or from the control channel, one pass
//! per frame, painting over the finished frame. [`EguiLayer::run_input`] runs a pass on given input, without a
//! window (screenshots).

use egui::Pos2;
use winit::window::Window;

/// Texture changes of a pass: `upload` for every new or changed texture, the freed ones go to
/// `free_after_paint` (free them only after painting). Empties the delta: egui checks in the debug build on
/// dropping that nothing was left unprocessed.
fn apply_textures(
    mut delta: egui::TexturesDelta,
    mut upload: impl FnMut(egui::TextureId, &egui::epaint::ImageDelta),
    free_after_paint: &mut Vec<egui::TextureId>,
) {
    for (id, deltas) in delta.set.drain() {
        for image in &deltas {
            upload(id, image);
        }
    }
    free_after_paint.extend(delta.free.drain());
}

/// egui on window and GPU: input, one pass per frame, painting over the finished frame.
pub struct EguiLayer {
    pub ctx: egui::Context,
    /// Input from the window; `None` for a layer without a window ([`EguiLayer::headless`]).
    state: Option<egui_winit::State>,
    renderer: egui_wgpu::Renderer,
    paint: Vec<egui::ClippedPrimitive>,
    textures_free: Vec<egui::TextureId>,
}

impl EguiLayer {
    /// Without animations (expanding and collapsing, fading in): same steps yield same frames.
    pub fn new(window: &Window, device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let mut layer = Self::headless(device, format);
        layer.state = Some(egui_winit::State::new(
            layer.ctx.clone(),
            egui::ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            None,
            Some(device.limits().max_texture_dimension_2d as usize),
        ));
        layer
    }

    /// A layer without a window: passes only via [`EguiLayer::run_input`].
    pub fn headless(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let renderer =
            egui_wgpu::Renderer::new(device, format, egui_wgpu::RendererOptions::default());
        Self {
            ctx,
            state: None,
            renderer,
            paint: Vec::new(),
            textures_free: Vec::new(),
        }
    }

    /// Window event to egui; `true` if egui claims it for itself (e.g. a click into the
    /// window).
    pub fn on_window_event(&mut self, window: &Window, event: &winit::event::WindowEvent) -> bool {
        self.state
            .as_mut()
            .is_some_and(|state| state.on_window_event(window, event).consumed)
    }

    /// Screen point (physical pixels) in egui points.
    fn points(&self, x: f64, y: f64) -> Pos2 {
        let ppp = self.ctx.pixels_per_point();
        Pos2::new(x as f32 / ppp, y as f32 / ppp)
    }

    /// Queues an event for the next pass (only with a window).
    fn push_event(&mut self, event: egui::Event) {
        if let Some(state) = &mut self.state {
            state.egui_input_mut().events.push(event);
        }
    }

    /// Mouse movement of the control channel to egui (takes effect in the next pass).
    pub fn pointer_moved(&mut self, x: f64, y: f64) {
        let pos = self.points(x, y);
        self.push_event(egui::Event::PointerMoved(pos));
    }

    /// Pointer of the control channel leaves the window.
    pub fn pointer_gone(&mut self) {
        self.push_event(egui::Event::PointerGone);
    }

    /// Mouse button of the control channel to egui; `true` if the point lies over an egui window of the
    /// last pass (then a press belongs to egui, not to the map).
    pub fn pointer_button(
        &mut self,
        x: f64,
        y: f64,
        primary: bool,
        pressed: bool,
        shift: bool,
        ctrl: bool,
    ) -> bool {
        let pos = self.points(x, y);
        self.push_event(egui::Event::PointerButton {
            pos,
            button: if primary {
                egui::PointerButton::Primary
            } else {
                egui::PointerButton::Secondary
            },
            pressed,
            modifiers: egui::Modifiers {
                shift,
                ctrl,
                command: ctrl,
                ..Default::default()
            },
        });
        self.ctx
            .layer_id_at(pos)
            .is_some_and(|l| l.order != egui::Order::Background)
    }

    /// One pass at time `now_ms` of the virtual clock (instead of the real time of egui-winit): take
    /// over input, run `build`, queue textures and triangles.
    pub fn run(
        &mut self,
        window: &Window,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        now_ms: f64,
        mut build: impl FnMut(&egui::Context),
    ) {
        self.run_ui(window, device, queue, now_ms, |ui| build(ui.ctx()));
    }

    /// Like [`EguiLayer::run`], with the root [`egui::Ui`] of the pass (for panels).
    pub fn run_ui(
        &mut self,
        window: &Window,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        now_ms: f64,
        build: impl FnMut(&mut egui::Ui),
    ) {
        let Some(state) = &mut self.state else {
            return;
        };
        let mut input = state.take_egui_input(window);
        input.time = Some(now_ms / 1000.0);
        let platform = self.pass(device, queue, input, build);
        if let Some(state) = &mut self.state {
            state.handle_platform_output(window, platform);
        }
    }

    /// One pass on the given input (without a window: the screen size in `input.screen_rect`, the scale in
    /// `input.viewports`); the platform output (cursor, clipboard) is dropped.
    pub fn run_input(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        input: egui::RawInput,
        build: impl FnMut(&mut egui::Ui),
    ) {
        self.pass(device, queue, input, build);
    }

    fn pass(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        input: egui::RawInput,
        mut build: impl FnMut(&mut egui::Ui),
    ) -> egui::PlatformOutput {
        let output = self.ctx.run_ui(input, &mut build);
        let renderer = &mut self.renderer;
        apply_textures(
            output.textures_delta,
            |id, delta| renderer.update_texture(device, queue, id, delta),
            &mut self.textures_free,
        );
        self.paint = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        output.platform_output
    }

    /// Registers a texture the caller draws into itself (for example a model preview), to be shown with an
    /// [`egui::Image`]; it stays registered as long as the layer lives.
    pub fn register_native_texture(
        &mut self,
        device: &wgpu::Device,
        view: &wgpu::TextureView,
    ) -> egui::TextureId {
        self.renderer
            .register_native_texture(device, view, wgpu::FilterMode::Linear)
    }

    /// Points the registered texture `id` at `view` (a texture drawn by the caller that changed its size).
    pub fn update_native_texture(
        &mut self,
        device: &wgpu::Device,
        view: &wgpu::TextureView,
        id: egui::TextureId,
    ) {
        self.renderer.update_egui_texture_from_wgpu_texture(
            device,
            view,
            wgpu::FilterMode::Linear,
            id,
        );
    }

    /// Releases a texture registered with [`Self::register_native_texture`].
    pub fn free_native_texture(&mut self, id: egui::TextureId) {
        self.renderer.free_texture(&id);
    }

    /// Paints the last pass over `target` (size in physical pixels).
    pub fn paint(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: (u32, u32),
    ) {
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [size.0, size.1],
            pixels_per_point: self.ctx.pixels_per_point(),
        };
        let extra = self
            .renderer
            .update_buffers(device, queue, encoder, &self.paint, &screen);
        if !extra.is_empty() {
            queue.submit(extra);
        }
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            })
            .forget_lifetime();
        self.renderer.render(&mut pass, &self.paint, &screen);
        drop(pass);
        for id in std::mem::take(&mut self.textures_free) {
            self.renderer.free_texture(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Color32;

    /// The texture delta is consumed (egui checks in the debug build on dropping that it is empty): first
    /// upload the font atlas and a loaded texture, after dropping the handle queue the release.
    #[test]
    fn apply_textures_consumes_delta() {
        let ctx = egui::Context::default();
        let mut handle = None;
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.label("Rank");
            handle = Some(ui.ctx().load_texture(
                "rank",
                egui::ColorImage::filled([4, 4], Color32::WHITE),
                egui::TextureOptions::NEAREST,
            ));
        });
        let id = handle.as_ref().unwrap().id();
        let mut uploaded = Vec::new();
        let mut free = Vec::new();
        apply_textures(output.textures_delta, |id, _| uploaded.push(id), &mut free);
        assert!(uploaded.contains(&egui::TextureId::default()));
        assert!(uploaded.contains(&id));
        assert!(free.is_empty());

        drop(handle);
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.label("Rank");
        });
        uploaded.clear();
        apply_textures(output.textures_delta, |id, _| uploaded.push(id), &mut free);
        assert!(uploaded.is_empty());
        assert_eq!(free, vec![id]);
    }
}
