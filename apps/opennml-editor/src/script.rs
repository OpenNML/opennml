//! Scripted runs without a window (`--script`): the editor gets mouse and key input as egui events, frame by frame,
//! through the same pass as in the window ([`crate::view::surface`]), and saves pictures on request. For check runs
//! of the surface without touching the mouse and keyboard of the machine.
//!
//! One step per line, `#` starts a comment:
//! - `move X Y`: pointer to pixel `(X, Y)`, one frame;
//! - `press` / `release`: left mouse button at the pointer, one frame; `press right` / `release right`: the right
//!   mouse button;
//! - `hold ctrl|shift|none`: modifier keys held from now on, one frame;
//! - `key NAME`: a key (egui name, e.g. `R`, `Delete`, `Escape`, `Z`) pressed and released with the held modifiers,
//!   one frame;
//! - `text TEXT`: the rest of the line typed (into the text field with the focus), one frame;
//! - `frames N`: `N` frames without input;
//! - `close`: closing the window was requested (as by the close button of the window);
//! - `shot FILE`: picture of the editor into `FILE` (relative to the folder of the script);
//! - `state`: logs title, selection, hidden and objects of the document, the players, the level defaults, the status line,
//!   active owner and placing mode, editor mode, terrain tool, brush and the running stroke, the overlay walkability,
//!   and the findings of the last check.
//!
//! A frame lasts 25 ms.

use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use opennml_render::{BackendChoice, CAPTURE_FORMAT, headless_device, render_to_image};
use opennml_view::egui_layer::EguiLayer;

use crate::app::draw_view;
use crate::editor::{Action, Editor, Pending};
use crate::frame::{Passes, Stage, build_pane};
use crate::preview::ModelPreview;
use crate::test_play::TestSession;
use crate::view::{MapPane, view_options};

const FRAME_MS: f32 = 25.0;

/// Device, egui and clock of a scripted run.
struct Run {
    device: wgpu::Device,
    queue: wgpu::Queue,
    egui: EguiLayer,
    preview: ModelPreview,
    size: (u32, u32),
    /// egui time in seconds.
    time: f64,
    modifiers: egui::Modifiers,
    /// The running test play.
    test: Option<TestSession>,
}

impl Run {
    /// One frame with `events`: the passes of the surface and the rest of the frame as in the window
    /// ([`crate::frame`]). `true` if the editor quits.
    fn frame(
        &mut self,
        editor: &mut Editor,
        pane: &mut Option<MapPane>,
        events: Vec<egui::Event>,
    ) -> bool {
        let size = self.size;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(size.0 as f32, size.1 as f32),
            )),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        self.time += f64::from(FRAME_MS) / 1000.0;
        editor.performance.frames.record(FRAME_MS);
        let mut passes = Passes::default();
        let test = &mut self.test;
        self.egui.run_input(&self.device, &self.queue, input, |ui| {
            passes.pass(ui, editor, pane.as_mut(), test.as_mut(), size);
        });
        let mut stage = Stage {
            device: &self.device,
            queue: &self.queue,
            format: CAPTURE_FORMAT,
            ui_width: size.0,
            size,
            egui: &mut self.egui,
            pane,
            test: &mut self.test,
        };
        let quit = stage.step(editor, passes.actions, FRAME_MS);
        stage.animate(editor, Some(&mut self.preview), passes.input, FRAME_MS);
        quit
    }

    /// Picture of the editor into `file`.
    fn shot(&mut self, editor: &mut Editor, pane: &mut Option<MapPane>, file: &Path) -> Result<()> {
        // Two frames: egui lays out from the sizes of the previous pass.
        self.frame(editor, pane, Vec::new());
        self.frame(editor, pane, Vec::new());
        let (device, queue, size, vfs) = (&self.device, &self.queue, self.size, &editor.vfs);
        let (egui, preview, test) = (&mut self.egui, &mut self.preview, &mut self.test);
        let img = render_to_image(device, queue, size, CAPTURE_FORMAT, |encoder, view| {
            preview.render(device, queue, vfs, encoder);
            draw_view(device, queue, vfs, encoder, view, size, pane, test);
            egui.paint(device, queue, encoder, view, size);
        })?;
        img.save(file)
            .with_context(|| format!("writing {}", file.display()))
    }
}

