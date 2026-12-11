//! Level editor for No Man's Land (preview): opens an original level or an own level from the user levels folder,
//! shows it with the game camera or the free camera and saves it as own level into the user levels folder. The
//! level itself is the editor document (`opennml_document`); this program is the surface around it.

mod app;
mod camera;
mod check_panel;
mod control;
mod details;
mod editor;
mod frame;
mod gizmo;
mod ground_texture;
mod hiding;
mod level_view;
mod new_level;
mod outliner;
mod outliner_menu;
mod performance;
mod placing;
mod players;
mod preview;
mod query;
mod script;
mod terrain;
mod test_panel;
mod test_play;
#[cfg(test)]
mod testkit;
mod texts;
mod tint;
mod view;
mod walkability;
mod water;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{Parser, ValueEnum};
use opennml_client::control as channel;
use opennml_client::settings::settings_path_for;
use opennml_client::window::WindowMode;
use opennml_control::parse_control_addr;
use opennml_document::Origin;
use opennml_rda::{
    GameVersion, Vfs, find_game_dir, read_remembered, remembered_file, user_levels_dir,
};
use opennml_render::{BackendChoice, CAPTURE_FORMAT, headless_device, render_to_image};
use opennml_view::camera::FrameInput;
use opennml_view::egui_layer::EguiLayer;
use winit::event_loop::{ControlFlow, EventLoop};

use crate::editor::{Editor, Pending};
use crate::texts::Texts;
use crate::view::{MapPane, clear, view_options};

