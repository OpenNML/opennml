//! The editor in its window: event loop, GPU, egui, the map view of the open document, the control channel.

use std::sync::mpsc;
use std::time::Instant;

use anyhow::bail;
use image::RgbaImage;
use opennml_client::control::ControlEvent;
use opennml_client::snapshot::png_data;
use opennml_client::window::{WindowFrame, WindowMode, WindowShell};
use opennml_control::{Command, HelloInfo, PROTOCOL_VERSION, Request, Response};
use opennml_render::{BackendChoice, render_to_image};
use opennml_view::camera::FrameInput;
use opennml_view::egui_layer::EguiLayer;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

use crate::editor::{Action, Editor, Pending};
use crate::preview::ModelPreview;
use crate::test_play::{self, Host, TestSession};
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
    /// The running test play.
    test: Option<TestSession>,
    title: String,
    started: Instant,
    last_frame: Option<Instant>,
    error: Option<anyhow::Error>,
    /// Commands of the control channel (`--control`).
    control: Option<mpsc::Receiver<ControlEvent>>,
    /// Commands of the control channel answered so far.
    answered: u64,
    /// The editor ends on a command of the control channel (`quit`, `editor_close`).
    quit_requested: bool,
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
            test: None,
            title: String::new(),
            started: Instant::now(),
            last_frame: None,
            error: None,
            control: None,
            answered: 0,
            quit_requested: false,
        }
    }

    /// Takes the commands of the control channel from `commands`.
    pub fn with_control(mut self, commands: Option<mpsc::Receiver<ControlEvent>>) -> Self {
        self.control = commands;
        self
    }

    /// Did a command of the control channel end the editor?
    pub fn quit_requested(&self) -> bool {
        self.quit_requested
    }

    /// Number of commands of the control channel answered.
    pub fn answered(&self) -> u64 {
        self.answered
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
                Action::LookAt([x, z]) => {
                    if let Some(pane) = &mut self.pane {
                        pane.look_at(x, z);
                    }
                }
                Action::StartTestPlay(slot) => {
                    if let (Some(shell), Some(egui)) = (&self.shell, &mut self.egui) {
                        let host = Host {
                            device: &shell.gpu.device,
                            queue: &shell.gpu.queue,
                            egui,
                        };
                        let size = shell.gpu.size();
                        // The status line tells why it did not start.
                        let _ =
                            test_play::start(&mut self.test, &mut self.editor, host, slot, size);
                    }
                }
                Action::TestPlay(action) => {
                    if let Some(egui) = &mut self.egui
                        && let Err(error) =
                            test_play::act(&mut self.test, &mut self.editor, egui, action)
                    {
                        self.editor.status = Some(error);
                    }
                }
                Action::Quit => event_loop.exit(),
            }
        }
        self.editor.free_camera = self.pane.as_ref().is_some_and(MapPane::free_camera);
        self.editor.camera_target = self
            .pane
            .as_ref()
            .map(|pane| pane.map.camera.target.to_array());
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
            let (pane, test) = (&mut self.pane, &mut self.test);
            let gpu = &shell.gpu;
            let size = gpu.size();
            egui.run_ui(&shell.window, &gpu.device, &gpu.queue, now_ms, |ui| {
                // egui may run several passes in one frame (a pass that changed the layout is discarded): the
                // actions of every pass count, the camera input of the last.
                let (pass, pass_input) = surface(ui, editor, pane.as_mut(), test.as_mut(), size);
                actions.extend(pass);
                input = pass_input;
            });
        }
        self.apply(event_loop, actions);
        if let (Some(shell), Some(egui)) = (&self.shell, &mut self.egui) {
            let host = Host {
                device: &shell.gpu.device,
                queue: &shell.gpu.queue,
                egui,
            };
            test_play::frame(&mut self.test, &mut self.editor, host, dt_ms);
        }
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
        let (pane, preview, test) = (&mut self.pane, &mut self.preview, &mut self.test);
        shell.gpu.render(|device, queue, encoder, target, size| {
            if let Some(preview) = preview {
                preview.render(device, queue, vfs, encoder);
            }
            draw_view(device, queue, vfs, encoder, target, size, pane, test);
            egui.paint(device, queue, encoder, target, size);
        });
    }
}