/// Runs the script `path` on `editor` in a picture of `size` pixels.
pub fn run(
    editor: &mut Editor,
    backend: BackendChoice,
    size: (u32, u32),
    path: &Path,
) -> Result<()> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let folder = path.parent().unwrap_or(Path::new("."));
    let (device, queue, _) = headless_device(backend)?;
    let mut egui = EguiLayer::headless(&device, CAPTURE_FORMAT);
    let preview = ModelPreview::new(&device, &mut egui, &view_options(0).language_tag);
    let mut run = Run {
        device,
        queue,
        egui,
        preview,
        size,
        time: 0.0,
        modifiers: egui::Modifiers::NONE,
        test: None,
    };
    let mut pane = build_pane(&run.device, &run.queue, CAPTURE_FORMAT, size.0, editor)?;
    let mut pointer = egui::Pos2::ZERO;

    for (number, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some((&step, args)) = words.split_first() else {
            continue;
        };
        let at = || format!("{}:{}", path.display(), number + 1);
        let number_arg = |k: usize| -> Result<f32> {
            args.get(k)
                .and_then(|a| a.parse().ok())
                .ok_or_else(|| anyhow!("{}: number expected", at()))
        };
        let quit = match step {
            "move" => {
                pointer = egui::pos2(number_arg(0)?, number_arg(1)?);
                run.frame(editor, &mut pane, vec![egui::Event::PointerMoved(pointer)])
            }
            "press" | "release" => {
                let button = match args.first().copied() {
                    None | Some("left") => egui::PointerButton::Primary,
                    Some("right") => egui::PointerButton::Secondary,
                    Some(other) => bail!("{}: unknown button {other} (left, right)", at()),
                };
                let event = egui::Event::PointerButton {
                    pos: pointer,
                    button,
                    pressed: step == "press",
                    modifiers: run.modifiers,
                };
                run.frame(editor, &mut pane, vec![event])
            }
            "hold" => {
                run.modifiers = match args.first().copied() {
                    Some("ctrl") => egui::Modifiers::COMMAND,
                    Some("shift") => egui::Modifiers::SHIFT,
                    Some("none") => egui::Modifiers::NONE,
                    _ => bail!("{}: hold ctrl|shift|none", at()),
                };
                let event = egui::Event::ModifiersChanged(run.modifiers);
                run.frame(editor, &mut pane, vec![event])
            }
            "key" => {
                let name = args.first().copied().unwrap_or("");
                let key = egui::Key::from_name(name)
                    .ok_or_else(|| anyhow!("{}: unknown key {name}", at()))?;
                let modifiers = run.modifiers;
                let event = |pressed| egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers,
                };
                run.frame(editor, &mut pane, vec![event(true)])
                    || run.frame(editor, &mut pane, vec![event(false)])
            }
            "text" => {
                let typed = line.strip_prefix("text").unwrap_or("").trim_start();
                run.frame(
                    editor,
                    &mut pane,
                    vec![egui::Event::Text(typed.to_string())],
                )
            }
            "frames" => {
                let mut quit = false;
                for _ in 0..number_arg(0)? as usize {
                    quit = quit || run.frame(editor, &mut pane, Vec::new());
                }
                quit
            }
            "close" => {
                let quit = editor.request(Pending::Quit).contains(&Action::Quit);
                log::info!(
                    "{}: close -> {}",
                    at(),
                    if quit {
                        "quit"
                    } else {
                        "warning about unsaved changes"
                    }
                );
                quit || run.frame(editor, &mut pane, Vec::new())
            }
            "shot" => {
                let name = args
                    .first()
                    .ok_or_else(|| anyhow!("{}: file expected", at()))?;
                let file = folder.join(name);
                run.shot(editor, &mut pane, &file)?;
                log::info!("{}: picture {}", at(), file.display());
                false
            }
            "state" => {
                log_state(editor, &at());
                false
            }
            other => bail!("{}: unknown step {other}", at()),
        };
        if quit {
            log::info!("{}: the editor quits", at());
            return Ok(());
        }
    }
    Ok(())
}

/// Logs title, selection and the objects of the selection.
fn log_state(editor: &Editor, at: &str) {
    log::info!("{at}: title \"{}\"", editor.title());
    let Some(doc) = &editor.doc else {
        return;
    };
    log::info!(
        "{at}: {} objects, undo {:?}, redo {:?}",
        doc.objects().len(),
        doc.next_undo(),
        doc.next_redo()
    );
    log::info!("{at}: hidden in the map view {:?}", editor.hidden);
    for &id in &editor.selection {
        if let Some(object) = doc.object(id) {
            log::info!("{at}: selected {object:?}");
            for property in doc.object_properties(id).unwrap_or_default() {
                log::info!(
                    "{at}:   property {} \"{}\" value {:?} default {:?}",
                    property.guid,
                    property.label,
                    property.value,
                    property.default
                );
            }
        }
    }
    for p in doc.players() {
        log::info!(
            "{at}: slot {} \"{}\" {} type {}, {}, start {:?}",
            p.slot,
            p.name,
            p.nation,
            p.kind,
            crate::players::resources_text(&p.resources),
            p.start_position
        );
    }
    let defaults = doc.level_defaults();
    log::info!(
        "{at}: level defaults {}, season {:?}",
        crate::players::resources_text(&defaults.resources),
        defaults.season
    );
    log::info!(
        "{at}: status {:?}, camera target {:?}",
        editor.status,
        editor.camera_target
    );
    log::info!(
        "{at}: active owner {}, placing {:?}",
        editor.active_owner,
        editor.placing
    );
    log::info!(
        "{at}: mode {:?}, tool {:?}, brush {:?}, stroke {:?}",
        editor.mode,
        editor.terrain_tools.tool,
        editor.terrain_tools.brush,
        editor.stroke.as_ref().map(|s| (s.tool(), s.points().len()))
    );
    log::info!(
        "{at}: walkability overlay {}",
        if editor.walkability.shown {
            "on"
        } else {
            "off"
        }
    );
    if let Some((revision, findings)) = &editor.check.result {
        let current = if *revision == doc.revision() {
            "current"
        } else {
            "outdated"
        };
        log::info!("{at}: check ({current}): {} findings", findings.len());
        for finding in findings {
            log::info!(
                "{at}:   {:?} {:?} object {:?} slot {:?}: {}",
                finding.severity,
                finding.kind,
                finding.object.map(|id| id.0),
                finding.slot,
                finding.message(editor.texts.version)
            );
        }
    }
}
