//! A match hosted by a foreign program: the session starts without a window on a graphics device of the host, takes
//! input events with the client's own key codes (no `winit` types) and draws world and game UI into a texture of the
//! host. This is the path an embedding program (for example an editor with its own window toolkit) takes.
//! Skipped without the original installation (`NML_GAME_DIR`) or without a graphics card.

use opennml_client::game::options::ViewOptions;
use opennml_client::game_session::{GameSession, SessionGpu};
use opennml_client::keys::{InputEvent, KeyCode};
use opennml_client::ui_layer::{UiLayer, screen_of};
use opennml_rda::Vfs;
use opennml_rda::testutil::corpus_game_dir;
use opennml_render::{BackendChoice, CAPTURE_FORMAT, UiRenderer, headless_device, render_to_image};
use opennml_sim::setup::MatchSetup;

/// Small multiplayer map with two slots.
const TWO_PLAYERS: &str = "data/levels/multiplayer/[2players]-tintebariver.lvl";
/// Size of the host's texture.
const SIZE: (u32, u32) = (640, 480);
/// Frame time of the host.
const FRAME_MS: u64 = 16;

fn open() -> Option<(Vfs, wgpu::Device, wgpu::Queue)> {
    let Some(dir) = corpus_game_dir() else {
        eprintln!("Original installation not found - test skipped");
        return None;
    };
    let Ok((device, queue, _)) = headless_device(BackendChoice::Auto) else {
        eprintln!("no GPU, test skipped");
        return None;
    };
    Some((Vfs::open_game_dir(&dir).unwrap(), device, queue))
}

/// World, then the game UI over it ([`GameSession::over_world_cmds`]) into a texture of the host, read back.
fn draw(
    session: &mut GameSession,
    gpu: &SessionGpu,
    vfs: &Vfs,
    layer: &mut UiLayer,
    renderer: &mut UiRenderer,
) -> image::RgbaImage {
    render_to_image(gpu.device, gpu.queue, SIZE, gpu.format, |encoder, view| {
        session.render(gpu, vfs, encoder, view, SIZE);
        let mut ctx = layer.context(vfs, screen_of(SIZE));
        let texts = ctx.texts;
        let cmds = session.over_world_cmds(&mut ctx, texts);
        layer.draw(renderer, gpu.device, gpu.queue, encoder, view, SIZE, &cmds);
    })
    .unwrap()
}

#[test]
fn a_session_without_a_window_takes_input_and_draws_into_a_texture() {
    let Some((vfs, device, queue)) = open() else {
        return;
    };
    let gpu = SessionGpu {
        device: &device,
        queue: &queue,
        format: CAPTURE_FORMAT,
    };
    let mut session = GameSession::start(
        &gpu,
        &vfs,
        TWO_PLAYERS,
        &mut |rules| Ok(MatchSetup::default_for(rules)),
        10,
        &ViewOptions::default(),
        SIZE,
        &mut |_| {},
    )
    .unwrap();
    let mut layer = UiLayer::new(&vfs, "DEU", SIZE.0, None).unwrap();
    let mut renderer = UiRenderer::new(&device, CAPTURE_FORMAT);
    let screen = screen_of(SIZE);

    let mut now = 0;
    for _ in 0..5 {
        now += FRAME_MS;
        session.advance(&gpu, &vfs, now, true, None);
    }
    let before = draw(&mut session, &gpu, &vfs, &mut layer, &mut renderer);
    let first = before.get_pixel(0, 0);
    assert!(
        before.pixels().any(|p| p != first),
        "the texture shows the map, not one color"
    );
    let camera = session.camera();

    // The host passes its keys on in the client's own key codes: hold the arrow key, then release it.
    let key = |pressed| InputEvent::Key {
        code: KeyCode::ArrowUp,
        pressed,
        repeat: false,
    };
    session.input(&key(true), screen, now, &vfs, None);
    for _ in 0..30 {
        now += FRAME_MS;
        session.advance(&gpu, &vfs, now, true, None);
    }
    session.input(&key(false), screen, now, &vfs, None);
    assert_ne!(
        session.camera(),
        camera,
        "the held arrow key scrolls the camera"
    );
    // Released: the camera slows down and comes to a stop.
    let mut frame = |session: &mut GameSession| {
        now += FRAME_MS;
        session.advance(&gpu, &vfs, now, true, None);
        session.camera()
    };
    for _ in 0..200 {
        frame(&mut session);
    }
    let stopped = frame(&mut session);
    assert_eq!(frame(&mut session), stopped, "released: the camera stands");

    let after = draw(&mut session, &gpu, &vfs, &mut layer, &mut renderer);
    assert_ne!(before, after, "the texture follows the camera");
    assert!(session.steps() > 0, "the match runs");
}
