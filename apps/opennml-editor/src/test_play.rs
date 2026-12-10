//! Embedded test play: a match of the client on the working state ([`opennml_document::TestPlay`], the file set in
//! the memory layer) draws world and game UI (bar, minimap, info windows) into a texture that the editor shows in its
//! view. The editor passes the mouse over the picture and the keys on to the match; the panel of the test play sets
//! pause, game speed, fog off and the player's slot. Ending drops the match, the document stays as it was.

use anyhow::Result;
use opennml_client::game::hotkeys::HotkeyCommand;
use opennml_client::game::options::ViewOptions;
use opennml_client::game_flow::player_display_name;
use opennml_client::game_session::{GameSession, SessionGpu};
use opennml_client::keys::{InputEvent, KeyCode, MouseButton};
use opennml_client::ui_layer::{UiLayer, screen_of};
use opennml_client::vk::{HeldVk, MOUSE_LEFT, MOUSE_MIDDLE, MOUSE_RIGHT, vk_of_layout};
use opennml_document::{Document, TestPlay, TestPlayError, TestPlayKind};
use opennml_rda::Vfs;
use opennml_render::{CAPTURE_FORMAT, UiRenderer};
use opennml_sim::id::PLAYER_SLOTS;
use opennml_sim::state::Control;
use opennml_view::egui_layer::EguiLayer;
use serde_json::{Value, json};

use crate::editor::Editor;

/// Game speed at the start (the default of the game, `GameSpeed` 10).
pub const START_SPEED: u8 = 10;
/// Game time of one simulation step in ms (`opennml_sim::tick::STEP_MS`): at speed 10 one frame of this length is
/// exactly one step.
const STEP_FRAME_MS: f32 = 50.0;
/// Speed at which one frame of [`STEP_FRAME_MS`] is one step.
const STEP_SPEED: u8 = 10;

/// What the editor's surface shows of a running test play (mirror, updated by the host every frame).
#[derive(Debug, Clone, PartialEq)]
pub struct TestStatus {
    pub slot: u8,
    pub kind: TestPlayKind,
    pub paused: bool,
    pub speed: u8,
    pub fog_off: bool,
    pub steps: u64,
    pub checksum: u64,
    /// Occupied slots with the display name of their player (the slot switch offers them).
    pub slots: Vec<(u8, String)>,
    /// The picture of the match.
    pub texture: egui::TextureId,
}

/// What the panel of the test play asks of the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestAction {
    SetPaused(bool),
    SetSpeed(u8),
    SetFogOff(bool),
    SetSlot(u8),
    End,
}

/// The texture the match draws into, registered with egui.
struct Target {
    view: wgpu::TextureView,
    id: egui::TextureId,
    size: (u32, u32),
}

impl Target {
    fn view(device: &wgpu::Device, size: (u32, u32)) -> wgpu::TextureView {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("test play"),
                size: wgpu::Extent3d {
                    width: size.0.max(1),
                    height: size.1.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: CAPTURE_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default())
    }
}

/// A running test play.
pub struct TestSession {
    play: TestPlay,
    session: GameSession,
    layer: UiLayer,
    renderer: UiRenderer,
    target: Target,
    /// Program clock of the match in ms (frame times since the start).
    clock_ms: f64,
    /// Held keys and mouse buttons as virtual keys (key path of the original: bindings and hotkeys).
    held: HeldVk,
    fog_off: bool,
    /// The pointer is over the picture.
    inside: bool,
    /// Mouse buttons pressed over the picture (their release goes to the match wherever it happens).
    buttons: Vec<MouseButton>,
}

fn gpu<'a>(device: &'a wgpu::Device, queue: &'a wgpu::Queue) -> SessionGpu<'a> {
    SessionGpu {
        device,
        queue,
        format: CAPTURE_FORMAT,
    }
}

