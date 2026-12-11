//! The check of the level on the shipped levels: no original level has errors (the game loads every one and starts a
//! match on it), and errors that only real game data can show - the start of a match rejecting a level script, a map
//! losing a start position - block the test play. Checks the first installation and, if set, the second one
//! (`NML_GAME_DIR_SECOND`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use opennml_document::{Command, Document, Finding, FindingKind, Origin, Severity, TestPlayError};
use opennml_rda::testutil::{corpus_game_dir, game_version};
use opennml_rda::{GameVersion, Vfs};
use opennml_world::level::level_paths;

const RIVER: &str = "data/levels/multiplayer/[2players]-tintebariver.lvl";
const MISSION: &str = "data/levels/kampagne1/kamp1-1/kamp1-1.lvl";
const TUTORIAL: &str = "data/levels/tutorial0-1/kamp0-1.lvl";

fn installations() -> Vec<PathBuf> {
    let second = std::env::var_os("NML_GAME_DIR_SECOND")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir());
    corpus_game_dir().into_iter().chain(second).collect()
}

fn errors(findings: &[Finding]) -> Vec<&Finding> {
    findings
        .iter()
        .filter(|f| f.severity == Severity::Error)
        .collect()
}

#[test]
fn no_original_level_has_errors() {
    for dir in installations() {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let mut levels = 0;
        let mut unknown_types = BTreeSet::new();
        let mut unknown_objects = 0;
        let mut maps_without_start_positions = Vec::new();
        // Warnings about the terrain: per kind the number of findings and of levels with one.
        let mut terrain: BTreeMap<String, (usize, BTreeSet<String>)> = BTreeMap::new();
        for lvl in level_paths(&vfs) {
            let doc = Document::open(&vfs, &Origin::Original(lvl.clone())).unwrap();
            let findings = doc.check(&vfs);
            assert!(errors(&findings).is_empty(), "{lvl}: {findings:#?}");
            // The only warnings: objects of the project types 0 (barrel) and 1 (rock), which have no entry in
            // `property.ini` - the game leaves them out; levels that would play as a map (their level script
            // decides neither victory nor defeat) without any start position; and terrain that gets objects into
            // trouble (counted below).
            for finding in &findings {
                match finding.kind {
                    FindingKind::UnknownType => {
                        unknown_types.insert(finding.args[2].clone());
                        unknown_objects += 1;
                    }
                    FindingKind::MapWithoutStartPositions => {
                        maps_without_start_positions.push(lvl.clone());
                    }
                    FindingKind::ObjectUnderWater
                    | FindingKind::BuildingOnSteepTile
                    | FindingKind::FarFromTerrain
                    | FindingKind::StartPositionUnderWater
                    | FindingKind::StartPositionSteep => {
                        let entry = terrain.entry(format!("{:?}", finding.kind)).or_default();
                        entry.0 += 1;
                        entry.1.insert(lvl.clone());
                    }
                    _ => panic!("{lvl}: {finding:?}"),
                }
            }
            levels += 1;
        }
        assert_eq!(levels, 55, "{}", dir.display());
        // The two menu levels and the debug level of the third campaign.
        assert_eq!(
            maps_without_start_positions,
            [
                "data/levels/kampagne3/kamp3-4/oxdebug.lvl",
                "data/levels/men\u{fc}level/men\u{fc}.lvl",
                "data/levels/men\u{fc}level/men\u{fc}2.lvl",
            ],
            "{}",
            dir.display()
        );
        assert_eq!(
            unknown_types,
            BTreeSet::from(["0".to_string(), "1".to_string()]),
            "{}",
            dir.display()
        );
        assert_eq!(
            unknown_objects,
            67,
            "{}: 20 barrels, 47 rocks",
            dir.display()
        );
        let terrain: BTreeMap<&str, (usize, usize)> = terrain
            .iter()
            .map(|(kind, (count, levels))| (kind.as_str(), (*count, levels.len())))
            .collect();
        eprintln!(
            "{}: terrain warnings (findings, levels): {terrain:?}",
            dir.display()
        );
        match game_version(&vfs).unwrap() {
            // No start position under the water level or on a steep tile, no object more than 1000 units away
            // from the terrain. Under the water level: 413 trees (mostly on shores, less than 56.25 deep), 9 units
            // and animals (cannons, an infantryman, pumas, horses) and 5 buildings (the canoe places of the Pri,
            // whose project type lacks `OBJ_ONWATER` unlike the Wid's, the landing stages of the menu levels, a
            // palisade). Buildings on steep tiles: 22 walls and towers of the first tutorial, 6 in four missions.
            GameVersion::German => assert_eq!(
                terrain,
                BTreeMap::from([
                    ("BuildingOnSteepTile", (28, 5)),
                    ("ObjectUnderWater", (427, 24))
                ]),
                "{}",
                dir.display()
            ),
            // Not measured: only the German installation was available.
            GameVersion::English => {}
        }
    }
}

