//! Model preview of the place menu: the model browser of the viewer ([`BrowserView`]) draws the model of a
//! type, turning slowly, into a texture that the place menu and the toolbar show as an image.

use opennml_rda::Vfs;
use opennml_render::CAPTURE_FORMAT;
use opennml_view::browser::{BrowserView, find_model};
use opennml_view::camera::AspectMode;
use opennml_view::egui_layer::EguiLayer;

/// Edge of the preview texture in pixels.
pub const SIZE: u32 = 256;
/// Turn of the model per millisecond (in the units of [`opennml_view::browser::Orbit::drag`]).
const TURN_PER_MS: f32 = 0.03;

/// The preview texture and the browser drawing into it.
pub struct ModelPreview {
    /// Created with the first model (loads fonts and type data).
    browser: Option<BrowserView>,
    view: wgpu::TextureView,
    id: egui::TextureId,
    /// Model shown, as chosen ([`crate::editor::Editor::preview_model`]).
    model: Option<String>,
    /// The browser could load the model.
    loaded: bool,
    clock_ms: f32,
    language_tag: String,
}

impl ModelPreview {
    /// Creates the texture and registers it with `egui`.
    pub fn new(device: &wgpu::Device, egui: &mut EguiLayer, language_tag: &str) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("model preview"),
            size: wgpu::Extent3d {
                width: SIZE,
                height: SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: CAPTURE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let id = egui.register_native_texture(device, &view);
        Self {
            browser: None,
            view,
            id,
            model: None,
            loaded: false,
            clock_ms: 0.0,
            language_tag: language_tag.to_string(),
        }
    }

    /// The texture for the place menu if it shows `model` (the model chosen in the last pass).
    pub fn texture_for(&self, model: Option<&str>) -> Option<egui::TextureId> {
        (self.loaded && model.is_some() && self.model.as_deref() == model).then_some(self.id)
    }

    /// Shows `model` (normalized VFS path) and advances the clock by `dt_ms`.
    pub fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        model: Option<&str>,
        dt_ms: f32,
    ) {
        self.clock_ms += dt_ms;
        if self.model.as_deref() != model {
            self.model = model.map(str::to_string);
            self.loaded = false;
            if let Some(model) = model {
                self.select(device, queue, vfs, model);
            }
        }
        if let Some(browser) = &mut self.browser
            && self.loaded
        {
            browser
                .orbit
                .drag(glam::Vec2::new(dt_ms * TURN_PER_MS, 0.0));
            browser.update(device, queue, vfs, self.clock_ms);
        }
    }

    fn select(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, vfs: &Vfs, model: &str) {
        if self.browser.is_none() {
            match BrowserView::new(
                device,
                queue,
                CAPTURE_FORMAT,
                vfs,
                None,
                self.clock_ms,
                1,
                &self.language_tag,
                SIZE,
            ) {
                Ok(browser) => self.browser = Some(browser),
                Err(error) => {
                    log::warn!("model preview: {error:#}");
                    return;
                }
            }
        }
        let Some(browser) = &mut self.browser else {
            return;
        };
        match find_model(&browser.paths, model) {
            Ok(index) => {
                browser.select(vfs, index, self.clock_ms);
                self.loaded = browser.status.is_none();
            }
            Err(error) => log::warn!("model preview: {error:#}"),
        }
    }

    /// Draws the model into the texture (nothing if no model is shown).
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let Some(browser) = &mut self.browser else {
            return;
        };
        if !self.loaded {
            return;
        }
        let size = (SIZE, SIZE);
        let params = browser.view_params(size, AspectMode::Correct, self.clock_ms);
        browser.render_scene(device, queue, vfs, encoder, &self.view, size, &params);
    }
}
