//! Test play on shipped levels: the match starts from the memory layer the way the game starts a match from a file
//! (level loader, rules, setup of the test play, match) and runs without input. Checks the first installation and,
//! if set, the second one (`NML_GAME_DIR_SECOND`).

use std::path::PathBuf;

use opennml_document::{Command, Document, Origin, Resource, TestPlay, TestPlayKind};
use opennml_rda::Vfs;
use opennml_rda::testutil::corpus_game_dir;
use opennml_sim::rules::Rules;
use opennml_sim::save::checksum;
use opennml_sim::script::ScriptTrace;
use opennml_sim::setup::new_match;
use opennml_sim::state::{Control, SimEvent, SimState};
use opennml_sim::tick::step;
use opennml_world::level::load_level;

const RIVER: &str = "data/levels/multiplayer/[2players]-tintebariver.lvl";
const MISSION: &str = "data/levels/kampagne1/kamp1-1/kamp1-1.lvl";
/// Steps of a test run (five game seconds).
const STEPS: usize = 100;

fn installations() -> Vec<PathBuf> {
    let second = std::env::var_os("NML_GAME_DIR_SECOND")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir());
    corpus_game_dir().into_iter().chain(second).collect()
}

/// The match of `play` as the game starts it from a file, `STEPS` steps without commands: the state, the checksum
/// after the last step and the script messages of all steps.
fn run(play: &TestPlay) -> (SimState, u64, Vec<ScriptTrace>) {
    let scene = load_level(&play.vfs, &play.level_path).unwrap();
    let rules = Rules::load(&play.vfs, &scene, "DEU").unwrap();
    let mut state = new_match(&rules, &play.setup(&rules)).unwrap();
    let mut traces = Vec::new();
    for _ in 0..STEPS {
        for event in step(&mut state, &rules, &[]) {
            if let SimEvent::Script(trace) = event {
                traces.push(trace);
            }
        }
    }
    let sum = checksum(&state);
    (state, sum, traces)
}

#[test]
fn a_test_play_starts_from_the_memory_layer_and_runs_deterministically() {
    for dir in installations() {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let mut doc = Document::open(&vfs, &Origin::Original(RIVER.into())).unwrap();
        let (_, unchanged, _) = run(&doc.test_play(&vfs, None).unwrap());
        let players = doc.players();
        doc.execute(Command::SetStartResource {
            slot: players[0].slot,
            resource: Resource::Gold,
            amount: 12_345,
        })
        .unwrap();
        let files = doc.file_set();
        // The second player of the level: the player does not take the first human slot.
        let slot = u8::try_from(players[1].slot).unwrap();
        let play = doc.test_play(&vfs, Some(slot)).unwrap();
        assert_eq!(play.kind, TestPlayKind::Map, "{}", dir.display());

        let (state, first, traces) = run(&play);
        let (_, second, _) = run(&doc.test_play(&vfs, Some(slot)).unwrap());

        assert_eq!(
            first,
            second,
            "{}: same checksum in two runs",
            dir.display()
        );
        assert_ne!(
            first,
            unchanged,
            "{}: the match plays the working state",
            dir.display()
        );
        assert_eq!(state.steps, STEPS as u64);
        assert_eq!(state.mode, 0);
        assert_eq!(state.players[usize::from(slot)].control, Control::Human);
        for p in doc.players() {
            let expected = match (p.slot, p.kind) {
                (s, _) if s == i32::from(slot) => Control::Human,
                (_, 1) => Control::Ai,
                _ => Control::Human,
            };
            assert_eq!(
                state.players[p.slot as usize].control, expected,
                "slot {}",
                p.slot
            );
        }
        assert!(traces.is_empty(), "a map plays without its level script");
        // Ending the test play leaves the working state as it was.
        assert_eq!(doc.file_set(), files);
        assert!(doc.is_modified());
    }
}

#[test]
fn a_campaign_mission_runs_its_level_script() {
    for dir in installations() {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let doc = Document::open(&vfs, &Origin::Original(MISSION.into())).unwrap();
        let files = doc.file_set();
        let play = doc.test_play(&vfs, None).unwrap();
        assert_eq!(play.kind, TestPlayKind::Scenario);

        let (state, _, traces) = run(&play);

        assert_eq!(state.mode, -1);
        assert!(state.script.level.is_some(), "the level container runs");
        assert!(
            traces
                .iter()
                .any(|t| matches!(t, ScriptTrace::Fired { container: 1, .. })),
            "{}: blocks of the level script fired: {traces:?}",
            dir.display()
        );
        assert_eq!(
            state.players[usize::from(play.slot)].control,
            Control::Human
        );
        assert_eq!(doc.file_set(), files);
    }
}
