//! A new empty level on the installation: its file set goes through the level loader, the rules and the start of a
//! match as a test play starts it; the check names what it lacks. Checks the first installation and, if set, the
//! second one (`NML_GAME_DIR_SECOND`).

use std::path::PathBuf;

use opennml_document::new_level::{EmptyLevel, NewLevel};
use opennml_document::{Command, Document, FindingKind, Origin, Severity, TestPlayKind};
use opennml_rda::Vfs;
use opennml_rda::testutil::corpus_game_dir;
use opennml_sim::rules::Rules;
use opennml_sim::setup::new_match;
use opennml_sim::state::Control;
use opennml_sim::tick::step;
use opennml_world::level::load_level;

const BATTLEBEACH: &str = "data/levels/multiplayer/[2players]-battlebeach.lvl";
/// Steps of the test run (five game seconds).
const STEPS: usize = 100;

fn installations() -> Vec<PathBuf> {
    let second = std::env::var_os("NML_GAME_DIR_SECOND")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir());
    corpus_game_dir().into_iter().chain(second).collect()
}

#[test]
fn a_new_empty_level_plays_once_it_has_players() {
    let dirs = installations();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        // The ground texture of a corner of a shipped map.
        let original = Document::open(&vfs, &Origin::Original(BATTLEBEACH.into())).unwrap();
        let base_texture = original.terrain().tile(0, 0).unwrap();
        for size in [64, 128, 256] {
            let level = NewLevel::Empty(EmptyLevel {
                size,
                base_texture,
                height: 100.0,
                water_level: -10.0,
            });
            let mut doc = Document::new_level(&vfs, &level).unwrap();
            assert_eq!(doc.origin(), &Origin::New);

            // Without players the check names that, and only that.
            let findings = doc.check(&vfs);
            let kinds: Vec<(FindingKind, Severity)> =
                findings.iter().map(|f| (f.kind, f.severity)).collect();
            assert_eq!(
                kinds,
                [(FindingKind::NoPlayers, Severity::Error)],
                "{}: {size}",
                dir.display()
            );

            let middle = (size * 64) as f32;
            for (slot, kind, x) in [(0, 0, middle - 1000.0), (1, 1, middle + 1000.0)] {
                doc.execute(Command::AddPlayer {
                    slot,
                    name: format!("Player {}", slot + 1),
                    nation: "SPA".into(),
                    kind,
                })
                .unwrap();
                doc.execute(Command::SetStartPosition { slot, x, z: middle })
                    .unwrap();
            }
            assert!(
                doc.check(&vfs)
                    .iter()
                    .all(|f| f.severity == Severity::Warning),
                "{}: {size}: {:?}",
                dir.display(),
                doc.check(&vfs)
            );

            let play = doc.test_play(&vfs, None).unwrap();
            assert_eq!(play.kind, TestPlayKind::Map);
            let scene = load_level(&play.vfs, &play.level_path).unwrap();
            assert_eq!(scene.world.terrain.dim_x, size);
            assert_eq!(scene.terrain.tile(3, 5), Some(base_texture));
            assert_eq!(scene.terrain.height_at(middle, middle), 100.0);
            let rules = Rules::load(&play.vfs, &scene, "DEU").unwrap();
            let mut state = new_match(&rules, &play.setup(&rules)).unwrap();
            for _ in 0..STEPS {
                step(&mut state, &rules, &[]);
            }
            assert_eq!(state.steps, STEPS as u64);
            assert_eq!(state.players[0].control, Control::Human);
            assert_eq!(state.players[1].control, Control::Ai);
        }
    }
}