impl TestSession {
    /// Starts a test play of `doc` with the player on `slot` (`None`: the first human player): the match loads from
    /// the memory layer of a copy of `vfs` the same way as a match from a file, in a picture of `size` pixels.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        egui: &mut EguiLayer,
        vfs: &Vfs,
        doc: &Document,
        slot: Option<u8>,
        size: (u32, u32),
        view: &ViewOptions,
    ) -> Result<Self> {
        let play = doc.test_play(vfs, slot)?;
        let size = (size.0.max(1), size.1.max(1));
        let mut session = GameSession::start(
            &gpu(device, queue),
            &play.vfs,
            &play.level_path,
            &mut |rules| Ok(play.setup(rules)),
            START_SPEED,
            view,
            size,
            &mut |_| {},
        )?;
        let layer = UiLayer::new(&play.vfs, &view.language_tag, size.0, None)?;
        let sim = session
            .sim_mut()
            .ok_or_else(|| anyhow::anyhow!("the level has no loadable rules"))?;
        sim.set_active_player(play.slot)
            .map_err(anyhow::Error::msg)?;
        let mode = sim.state.mode;
        let names = std::array::from_fn(|slot| player_display_name(sim, &layer.texts, slot as i32));
        session.set_game_type(mode);
        session.player_names = Some(names);
        let target_view = Target::view(device, size);
        let id = egui.register_native_texture(device, &target_view);
        log::info!(
            "Test play of {} ({:?}) as slot {}",
            play.level_path,
            play.kind,
            play.slot
        );
        Ok(Self {
            renderer: UiRenderer::new(device, CAPTURE_FORMAT),
            play,
            session,
            layer,
            target: Target {
                view: target_view,
                id,
                size,
            },
            clock_ms: 0.0,
            held: HeldVk::default(),
            fog_off: false,
            inside: false,
            buttons: Vec::new(),
        })
    }

    /// Releases the texture of the picture.
    pub fn end(self, egui: &mut EguiLayer) {
        egui.free_native_texture(self.target.id);
        log::info!(
            "Test play of {} ended after {} steps",
            self.play.level_path,
            self.session.steps()
        );
    }

    /// The picture in `size` pixels from now on (the area of the view changed).
    pub fn resize(&mut self, device: &wgpu::Device, egui: &mut EguiLayer, size: (u32, u32)) {
        let size = (size.0.max(1), size.1.max(1));
        if size == self.target.size {
            return;
        }
        self.target.view = Target::view(device, size);
        self.target.size = size;
        egui.update_native_texture(device, &self.target.view, self.target.id);
        self.session.resize(size.0, size.1);
    }

    /// The match is paused (the pause of the game, `togglepause`).
    pub fn paused(&self) -> bool {
        self.session.pause.sim
    }

    fn speed(&self) -> u8 {
        self.session.sim().map_or(START_SPEED, |sim| sim.game_speed)
    }

    fn slot(&self) -> u8 {
        self.session
            .sim()
            .map_or(self.play.slot, |sim| sim.active_player)
    }

    pub fn status(&self) -> TestStatus {
        let slots = self.session.sim().map_or_else(Vec::new, |sim| {
            let names = self.session.player_names.as_ref();
            (0..PLAYER_SLOTS)
                .filter(|&s| sim.state.players[s].control != Control::Empty)
                .map(|s| {
                    let name = names.map_or_else(String::new, |n| n[s].clone());
                    (s as u8, name)
                })
                .collect()
        });
        TestStatus {
            slot: self.slot(),
            kind: self.play.kind,
            paused: self.paused(),
            speed: self.speed(),
            fog_off: self.fog_off,
            steps: self.session.steps(),
            checksum: self.session.checksum(),
            slots,
            texture: self.target.id,
        }
    }

    /// Carries out an action of the panel ([`TestAction::End`] is the host's).
    pub fn apply(&mut self, action: TestAction) -> Result<(), String> {
        match action {
            TestAction::SetPaused(paused) => {
                if paused != self.paused() {
                    self.session.toggle_pause();
                }
            }
            TestAction::SetSpeed(speed) => {
                if let Some(sim) = self.session.sim_mut() {
                    sim.game_speed = speed.min(opennml_control::MAX_TEST_SPEED);
                }
            }
            TestAction::SetFogOff(off) => {
                self.fog_off = off;
                if let Some(sim) = self.session.sim_mut() {
                    sim.set_fog_shown(!off);
                }
            }
            TestAction::SetSlot(slot) => {
                let sim = self.session.sim_mut().ok_or("no match")?;
                if sim.active_player != slot {
                    sim.set_active_player(slot)?;
                    // As the slot switch of the viewer: the new player starts without a selection.
                    self.session.selection.clear();
                }
            }
            TestAction::End => {}
        }
        Ok(())
    }

    /// A frame of `dt_ms` milliseconds: the match runs by the program clock (pause and speed as set).
    pub fn advance(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, dt_ms: f32) {
        self.clock_ms += f64::from(dt_ms);
        self.session.held_vk = self.held.held();
        let gpu = gpu(device, queue);
        self.session
            .advance(&gpu, &self.play.vfs, self.clock_ms as u64, true, None);
        // The game menu and the diplomacy dialog belong to the game's menus: the panel of the test play stands in.
        for request in self.session.take_ui_requests() {
            log::debug!("Test play: {request:?} has no menu in the editor");
        }
        self.held.begin_round();
    }

    /// Runs exactly `steps` simulation steps without input, also while paused: frames of one step each at speed 10
    /// as if the match ran (also the fades and messages of the UI); pause and speed of the panel stay.
    pub fn step(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, steps: u32) {
        let speed = self.speed();
        let pause = std::mem::take(&mut self.session.pause);
        if let Some(sim) = self.session.sim_mut() {
            sim.game_speed = STEP_SPEED;
        }
        let target = self.session.steps() + u64::from(steps);
        // The first frame of a session has no frame time; after that every frame is one step.
        let mut idle = 0;
        while self.session.steps() < target && idle < 2 {
            let before = self.session.steps();
            self.advance(device, queue, STEP_FRAME_MS);
            idle = if self.session.steps() == before {
                idle + 1
            } else {
                0
            };
        }
        if self.session.steps() < target {
            log::warn!("Test play: step frames computed no step");
        }
        self.session.pause = pause;
        if let Some(sim) = self.session.sim_mut() {
            sim.game_speed = speed;
        }
    }

    /// Draws world and game UI into the picture.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let size = self.target.size;
        let vfs = &self.play.vfs;
        self.session
            .render(&gpu(device, queue), vfs, encoder, &self.target.view, size);
        let mut ctx = self.layer.context(vfs, screen_of(size));
        let texts = ctx.texts;
        let cmds = self.session.over_world_cmds(&mut ctx, texts);
        self.layer.draw(
            &mut self.renderer,
            device,
            queue,
            encoder,
            &self.target.view,
            size,
            &cmds,
        );
    }

    /// Report for the control channel: level, kind, slot, pause, speed, fog, steps, checksum, the players and the
    /// state of the match ([`opennml_client::game::sim_host::SimHost::section`]).
    pub fn report(&self) -> Value {
        let status = self.status();
        let Some(sim) = self.session.sim() else {
            return json!({"running": true, "level": self.play.level_path});
        };
        let players: Vec<Value> = (0..PLAYER_SLOTS)
            .filter(|&s| sim.state.players[s].control != Control::Empty)
            .map(|s| {
                let p = &sim.state.players[s];
                let [gold, wood, food, ..] = p.resources_fx.map(|v| v >> 12);
                json!({
                    "slot": s,
                    "name": status.slots.iter().find(|(slot, _)| usize::from(*slot) == s).map(|(_, n)| n),
                    "control": format!("{:?}", p.control),
                    "result": p.result,
                    "gold": gold,
                    "wood": wood,
                    "food": food,
                })
            })
            .collect();
        json!({
            "running": true,
            "level": self.play.level_path,
            "kind": self.play.kind,
            "slot": status.slot,
            "paused": status.paused,
            "speed": status.speed,
            "fog_off": status.fog_off,
            "steps": status.steps,
            "checksum": format!("{:016x}", status.checksum),
            "script": {
                "level": sim.state.script.level.is_some(),
                "dialog": sim.state.script.dialog.is_some(),
            },
            "players": players,
            "sim": sim.section(&self.session.selection.ids),
        })
    }

    /// Passes this frame's mouse and keys to the match: the mouse over the picture `rect` (points), the keys while no
    /// field of the surface takes them. `enabled` false (a dialog is open): nothing but releases.
    pub fn input(&mut self, ctx: &egui::Context, rect: egui::Rect, enabled: bool) {
        let ppp = ctx.pixels_per_point();
        let keys = enabled && !ctx.egui_wants_keyboard_input();
        let events = ctx.input(|i| i.events.clone());
        let mut out = Vec::new();
        for event in events {
            match event {
                egui::Event::PointerMoved(pos) => {
                    let over = enabled && rect.contains(pos) && on_picture(ctx, pos);
                    if over || !self.buttons.is_empty() {
                        let p = (pos - rect.min) * ppp;
                        out.push(InputEvent::CursorMoved {
                            x: f64::from(p.x),
                            y: f64::from(p.y),
                        });
                    } else if self.inside {
                        out.push(InputEvent::CursorLeft);
                    }
                    self.inside = over;
                }
                egui::Event::PointerGone => {
                    if self.inside {
                        out.push(InputEvent::CursorLeft);
                    }
                    self.inside = false;
                }
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    ..
                } => {
                    let Some(button) = mouse_button(button) else {
                        continue;
                    };
                    if pressed {
                        if !(enabled && rect.contains(pos) && on_picture(ctx, pos)) {
                            continue;
                        }
                        self.buttons.push(button);
                    } else if let Some(k) = self.buttons.iter().position(|&b| b == button) {
                        self.buttons.remove(k);
                    } else {
                        continue;
                    }
                    self.held.set_mouse(mouse_bit(button), pressed);
                    out.push(InputEvent::Button { button, pressed });
                }
                egui::Event::MouseWheel { delta, .. } if self.inside && delta.y != 0.0 => {
                    out.push(InputEvent::Wheel { up: delta.y > 0.0 });
                }
                egui::Event::Key {
                    key,
                    physical_key,
                    pressed,
                    repeat,
                    ..
                } => {
                    let code = key_code(physical_key.unwrap_or(key));
                    if pressed && !keys {
                        continue;
                    }
                    out.push(InputEvent::Key {
                        code,
                        pressed,
                        repeat,
                    });
                }
                _ => {}
            }
        }
        for event in out {
            self.send(&event);
        }
    }

    /// One input event to the match; a key press also takes the key path of the original (binding or hotkey of
    /// `keys.ini`), except the camera keys.
    fn send(&mut self, event: &InputEvent) {
        let now = self.clock_ms as u64;
        let screen = screen_of(self.target.size);
        let vfs = &self.play.vfs;
        self.session.input(event, screen, now, vfs, None);
        let InputEvent::Key { code, pressed, .. } = *event else {
            return;
        };
        if !pressed {
            self.held.release(code);
            return;
        }
        if self.held.press(code, vk_of_layout(code)).is_none() || camera_key(code) {
            return;
        }
        let session = &mut self.session;
        let Some(cmd) = session.hotkeys.resolve(
            &self.held.held(),
            &session.input_gate(),
            &session.key_context(),
            &session.key_map,
        ) else {
            return;
        };
        match cmd {
            HotkeyCommand::QuickSave | HotkeyCommand::QuickLoad => {
                log::debug!("Test play: {cmd:?} has no savegame in the editor");
            }
            cmd => {
                session.run_hotkey(&cmd, now, vfs, None);
            }
        }
    }
}

