//! The editor in its window: event loop, GPU, egui, the map view of the open document.

use std::time::Instant;

use opennml_client::window::{WindowFrame, WindowMode, WindowShell};
use opennml_render::BackendChoice;
use opennml_view::camera::FrameInput;
use opennml_view::egui_layer::EguiLayer;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

use crate::editor::{Action, Editor, Pending};
use crate::preview::ModelPreview;
use crate::view::{MapPane, clear, surface, view_options};

/// Inner size of the window at start (logical pixels).
const WINDOW_SIZE: (u32, u32) = (1280, 800);

/// Window settings from the command line.
pub struct WindowOptions {
    pub mode: WindowMode,
    pub monitor: Option<usize>,
    pub backend: BackendChoice,
}

pub struct App {
    editor: Editor,
    options: WindowOptions,
    shell: Option<WindowShell>,
    egui: Option<EguiLayer>,
    pane: Option<MapPane>,
    /// Model preview of the palette.
    preview: Option<ModelPreview>,
    title: String,
    started: Instant,
    last_frame: Option<Instant>,
    error: Option<anyhow::Error>,
}

impl App {
    pub fn new(editor: Editor, options: WindowOptions) -> Self {
        Self {
            editor,
            options,
            shell: None,
            egui: None,
            pane: None,
            preview: None,
            title: String::new(),
            started: Instant::now(),
            last_frame: None,
            error: None,
        }
    }

    /// The error that ended the event loop, if any.
    pub fn into_result(self) -> anyhow::Result<()> {
        self.error.map_or(Ok(()), Err)
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: anyhow::Error) {
        log::error!("{error:#}");
        self.error = Some(error);
        event_loop.exit();
    }

    /// Builds the map view of the open document anew (after opening or saving under a new name).
    fn reload(&mut self) {
        let (Some(shell), Some(doc)) = (&self.shell, &self.editor.doc) else {
            self.pane = None;
            return;
        };
        let gpu = &shell.gpu;
        let view = view_options(shell.ui_width());
        let free = self.pane.as_ref().is_some_and(MapPane::free_camera);
        match MapPane::build(
            &gpu.device,
            &gpu.queue,
            gpu.surface_format(),
            &self.editor.vfs,
            doc,
            &view,
        ) {
            Ok(mut pane) => {
                if free {
                    pane.toggle_free_camera();
                }
                self.pane = Some(pane);
            }
            Err(error) => {
                log::error!("{error:#}");
                self.pane = None;
                self.editor.status = Some(
                    self.editor
                        .texts
                        .fill(crate::texts::NOT_OPENED, &[&format!("{error:#}")]),
                );
            }
        }
    }

    /// Shows the objects of the document anew after a command, undo or redo.
    fn refresh_objects(&mut self) {
        let (Some(shell), Some(doc), Some(pane)) = (&self.shell, &self.editor.doc, &mut self.pane)
        else {
            return;
        };
        let gpu = &shell.gpu;
        if let Err(error) = pane.refresh_objects(&gpu.device, &gpu.queue, &self.editor.vfs, doc) {
            log::error!("{error:#}");
            self.editor.status = Some(format!("{error:#}"));
        }
    }

    fn apply(&mut self, event_loop: &ActiveEventLoop, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Reload => self.reload(),
                Action::ObjectsChanged => self.refresh_objects(),
                Action::ToggleFreeCamera => {
                    if let Some(pane) = &mut self.pane {
                        pane.toggle_free_camera();
                    }
                }
                Action::Quit => event_loop.exit(),
            }
        }
        self.editor.free_camera = self.pane.as_ref().is_some_and(MapPane::free_camera);
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let dt_ms = self
            .last_frame
            .replace(now)
            .map_or(0.0, |last| (now - last).as_secs_f32() * 1000.0)
            .min(100.0);
        let now_ms = (now - self.started).as_secs_f64() * 1000.0;
        let (Some(shell), Some(egui)) = (&mut self.shell, &mut self.egui) else {
            return;
        };
        let mut actions = Vec::new();
        let mut input = FrameInput::default();
        {
            let editor = &mut self.editor;
            let pane = &mut self.pane;
            let gpu = &shell.gpu;
            let size = gpu.size();
            egui.run_ui(&shell.window, &gpu.device, &gpu.queue, now_ms, |ui| {
                (actions, input) = surface(ui, editor, pane.as_mut(), size);
            });
        }
        self.apply(event_loop, actions);
        let title = self.editor.title();
        let (Some(shell), Some(egui)) = (&mut self.shell, &mut self.egui) else {
            return;
        };
        if title != self.title {
            shell.window.set_title(&title);
            self.title = title;
        }
        if shell.minimized() {
            return;
        }
        let size = shell.gpu.size();
        let vfs = &self.editor.vfs;
        if let Some(pane) = &mut self.pane {
            pane.advance(vfs, input, size, dt_ms);
        }
        let model = self.editor.chosen_model();
        if let Some(preview) = &mut self.preview {
            preview.update(
                &shell.gpu.device,
                &shell.gpu.queue,
                vfs,
                model.as_deref(),
                dt_ms,
            );
            self.editor.palette.preview = preview.texture_for(model.as_deref());
        }
        let vfs = &self.editor.vfs;
        let (pane, preview) = (&mut self.pane, &mut self.preview);
        shell.gpu.render(|device, queue, encoder, target, size| {
            if let Some(preview) = preview {
                preview.render(device, queue, vfs, encoder);
            }
            match pane {
                Some(pane) => pane.render(device, queue, vfs, encoder, target, size),
                None => clear(encoder, target),
            }
            egui.paint(device, queue, encoder, target, size);
        });
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.shell.is_some() {
            return;
        }
        let mut shell = match WindowShell::create(
            event_loop,
            &self.editor.title(),
            WINDOW_SIZE,
            self.options.backend,
            self.options.monitor,
            self.options.mode,
            WindowFrame::Resizable,
        ) {
            Ok(shell) => shell,
            Err(error) => return self.fail(event_loop, error),
        };
        shell.apply_mode(event_loop);
        let mut egui = EguiLayer::new(&shell.window, &shell.gpu.device, shell.gpu.surface_format());
        self.preview = Some(ModelPreview::new(
            &shell.gpu.device,
            &mut egui,
            &view_options(0).language_tag,
        ));
        self.egui = Some(egui);
        self.shell = Some(shell);
        self.reload();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let (Some(shell), Some(egui)) = (&self.shell, &mut self.egui) {
            egui.on_window_event(&shell.window, &event);
        }
        match event {
            WindowEvent::CloseRequested => {
                let actions = self.editor.request(Pending::Quit);
                self.apply(event_loop, actions);
            }
            WindowEvent::Resized(size) => {
                if let Some(shell) = &mut self.shell {
                    shell.resized(size.width, size.height);
                }
            }
            WindowEvent::RedrawRequested => self.frame(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(shell) = &mut self.shell {
            shell.schedule(event_loop, false);
        }
    }
}