impl App {
    /// Answers the waiting commands of the control channel.
    fn run_control(&mut self, event_loop: &ActiveEventLoop) {
        while let Some(event) = self.control.as_ref().and_then(|rx| rx.try_recv().ok()) {
            let ControlEvent { request, reply } = event;
            let Request { id, command } = request;
            let response = command
                .validate()
                .and_then(|()| self.execute(event_loop, id, command))
                .unwrap_or_else(|message| Response::error(id, message));
            if reply.send(response).is_ok() {
                self.answered += 1;
            }
        }
    }

    fn execute(
        &mut self,
        event_loop: &ActiveEventLoop,
        id: u64,
        command: Command,
    ) -> Result<Response, String> {
        match command {
            Command::Hello => Ok(Response::ok(
                id,
                HelloInfo {
                    protocol: PROTOCOL_VERSION,
                    pid: std::process::id(),
                    backend: self
                        .shell
                        .as_ref()
                        .map(|s| format!("{:?}", s.gpu.backend())),
                    adapter: self
                        .shell
                        .as_ref()
                        .map(|s| s.gpu.adapter_name().to_string()),
                },
            )),
            Command::Screenshot { max_size, .. } => {
                let img = self.capture(event_loop).map_err(|e| format!("{e:#}"))?;
                png_data(&img, max_size).map(|data| Response::ok(id, data))
            }
            Command::Quit => {
                self.quit_requested = true;
                event_loop.exit();
                Ok(Response::ok(id, ()))
            }
            other => {
                if let (Some(shell), Some(egui)) = (&self.shell, &mut self.egui) {
                    let host = Host {
                        device: &shell.gpu.device,
                        queue: &shell.gpu.queue,
                        egui,
                    };
                    let size = shell.gpu.size();
                    if let Some(result) =
                        test_play::control(&mut self.test, &mut self.editor, host, size, &other)
                    {
                        return result.map(|value| Response::ok(id, value));
                    }
                }
                let reply = crate::control::execute(&mut self.editor, other)?;
                if reply.actions.contains(&Action::Quit) {
                    self.quit_requested = true;
                }
                self.apply(event_loop, reply.actions);
                Ok(Response::ok(id, reply.value))
            }
        }
    }

    /// Picture of the window as it shows now: two frames first (egui lays out from the sizes of the previous pass,
    /// a change by the control channel is in the panels then), then map and surface into an image.
    fn capture(&mut self, event_loop: &ActiveEventLoop) -> anyhow::Result<RgbaImage> {
        self.frame(event_loop);
        self.frame(event_loop);
        let (Some(shell), Some(egui)) = (&self.shell, &mut self.egui) else {
            bail!("graphics not ready yet")
        };
        let gpu = &shell.gpu;
        let size = gpu.size();
        let vfs = &self.editor.vfs;
        let (pane, test) = (&mut self.pane, &mut self.test);
        render_to_image(
            &gpu.device,
            &gpu.queue,
            size,
            gpu.surface_format(),
            |encoder, view| {
                draw_view(
                    &gpu.device,
                    &gpu.queue,
                    vfs,
                    encoder,
                    view,
                    size,
                    pane,
                    test,
                );
                egui.paint(&gpu.device, &gpu.queue, encoder, view, size);
            },
        )
    }
}

/// The view below the surface: during a test play the match into its picture (the surface shows it) over a cleared
/// target, otherwise the map of the document.
#[allow(clippy::too_many_arguments)]
pub fn draw_view(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    vfs: &opennml_rda::Vfs,
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    size: (u32, u32),
    pane: &mut Option<MapPane>,
    test: &mut Option<TestSession>,
) {
    if let Some(test) = test {
        test.render(device, queue, encoder);
        clear(encoder, target);
        return;
    }
    match pane {
        Some(pane) => pane.render(device, queue, vfs, encoder, target, size),
        None => clear(encoder, target),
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

    /// The control channel woke the event loop.
    fn user_event(&mut self, event_loop: &ActiveEventLoop, _event: ()) {
        self.run_control(event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.run_control(event_loop);
        if let Some(shell) = &mut self.shell {
            shell.schedule(event_loop, false);
        }
    }
}