/// Is the picture (the background layer of the central panel) under `pos`, not a menu or window of the surface?
fn on_picture(ctx: &egui::Context, pos: egui::Pos2) -> bool {
    ctx.layer_id_at(pos)
        .is_none_or(|layer| layer.order == egui::Order::Background)
}

fn mouse_button(button: egui::PointerButton) -> Option<MouseButton> {
    match button {
        egui::PointerButton::Primary => Some(MouseButton::Left),
        egui::PointerButton::Secondary => Some(MouseButton::Right),
        egui::PointerButton::Middle => Some(MouseButton::Middle),
        _ => None,
    }
}

fn mouse_bit(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => MOUSE_LEFT,
        MouseButton::Right => MOUSE_RIGHT,
        MouseButton::Middle => MOUSE_MIDDLE,
    }
}

/// Keys of the game camera in the embedded match (arrows, zoom, tilt, turn): they move the camera and take no key
/// path of the original.
fn camera_key(code: KeyCode) -> bool {
    use KeyCode as K;
    matches!(
        code,
        K::ArrowUp
            | K::ArrowDown
            | K::ArrowLeft
            | K::ArrowRight
            | K::PageUp
            | K::PageDown
            | K::Home
            | K::End
            | K::Insert
            | K::Delete
    )
}

