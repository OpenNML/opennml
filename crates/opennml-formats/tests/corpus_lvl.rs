//! Reads every `.lvl` of the shipped data (both editions, as far as present) into the lossless file model and checks
//! that writing it unchanged gives the same bytes and that the run-time view derived from the model equals
//! `parse_level`.

use std::path::PathBuf;

use opennml_formats::lvl::{NewPlayer, parse_level, parse_lvl};
use opennml_formats::text::decode_cp1252;
use opennml_rda::testutil::corpus_game_dir;
use opennml_rda::{Vfs, normalize_path};

/// The installations to check: `NML_GAME_DIR` and, if set, `NML_GAME_DIR_SECOND`.
fn game_dirs() -> Vec<PathBuf> {
    let second = std::env::var_os("NML_GAME_DIR_SECOND")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir());
    corpus_game_dir().into_iter().chain(second).collect()
}

#[test]
fn every_lvl_round_trips_byte_for_byte() {
    let dirs = game_dirs();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let levels: Vec<String> = vfs
            .files()
            .map(|(_, e)| normalize_path(&e.path))
            .filter(|p| p.ends_with(".lvl"))
            .collect();
        assert_eq!(levels.len(), 55, "{}", dir.display());
        let (mut players, mut linetools, mut configs) = (0, 0, 0);
        let (mut objects, mut upgrades, mut patterns) = (0, 0, 0);
        for path in &levels {
            let bytes = vfs.read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
            let file = parse_lvl(&bytes).unwrap_or_else(|e| panic!("{path}: {e}"));
            assert!(
                file.to_bytes() == bytes,
                "{path}: round trip not byte-identical"
            );
            let runtime = file.runtime().unwrap_or_else(|e| panic!("{path}: {e}"));
            assert_eq!(
                runtime,
                parse_level(&decode_cp1252(&bytes)).unwrap(),
                "{path}: run-time view differs"
            );
            players += runtime.players.len();

            // An added player is a well-formed block, and removing it restores the file.
            let mut edited = file.clone();
            let new = NewPlayer {
                name: "New".into(),
                nation: "PAT".into(),
                kind: 1,
                slot: 7,
            };
            let index = edited.add_player(&new).unwrap();
            let reread = parse_level(&decode_cp1252(&edited.to_bytes())).unwrap();
            assert_eq!(reread.players.len(), runtime.players.len() + 1, "{path}");
            assert_eq!(reread.players[index].nation, "PAT", "{path}");
            edited.remove_player(index).unwrap();
            assert!(edited.to_bytes() == bytes, "{path}: add and remove");

            // The model covers the sections the run-time view skips.
            let mut sections = vec![file.neutral().unwrap()];
            configs += file.level_resources().unwrap().len();
            for player in file.players().unwrap() {
                configs += player.resources.len();
                linetools += usize::from(player.linetool.len() == 4);
                sections.push(player.config);
            }
            for s in sections {
                objects += s.objects.len();
                upgrades += s.upgrades.len();
                patterns += s.patterns.len();
                configs += [s.objects, s.upgrades, s.patterns]
                    .iter()
                    .flatten()
                    .map(|o| o.entries.len())
                    .sum::<usize>();
            }
        }
        // Counts over the shipped data (the same in both editions).
        assert_eq!(
            (players, linetools, objects, upgrades, patterns, configs),
            (243, 243, 37540, 23678, 0, 3475),
            "{}",
            dir.display()
        );
    }
}
