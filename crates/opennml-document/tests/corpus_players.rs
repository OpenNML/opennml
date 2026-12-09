//! Player commands on every shipped level: the rules read the changed `.lvl` (with the real `dropdown.ini` and
//! `default.dat`), the level loads, `[CONFIGDATA]` and `[UPGRADES]` of every player stay, and undo gives the original
//! bytes. Checks the first installation and, if set, the second one (`NML_GAME_DIR_SECOND`).

use std::path::PathBuf;

use opennml_document::{Command, Document, Origin, Resource, Season};
use opennml_formats::config::{
    ConfigSets, DEFAULT_DAT_PATH, DROPDOWN_PATH, Dropdowns, LevelSetup, parse_default_dat,
    parse_dropdowns, parse_level_setup,
};
use opennml_formats::lvl::{ConfigSections, parse_lvl};
use opennml_formats::text::decode_cp1252;
use opennml_rda::Vfs;
use opennml_rda::testutil::corpus_game_dir;
use opennml_world::level::level_paths;

fn installations() -> Vec<PathBuf> {
    let second = std::env::var_os("NML_GAME_DIR_SECOND")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir());
    corpus_game_dir().into_iter().chain(second).collect()
}

fn files(doc: &Document) -> Vec<(String, Vec<u8>)> {
    doc.file_set()
        .into_iter()
        .map(|f| (f.name, f.bytes))
        .collect()
}

/// `[CONFIGDATA]`, `[UPGRADES]` and `[PATTERNS]` of every player, by slot.
fn configurations(doc: &Document) -> Vec<(i32, ConfigSections)> {
    parse_lvl(&doc.file_set()[0].bytes)
        .unwrap()
        .players()
        .unwrap()
        .into_iter()
        .map(|p| (p.player.color, p.config))
        .collect()
}

struct Rules {
    dropdowns: Dropdowns,
    defaults: ConfigSets,
}

impl Rules {
    fn load(vfs: &Vfs) -> Self {
        let text = |path: &str| decode_cp1252(&vfs.read(path).unwrap());
        let dropdowns = parse_dropdowns(&text(DROPDOWN_PATH));
        let defaults = parse_default_dat(&text(DEFAULT_DAT_PATH), &dropdowns).unwrap();
        Self {
            dropdowns,
            defaults,
        }
    }

    fn setup(&self, doc: &Document, lvl: &str) -> LevelSetup {
        let text = decode_cp1252(&doc.file_set()[0].bytes);
        parse_level_setup(&text, &self.defaults, &self.dropdowns)
            .unwrap_or_else(|e| panic!("{lvl}: {e}"))
    }
}

#[test]
fn player_commands_on_every_level_reach_the_rules_and_undo_to_the_original_bytes() {
    let dirs = installations();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let rules = Rules::load(&vfs);
        let (mut levels, mut removed) = (0, 0);
        for lvl in level_paths(&vfs) {
            let mut doc = Document::open(&vfs, &Origin::Original(lvl.clone()))
                .unwrap_or_else(|e| panic!("{lvl}: {e:#}"));
            let original = files(&doc);
            let configs = configurations(&doc);
            let slots: Vec<i32> = doc.players().iter().map(|p| p.slot).collect();

            // Every field of every player, the level defaults, a start position per slot.
            let mut steps = 0;
            for &slot in &slots {
                let commands = [
                    Command::SetPlayer {
                        slot,
                        name: Some(format!("Edited {slot}")),
                        nation: Some("PAT".into()),
                        kind: Some(2),
                    },
                    Command::SetStartResource {
                        slot,
                        resource: Resource::Food,
                        amount: 1234,
                    },
                    Command::SetStartPosition {
                        slot,
                        x: 300.0,
                        z: 400.0,
                    },
                ];
                for command in commands {
                    doc.execute(command)
                        .unwrap_or_else(|e| panic!("{lvl}: {e}"));
                    steps += 1;
                }
            }
            for command in [
                Command::SetLevelResource {
                    resource: Resource::Gold,
                    amount: 777,
                },
                Command::SetSeason {
                    season: Season::WinterDay,
                },
            ] {
                doc.execute(command).unwrap();
                steps += 1;
            }
            let setup = rules.setup(&doc, &lvl);
            assert_eq!(setup.players.len(), slots.len(), "{lvl}");
            for player in &setup.players {
                assert_eq!(player.name, format!("Edited {}", player.slot), "{lvl}");
                assert_eq!((player.nation, player.kind), (5, 2), "{lvl}");
                let food = player.resources.iter().rev().find(|r| r.0 == 2);
                assert_eq!(food, Some(&(2, 1234)), "{lvl}");
            }
            assert_eq!(setup.level_resources[&2], Some(777), "{lvl}");
            assert_eq!(setup.level_resources[&40], Some(2), "{lvl}");
            assert_eq!(configurations(&doc), configs, "{lvl}");
            let scene = doc.scene(&vfs).unwrap_or_else(|e| panic!("{lvl}: {e:#}"));
            for &slot in &slots {
                let point = scene.start_points[&slot];
                assert_eq!((point.x, point.z), (300.0, 400.0), "{lvl}");
            }
            for _ in 0..steps {
                assert!(doc.undo());
            }
            assert_eq!(files(&doc), original, "{lvl}");

            // Removing a player takes its objects along; undo brings everything back.
            if slots.len() > 1 {
                let slot = slots[slots.len() - 1];
                doc.execute(Command::RemovePlayer { slot }).unwrap();
                assert_eq!(rules.setup(&doc, &lvl).players.len(), slots.len() - 1);
                assert!(doc.objects().iter().all(|o| o.owner != Some(slot)));
                let others: Vec<_> = configs
                    .iter()
                    .filter(|(s, _)| *s != slot)
                    .cloned()
                    .collect();
                assert_eq!(configurations(&doc), others, "{lvl}");
                assert!(doc.undo());
                assert_eq!(files(&doc), original, "{lvl}");
                removed += 1;
            }
            // A player on a free slot.
            if let Some(free) = opennml_document::owner::SLOTS
                .clone()
                .find(|s| !slots.contains(s))
            {
                doc.execute(Command::AddPlayer {
                    slot: free,
                    name: "Added".into(),
                    nation: "SID".into(),
                    kind: 1,
                })
                .unwrap();
                let setup = rules.setup(&doc, &lvl);
                let added = setup.players.last().unwrap();
                assert_eq!((added.slot as i32, added.nation, added.kind), (free, 3, 1));
                assert!(doc.undo());
                assert_eq!(files(&doc), original, "{lvl}");
            }
            levels += 1;
        }
        eprintln!(
            "{}: {levels} levels, {removed} with a player removed",
            dir.display()
        );
        assert!(levels > 50, "{}", dir.display());
    }
}