/// The client's key code of an egui key (the physical key where egui reports it); keys without one are
/// [`KeyCode::Other`].
pub fn key_code(key: egui::Key) -> KeyCode {
    use KeyCode as K;
    use egui::Key as E;
    match key {
        E::ArrowDown => K::ArrowDown,
        E::ArrowLeft => K::ArrowLeft,
        E::ArrowRight => K::ArrowRight,
        E::ArrowUp => K::ArrowUp,
        E::Escape => K::Escape,
        E::Tab => K::Tab,
        E::Backspace => K::Backspace,
        E::Enter => K::Enter,
        E::Space => K::Space,
        E::Insert => K::Insert,
        E::Delete => K::Delete,
        E::Home => K::Home,
        E::End => K::End,
        E::PageUp => K::PageUp,
        E::PageDown => K::PageDown,
        E::Comma => K::Comma,
        E::Backslash => K::Backslash,
        E::Slash => K::Slash,
        E::OpenBracket => K::BracketLeft,
        E::CloseBracket => K::BracketRight,
        E::Backtick => K::Backquote,
        E::Minus => K::Minus,
        E::Period => K::Period,
        E::Plus | E::Equals => K::Equal,
        E::Semicolon => K::Semicolon,
        E::Quote => K::Quote,
        E::Num0 => K::Digit0,
        E::Num1 => K::Digit1,
        E::Num2 => K::Digit2,
        E::Num3 => K::Digit3,
        E::Num4 => K::Digit4,
        E::Num5 => K::Digit5,
        E::Num6 => K::Digit6,
        E::Num7 => K::Digit7,
        E::Num8 => K::Digit8,
        E::Num9 => K::Digit9,
        E::A => K::KeyA,
        E::B => K::KeyB,
        E::C => K::KeyC,
        E::D => K::KeyD,
        E::E => K::KeyE,
        E::F => K::KeyF,
        E::G => K::KeyG,
        E::H => K::KeyH,
        E::I => K::KeyI,
        E::J => K::KeyJ,
        E::K => K::KeyK,
        E::L => K::KeyL,
        E::M => K::KeyM,
        E::N => K::KeyN,
        E::O => K::KeyO,
        E::P => K::KeyP,
        E::Q => K::KeyQ,
        E::R => K::KeyR,
        E::S => K::KeyS,
        E::T => K::KeyT,
        E::U => K::KeyU,
        E::V => K::KeyV,
        E::W => K::KeyW,
        E::X => K::KeyX,
        E::Y => K::KeyY,
        E::Z => K::KeyZ,
        E::F1 => K::F1,
        E::F2 => K::F2,
        E::F3 => K::F3,
        E::F4 => K::F4,
        E::F5 => K::F5,
        E::F6 => K::F6,
        E::F7 => K::F7,
        E::F8 => K::F8,
        E::F9 => K::F9,
        E::F10 => K::F10,
        E::F11 => K::F11,
        E::F12 => K::F12,
        E::ShiftLeft => K::ShiftLeft,
        E::ShiftRight => K::ShiftRight,
        E::ControlLeft => K::ControlLeft,
        E::ControlRight => K::ControlRight,
        E::AltLeft => K::AltLeft,
        E::AltRight => K::AltRight,
        E::SuperLeft => K::SuperLeft,
        E::SuperRight => K::SuperRight,
        E::IntlBackslash => K::IntlBackslash,
        _ => K::Other,
    }
}

