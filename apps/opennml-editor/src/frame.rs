//! One frame of the editor, the same in the window ([`crate::app`]) and in a scripted run ([`crate::script`]): the
//! actions of every egui pass of the surface, carrying them out, the test play, the camera of the map and the model
//! preview.

use anyhow::Result;
use opennml_view::camera::FrameInput;
use opennml_view::egui_layer::EguiLayer;

use crate::editor::{Action, Editor};
use crate::preview::ModelPreview;
use crate::test_play::{self, Host, TestSession};
use crate::view::{MapPane, surface, view_options};

/// What egui produced in one frame. egui may run several passes in one frame (a pass that changed the layout is
/// discarded): the actions of every pass count, the camera input of the last.
#[derive(Default)]
pub struct Passes {
    pub actions: Vec<Action>,
    pub input: FrameInput,
}

impl Passes {
    /// One pass of the surface ([`surface`]).
    pub fn pass(
        &mut self,
        ui: &mut egui::Ui,
        editor: &mut Editor,
        pane: Option<&mut MapPane>,
        test: Option<&mut TestSession>,
        size: (u32, u32),
    ) {
        let (actions, input) = surface(ui, editor, pane, test, size);
        self.actions.extend(actions);
        self.input = input;
    }
}

/// The map view of the open document of `editor` for targets of `format`, laid out for a surface `ui_width` pixels
/// wide; `None` without a document.
pub fn build_pane(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    format: wgpu::TextureFormat,
    ui_width: u32,
    editor: &Editor,
) -> Result<Option<MapPane>> {
    editor
        .doc
        .as_ref()
        .map(|doc| {
            MapPane::build(
                device,
                queue,
                format,
                &editor.vfs,
                doc,
                editor.map_scene()?,
                &view_options(ui_width),
            )
        })
        .transpose()
}

/// What a frame works on besides the editor: GPU, egui, the map view and the test play.
pub struct Stage<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    /// Format of the targets the map view renders into.
    pub format: wgpu::TextureFormat,
    /// Width the surface is laid out for ([`view_options`]).
    pub ui_width: u32,
    /// Size of the picture in pixels.
    pub size: (u32, u32),
    pub egui: &'a mut EguiLayer,
    pub pane: &'a mut Option<MapPane>,
    pub test: &'a mut Option<TestSession>,
}

impl Stage<'_> {
    /// The rest of a frame after its egui passes: carries out the actions ([`Stage::apply`]) and runs the test play
    /// `dt_ms`. `true` if the editor quits.
    pub fn step(&mut self, editor: &mut Editor, actions: Vec<Action>, dt_ms: f32) -> bool {
        let quit = self.apply(editor, actions);
        let host = Host {
            device: self.device,
            queue: self.queue,
            egui: self.egui,
        };
        test_play::frame(self.test, editor, host, dt_ms);
        quit
    }

    /// Carries out `actions` of the surface or the control channel; afterwards the editor knows the camera of the map.
    /// A failure shows in the status line. `true` if the editor quits.
    pub fn apply(&mut self, editor: &mut Editor, actions: Vec<Action>) -> bool {
        let mut quit = false;
        for action in actions {
            match action {
                Action::Reload => self.reload(editor),
                Action::ObjectsChanged => {
                    if let (Some(pane), Some(doc)) = (self.pane.as_mut(), editor.doc.as_ref()) {
                        match editor.map_scene() {
                            Ok(scene) => {
                                let vfs = &editor.vfs;
                                pane.refresh_objects(self.device, self.queue, vfs, doc, scene);
                            }
                            Err(error) => {
                                log::error!("{error:#}");
                                editor.status = Some(format!("{error:#}"));
                            }
                        }
                    }
                }
                Action::TerrainChanged(change) => {
                    if let (Some(pane), Some(doc)) = (self.pane.as_mut(), editor.doc.as_ref()) {
                        let vfs = &editor.vfs;
                        pane.refresh_terrain(self.device, self.queue, vfs, doc.terrain(), &change);
                    }
                }
                Action::PreviewWater(params) => {
                    if let Some(pane) = self.pane.as_mut() {
                        pane.preview_water(self.device, self.queue, &editor.vfs, &params);
                    }
                }
                Action::PreviewStroke(preview) => {
                    if let (Some(pane), Some(doc)) = (self.pane.as_mut(), editor.doc.as_ref()) {
                        let vfs = &editor.vfs;
                        pane.preview_stroke(self.device, self.queue, vfs, doc, &preview);
                    }
                }
                Action::ToggleFreeCamera => {
                    if let Some(pane) = self.pane.as_mut() {
                        pane.toggle_free_camera();
                    }
                }
                Action::LookAt([x, z]) => {
                    if let Some(pane) = self.pane.as_mut() {
                        pane.look_at(x, z);
                    }
                }
                Action::Camera(pose) => {
                    if let Some(pane) = self.pane.as_mut() {
                        pane.set_camera(&pose);
                    }
                }
                Action::StartTestPlay(slot) => {
                    let host = Host {
                        device: self.device,
                        queue: self.queue,
                        egui: self.egui,
                    };
                    // The status line tells why it did not start.
                    let _ = test_play::start(self.test, editor, host, slot, self.size);
                }
                Action::TestPlay(action) => {
                    if let Err(error) = test_play::act(self.test, editor, self.egui, action) {
                        log::warn!("test play: {error}");
                        editor.status = Some(error);
                    }
                }
                Action::Quit => quit = true,
            }
        }
        let view = self
            .pane
            .as_ref()
            .map(|pane| (&pane.map.camera, pane.map.free.as_ref()));
        crate::camera::mirror(editor, view);
        quit
    }

    /// Builds the map view of the open document anew (after opening or saving under a new name); the free camera
    /// stays on. A failure leaves no map and shows in the status line.
    pub fn reload(&mut self, editor: &mut Editor) {
        let free = self.pane.as_ref().is_some_and(MapPane::free_camera);
        match build_pane(self.device, self.queue, self.format, self.ui_width, editor) {
            Ok(mut pane) => {
                if let Some(pane) = pane.as_mut().filter(|_| free) {
                    pane.toggle_free_camera();
                }
                *self.pane = pane;
            }
            Err(error) => {
                log::error!("{error:#}");
                *self.pane = None;
                editor.status = Some(
                    editor
                        .texts
                        .fill(crate::texts::NOT_OPENED, &[&format!("{error:#}")]),
                );
            }
        }
    }

    /// Moves the camera of the map by `input` and advances map and model preview by `dt_ms`; the place menu gets the
    /// preview of the type under the pointer or being placed.
    pub fn animate(
        &mut self,
        editor: &mut Editor,
        preview: Option<&mut ModelPreview>,
        input: FrameInput,
        dt_ms: f32,
    ) {
        if let Some(pane) = self.pane.as_mut() {
            pane.advance(&editor.vfs, input, self.size, dt_ms);
        }
        let model = editor.preview_model();
        if let Some(preview) = preview {
            preview.update(
                self.device,
                self.queue,
                &editor.vfs,
                model.as_deref(),
                dt_ms,
            );
            editor.place_menu.preview = preview.texture_for(model.as_deref());
        }
    }
}