#[test]
fn a_level_script_the_match_rejects_blocks_the_test_play() {
    for dir in installations() {
        let mut vfs = Vfs::open_game_dir(&dir).unwrap();
        // Victory (13), then "halt AI" of slot 9 (beyond the slots): the rules load the level, the start of the
        // match with the level script rejects it.
        vfs.insert_memory_file(
            "data/levels/kampagne1/kamp1-1/kamp1-1.abl",
            b"{\r\n[BESCHREIBUNG=s]\r\n[AKTION=n13;0:Zahl]\r\n[AKTION=n37;9:Spieler]\r\n}\r\n"
                .to_vec(),
        );
        let doc = Document::open(&vfs, &Origin::Original(MISSION.into())).unwrap();
        let findings = doc.check(&vfs);
        let errors = errors(&findings);
        assert_eq!(errors.len(), 1, "{}: {findings:#?}", dir.display());
        assert_eq!(errors[0].kind, FindingKind::MatchRejected);
        assert!(
            errors[0].args[0].contains("kamp1-1.abl"),
            "the cause names the script: {:?}",
            errors[0].args
        );
        assert!(matches!(
            doc.test_play(&vfs, None),
            Err(TestPlayError::Blocked(blocking)) if blocking.len() == 1
        ));
    }
}

#[test]
fn a_map_slot_without_start_position_blocks_the_test_play_until_it_has_one() {
    for dir in installations() {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let mut doc = Document::open(&vfs, &Origin::Original(RIVER.into())).unwrap();
        let slot = doc.players()[1].slot;
        let start = doc
            .objects()
            .into_iter()
            .rev()
            .find(|o| o.guid == 4200 && o.owner == Some(slot))
            .unwrap();
        doc.execute(Command::delete_objects([start.id])).unwrap();

        let findings = doc.check(&vfs);
        let found = errors(&findings);
        assert_eq!(found.len(), 1, "{}: {findings:#?}", dir.display());
        assert_eq!(found[0].kind, FindingKind::NoStartPosition);
        assert_eq!(found[0].slot, Some(slot));
        let blocked = doc.test_play(&vfs, None).unwrap_err();
        assert!(matches!(blocked, TestPlayError::Blocked(_)));

        let [x, _, z] = start.position;
        doc.execute(Command::SetStartPosition { slot, x, z })
            .unwrap();
        assert!(errors(&doc.check(&vfs)).is_empty());
        assert!(doc.test_play(&vfs, None).is_ok());
    }
}

/// On the first tutorial (unchanged) every building on a steep tile comes before every tree under the water level,
/// although the trees come first in the file. In the panel: one group per kind, under it one group per object type,
/// sorted by base module (the buildings) and type name (the trees).
#[test]
fn on_the_first_tutorial_the_buildings_on_steep_tiles_come_before_the_trees_under_the_water_level()
{
    for dir in installations() {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let doc = Document::open(&vfs, &Origin::Original(TUTORIAL.into())).unwrap();
        let findings = doc.check(&vfs);
        let last_steep = findings
            .iter()
            .rposition(|f| f.kind == FindingKind::BuildingOnSteepTile)
            .unwrap();
        let first_under = findings
            .iter()
            .position(|f| f.kind == FindingKind::ObjectUnderWater)
            .unwrap();
        assert!(last_steep < first_under, "{}", dir.display());

        let groups = doc.group_findings(&findings);
        let outline: Vec<_> = groups
            .iter()
            .map(|g| {
                assert!(g.findings.is_empty(), "{g:?}");
                let types = g.types.iter().map(|t| (t.name.as_str(), t.findings.len()));
                (g.kind, g.count(), types.collect::<Vec<_>>())
            })
            .collect();
        match game_version(&vfs).unwrap() {
            GameVersion::German => assert_eq!(
                outline,
                [
                    (
                        FindingKind::BuildingOnSteepTile,
                        22,
                        vec![("Palisade (Wid)", 19), ("Turm (Spa)", 1), ("Turm (Wid)", 2)]
                    ),
                    (
                        FindingKind::ObjectUnderWater,
                        65,
                        vec![
                            ("Abgestorber_Baum_01", 1),
                            ("Laubbaum_So_groß_01", 9),
                            ("Laubbaum_So_groß_02", 3),
                            ("Laubbaum_So_groß_03", 16),
                            ("Laubbaum_So_klein_01", 5),
                            ("Laubbaum_So_klein_02", 18),
                            ("Laubbaum_So_klein_03", 13),
                        ]
                    ),
                ],
                "{}",
                dir.display()
            ),
            // Not measured: only the German installation was available.
            GameVersion::English => {}
        }
    }
}