/// Graphics of the host for a test play: the device, its queue and the egui layer the picture is registered with.
pub struct Host<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub egui: &'a mut EguiLayer,
}

/// View settings of the test play: the level as in the game (weather on), texts for an image `width` pixels wide.
pub fn view_options(width: u32) -> ViewOptions {
    ViewOptions {
        text_width: width,
        ..ViewOptions::default()
    }
}

/// Starts a test play of the open document with the player on `slot` in a picture of `size` pixels (until the
/// surface gives the picture its area). The status line tells why it did not start.
pub fn start(
    test: &mut Option<TestSession>,
    editor: &mut Editor,
    host: Host<'_>,
    slot: Option<u8>,
    size: (u32, u32),
) -> Result<(), String> {
    if test.is_some() {
        return Err("a test play is already running (editor_test_end ends it)".into());
    }
    let doc = editor.doc.as_ref().ok_or(crate::query::NO_LEVEL)?;
    match TestSession::start(
        host.device,
        host.queue,
        host.egui,
        &editor.vfs,
        doc,
        slot,
        size,
        &view_options(size.0),
    ) {
        Ok(session) => {
            editor.test = Some(session.status());
            editor.status = None;
            *test = Some(session);
            Ok(())
        }
        Err(error) => {
            let cause = format!("{error:#}");
            log::error!("Test play not started: {cause}");
            // Blocked by the check: its errors in the language of the editor, and the panel shows all findings.
            let shown = match error.downcast_ref::<TestPlayError>() {
                Some(TestPlayError::Blocked(errors)) => {
                    let shown = editor.blocked_cause(errors);
                    editor.run_check();
                    shown
                }
                _ => cause.clone(),
            };
            editor.status = Some(editor.texts.fill(crate::texts::TEST_NOT_STARTED, &[&shown]));
            Err(cause)
        }
    }
}