#[derive(Parser)]
#[command(
    name = "opennml-editor",
    about = "Level editor for No Man's Land (preview)"
)]
struct Cli {
    /// Only this location as the original installation; without it, search as in docs/programs.md, section "Game
    /// directory"
    #[arg(long)]
    game_dir: Option<PathBuf>,
    /// Settings file of OpenNML (never in the installation); the own levels lie in the folder `levels` next to it.
    /// Without it NML_SETTINGS, otherwise %LOCALAPPDATA%\OpenNML\Engine.ini
    #[arg(long)]
    settings: Option<PathBuf>,
    /// windowed, borderless or exclusive
    #[arg(long, default_value = "windowed")]
    window_mode: WindowMode,
    /// Monitor index (0-based)
    #[arg(long)]
    monitor: Option<usize>,
    /// auto, vulkan or dx12
    #[arg(long, default_value = "auto")]
    backend: BackendChoice,
    /// Start without sound output (the editor plays no sound yet; accepted like in the other programs)
    #[arg(long)]
    mute: bool,
    /// Open this original level at start (game path of the .lvl, e.g. data/levels/multiplayer/[2players]-river.lvl)
    #[arg(long, conflicts_with = "own")]
    level: Option<String>,
    /// Open this own level from the user levels folder at start (base name)
    #[arg(long)]
    own: Option<String>,
    /// Language of the surface; without it the language of the installation
    #[arg(long)]
    language: Option<Language>,
    /// Render one frame of the editor without a window, save it as PNG and quit
    #[arg(long)]
    screenshot: Option<PathBuf>,
    /// Dialog shown in the screenshot
    #[arg(long, requires = "screenshot")]
    screenshot_dialog: Option<ShotDialog>,
    /// Run the steps of this script without a window (mouse, keys, pictures; see `script.rs`) and quit
    #[arg(long, conflicts_with = "screenshot")]
    script: Option<PathBuf>,
    /// Open the control channel on IP:PORT (loopback only; port 0 = choose a free one): open, query, edit, save
    /// and pictures for an agent, see docs/viewer-control.md, section "Editor"
    #[arg(long, value_parser = parse_control_addr, conflicts_with_all = ["screenshot", "script"])]
    control: Option<SocketAddr>,
    /// Size of the screenshot or the scripted run in pixels, WIDTHxHEIGHT
    #[arg(long, default_value = "1280x800", value_parser = parse_size)]
    size: (u32, u32),
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Language {
    De,
    En,
}

/// A dialog in the screenshot.
#[derive(Debug, Clone, Copy, ValueEnum)]
enum ShotDialog {
    /// "Open level"
    Open,
    /// "New level"
    NewLevel,
    /// "Save level as"
    SaveAs,
    /// The warning about unsaved changes when closing
    Unsaved,
}

fn parse_size(text: &str) -> Result<(u32, u32), String> {
    let (w, h) = text
        .split_once('x')
        .ok_or_else(|| format!("\"{text}\": expected WIDTHxHEIGHT"))?;
    let parse = |v: &str| {
        v.trim()
            .parse::<u32>()
            .ok()
            .filter(|&n| (1..=8192).contains(&n))
            .ok_or_else(|| format!("\"{text}\": sizes from 1 to 8192"))
    };
    Ok((parse(w)?, parse(h)?))
}

/// Renders the editor once without a window (`--screenshot`): the open document with the game camera at its start,
/// the surface, optionally a dialog.
fn screenshot(
    editor: &mut Editor,
    backend: BackendChoice,
    size: (u32, u32),
    dialog: Option<ShotDialog>,
    out: &Path,
) -> Result<()> {
    let (device, queue, _) = headless_device(backend)?;
    let format = CAPTURE_FORMAT;
    let mut pane = match &editor.doc {
        Some(doc) => Some(MapPane::build(
            &device,
            &queue,
            format,
            &editor.vfs,
            doc,
            editor.map_scene()?,
            &view_options(size.0),
        )?),
        None => None,
    };
    match dialog {
        Some(ShotDialog::Open) => editor.show_open_dialog(),
        Some(ShotDialog::NewLevel) => editor.show_new_level_dialog(),
        Some(ShotDialog::SaveAs) => editor.show_save_as(None),
        Some(ShotDialog::Unsaved) => editor.unsaved = Some(Pending::Quit),
        None => {}
    }
    // One second of effects at the start camera, in steps like the frames.
    if let Some(pane) = &mut pane {
        for _ in 0..40 {
            pane.advance(&editor.vfs, FrameInput::default(), size, 25.0);
        }
    }
    let mut egui = EguiLayer::headless(&device, format);
    let input = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(size.0 as f32, size.1 as f32),
        )),
        ..Default::default()
    };
    // Several passes: egui lays out windows and grids from the sizes of the previous pass.
    for _ in 0..3 {
        egui.run_input(&device, &queue, input(), |ui| {
            editor.ui(ui);
        });
    }
    let vfs = &editor.vfs;
    let img = render_to_image(&device, &queue, size, format, |encoder, view| {
        match &mut pane {
            Some(pane) => pane.render(&device, &queue, vfs, encoder, view, size),
            None => clear(encoder, view),
        }
        egui.paint(&device, &queue, encoder, view, size);
    })?;
    img.save(out)
        .with_context(|| format!("writing {}", out.display()))?;
    log::info!("Screenshot {} saved", out.display());
    Ok(())
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let cli = Cli::parse();
    let remembered = remembered_file(cli.settings.as_deref(), true);
    let game_dir = find_game_dir(
        cli.game_dir.as_deref(),
        remembered.as_deref().and_then(read_remembered),
    )?
    .path;
    // Same rule as the game: the settings file never lies in the installation, the own levels lie next to it.
    let settings = settings_path_for(cli.settings.as_deref(), &game_dir)?;
    let mut vfs = Vfs::open_game_dir(&game_dir)
        .with_context(|| format!("opening archives in {}", game_dir.display()))?;
    let levels = user_levels_dir(&settings);
    log::info!("Own levels: {}", levels.display());
    vfs.mount_user_levels(levels);

    let version = match cli.language {
        Some(Language::De) => GameVersion::German,
        Some(Language::En) => GameVersion::English,
        None => opennml_ui::own_texts::language(&vfs),
    };
    let language_tag = view_options(0).language_tag;
    let mut editor = Editor::new(vfs, Texts { version }, &language_tag).with_settings(settings);
    let origin = match (&cli.level, &cli.own) {
        (Some(path), _) => Some(Origin::Original(path.clone())),
        (None, Some(name)) => Some(Origin::Own(name.clone())),
        (None, None) => None,
    };
    match &origin {
        Some(origin) => {
            if editor.open(origin).is_err() {
                bail!("{}", editor.status.take().unwrap_or_default());
            }
        }
        None => editor.show_open_dialog(),
    }
    if let Some(path) = &cli.script {
        return script::run(&mut editor, cli.backend, cli.size, path);
    }
    if let Some(out) = &cli.screenshot {
        return screenshot(
            &mut editor,
            cli.backend,
            cli.size,
            cli.screenshot_dialog,
            out,
        );
    }
    if cli.mute {
        log::info!("Sound off (--mute)");
    }

    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    // As in the viewer: the port is bound before the event loop, the log line names it (the MCP server reads it). The
    // commands wait in a channel that the event loop empties; a command wakes the loop.
    let (control, commands) = match cli.control {
        Some(addr) => {
            let proxy = event_loop.create_proxy();
            let (sink, commands) = channel::channel(move || {
                let _ = proxy.send_event(());
            });
            let server = channel::start(addr, sink)
                .with_context(|| format!("opening control channel {addr}"))?;
            log::info!("Steuerkanal: {}", server.addr());
            (Some(server), Some(commands))
        }
        None => (None, None),
    };
    let mut app = app::App::new(
        editor,
        app::WindowOptions {
            mode: cli.window_mode,
            monitor: cli.monitor,
            backend: cli.backend,
        },
    )
    .with_control(commands);
    event_loop.run_app(&mut app)?;
    // The editor ended on a command (`quit`, `editor_close`): let its response go out before the process ends.
    if let Some(server) = &control
        && app.quit_requested()
    {
        server.wait_written(app.answered(), Duration::from_secs(2));
    }
    app.into_result()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_of_the_check_runs_parse() {
        let cli = Cli::try_parse_from([
            "opennml-editor",
            "--mute",
            "--window-mode",
            "windowed",
            "--settings",
            "settings/Engine.ini",
            "--level",
            "data/levels/multiplayer/x.lvl",
        ])
        .unwrap();
        assert!(cli.mute);
        assert_eq!(cli.window_mode, WindowMode::Windowed);
        assert_eq!(cli.settings, Some(PathBuf::from("settings/Engine.ini")));
        assert!(Cli::try_parse_from(["opennml-editor", "--level", "a", "--own", "b"]).is_err());
        assert!(Cli::try_parse_from(["opennml-editor", "--screenshot-dialog", "open"]).is_err());
        let scripted = Cli::try_parse_from([
            "opennml-editor",
            "--script",
            "run.txt",
            "--size",
            "1600x1000",
        ])
        .unwrap();
        assert_eq!(scripted.script, Some(PathBuf::from("run.txt")));
        assert_eq!(scripted.size, (1600, 1000));
        assert!(
            Cli::try_parse_from(["opennml-editor", "--script", "a", "--screenshot", "b"]).is_err()
        );
        assert_eq!(parse_size("640x480"), Ok((640, 480)));
        assert!(parse_size("0x480").is_err());
        assert!(parse_size("640").is_err());
    }
}