/// Carries out `action` of the panel on the running test play; [`TestAction::End`] ends it.
pub fn act(
    test: &mut Option<TestSession>,
    editor: &mut Editor,
    egui: &mut EguiLayer,
    action: TestAction,
) -> Result<(), String> {
    if action == TestAction::End {
        let session = test.take().ok_or(NOT_RUNNING)?;
        session.end(egui);
        editor.test = None;
        editor.test_area = None;
        return Ok(());
    }
    let session = test.as_mut().ok_or(NOT_RUNNING)?;
    session.apply(action)?;
    editor.test = Some(session.status());
    Ok(())
}

/// A frame of the running test play after the pass of the surface: the picture takes the area the surface gave it,
/// the match runs `dt_ms`, the surface gets the new status.
pub fn frame(test: &mut Option<TestSession>, editor: &mut Editor, host: Host<'_>, dt_ms: f32) {
    let Some(session) = test else {
        return;
    };
    if let Some((_, size)) = editor.test_area {
        session.resize(host.device, host.egui, size);
    }
    session.advance(host.device, host.queue, dt_ms);
    editor.test = Some(session.status());
}

/// Message for a test command without a running test play.
pub const NOT_RUNNING: &str = "no test play is running (editor_test_start starts one)";

/// The commands of the control channel for the test play (`editor_test_*`); `None` for every other command. While a
/// test play runs, commands that would change or replace the document are refused: the test play shows the working
/// state as it was at its start.
pub fn control(
    test: &mut Option<TestSession>,
    editor: &mut Editor,
    host: Host<'_>,
    size: (u32, u32),
    command: &opennml_control::Command,
) -> Option<Result<Value, String>> {
    use opennml_control::Command as C;
    let result = match *command {
        C::EditorTestStart { slot, paused } => {
            let again = Host {
                device: host.device,
                queue: host.queue,
                egui: &mut *host.egui,
            };
            start(test, editor, again, slot, size)
                .and_then(|()| match paused {
                    true => act(test, editor, host.egui, TestAction::SetPaused(true)),
                    false => Ok(()),
                })
                .map(|()| report(test))
        }
        C::EditorTestStep { steps } => match test.as_mut() {
            Some(session) => {
                session.step(host.device, host.queue, steps);
                editor.test = Some(session.status());
                Ok(report(test))
            }
            None => Err(NOT_RUNNING.into()),
        },
        C::EditorTestReport => Ok(report(test)),
        C::EditorTestSet {
            paused,
            speed,
            fog_off,
            slot,
        } => {
            let actions = [
                paused.map(TestAction::SetPaused),
                speed.map(TestAction::SetSpeed),
                fog_off.map(TestAction::SetFogOff),
                slot.map(TestAction::SetSlot),
            ];
            actions
                .into_iter()
                .flatten()
                .try_for_each(|action| act(test, editor, host.egui, action))
                .map(|()| report(test))
        }
        C::EditorTestEnd => {
            let steps = test.as_ref().map(|s| s.session.steps());
            act(test, editor, host.egui, TestAction::End).map(|()| {
                let doc = editor
                    .doc
                    .as_ref()
                    .map(|doc| crate::query::document_summary(editor, doc));
                json!({"running": false, "steps": steps, "document": doc})
            })
        }
        C::EditorOpen { .. }
        | C::EditorNewLevel { .. }
        | C::EditorCommand { .. }
        | C::EditorUndo
        | C::EditorRedo
            if test.is_some() =>
        {
            Err("a test play is running: end it first (editor_test_end)".into())
        }
        _ => return None,
    };
    Some(result)
}

/// Report of the running test play, or `{"running": false}`.
fn report(test: &Option<TestSession>) -> Value {
    test.as_ref()
        .map_or_else(|| json!({"running": false}), TestSession::report)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every egui key with a counterpart in the client gets it (letters, digits, function and modifier keys by
    /// position), the others are `Other`.
    #[test]
    fn egui_keys_map_to_the_client_key_codes() {
        assert_eq!(key_code(egui::Key::A), KeyCode::KeyA);
        assert_eq!(key_code(egui::Key::Num7), KeyCode::Digit7);
        assert_eq!(key_code(egui::Key::F12), KeyCode::F12);
        assert_eq!(key_code(egui::Key::ShiftLeft), KeyCode::ShiftLeft);
        assert_eq!(key_code(egui::Key::Equals), KeyCode::Equal);
        assert_eq!(key_code(egui::Key::F30), KeyCode::Other);
    }
}
