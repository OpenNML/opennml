//! The check of the level at the seam of the document: one test per kind of finding, the test play it blocks and
//! the saving it does not block (synthetic installation: the edit level of `common` with type data). The synthetic
//! installation has no rule files, so the game cannot load any of its levels: every level here also has that error.
//! That the original levels have no errors, and the rejections of the rules and of the start of a match on real
//! game data, are checked in `corpus_check.rs`.

mod common;

use opennml_document::check::{Finding, FindingKind, Severity};
use opennml_document::{Command, Document, ObjectId, Origin, TestPlayError};
use opennml_rda::{GameVersion, Vfs};
use opennml_ui::own_texts;

/// The crate (10) has an entry in `property.ini`, the ship (12) has none.
const PROPERTY: &str = "[OBJECT]\r\nGUID 10\r\nNAME Kiste\r\n";
/// Level script that marks the crate `Kiste_A` (action 152, an object name as its parameter).
const ABL: &str = "{\r\n[BESCHREIBUNG=s]\r\n[AKTION=n152;Kiste_A:Objekt]\r\n}\r\n";
/// Level script that decides victory (action 13): the level is a scenario.
const SCENARIO_ABL: &str = "{\r\n[BESCHREIBUNG=s]\r\n[AKTION=n13;0:Zahl]\r\n}\r\n";

/// The edit level of `common` (Red on slot 0 with a start position, Blue on slot 1 without one) with `property.ini`
/// and, if given, `lvl` as its `.lvl` and `abl` as its level script.
fn open_with(lvl: Option<&str>, abl: Option<&str>) -> (tempfile::TempDir, Vfs, Document) {
    let dir = tempfile::tempdir().unwrap();
    let mut vfs = common::install_edit(dir.path());
    vfs.insert_memory_file("data/gifcon/property.ini", PROPERTY.as_bytes().to_vec());
    if let Some(lvl) = lvl {
        vfs.insert_memory_file(common::EDIT_LVL_PATH, lvl.as_bytes().to_vec());
    }
    if let Some(abl) = abl {
        vfs.insert_memory_file("data/levels/edit/edit.abl", abl.as_bytes().to_vec());
    }
    let doc = Document::open(&vfs, &Origin::Original(common::EDIT_LVL_PATH.into())).unwrap();
    (dir, vfs, doc)
}

fn open() -> (tempfile::TempDir, Vfs, Document) {
    open_with(None, None)
}

/// The findings of `kind`.
fn of_kind(findings: &[Finding], kind: FindingKind) -> Vec<Finding> {
    findings
        .iter()
        .filter(|f| f.kind == kind)
        .cloned()
        .collect()
}

/// `(object, slot)` of the findings of `kind`.
fn subjects(findings: &[Finding], kind: FindingKind) -> Vec<(Option<ObjectId>, Option<i32>)> {
    of_kind(findings, kind)
        .iter()
        .map(|f| (f.object, f.slot))
        .collect()
}

#[test]
fn a_slot_without_start_position_is_an_error() {
    // A map (without a level script or with one that decides neither victory nor defeat) and a scenario that use
    // start positions.
    for abl in [None, Some(ABL), Some(SCENARIO_ABL)] {
        let (_dir, vfs, mut doc) = open_with(None, abl);
        let findings = doc.check(&vfs);
        let missing = of_kind(&findings, FindingKind::NoStartPosition);
        assert_eq!(missing.len(), 1, "{abl:?}: {findings:#?}");
        assert_eq!(missing[0].severity, Severity::Error);
        assert_eq!(missing[0].slot, Some(1));
        assert_eq!(missing[0].object, None);
        assert_eq!(missing[0].args, ["1"]);

        doc.execute(Command::SetStartPosition {
            slot: 1,
            x: 300.0,
            z: 300.0,
        })
        .unwrap();
        assert!(subjects(&doc.check(&vfs), FindingKind::NoStartPosition).is_empty());
    }
}

#[test]
fn a_scenario_without_any_start_position_needs_none() {
    // Like the campaign missions: the players start with their placed objects and the level script.
    let (_dir, vfs, mut doc) = open_with(None, Some(SCENARIO_ABL));
    assert_eq!(
        subjects(&doc.check(&vfs), FindingKind::NoStartPosition),
        [(None, Some(1))],
        "one start position: every slot needs one"
    );
    doc.execute(Command::delete_objects([ObjectId(3)])).unwrap();
    assert!(subjects(&doc.check(&vfs), FindingKind::NoStartPosition).is_empty());
    assert!(subjects(&doc.check(&vfs), FindingKind::MapWithoutStartPositions).is_empty());
}

#[test]
fn a_level_that_plays_as_a_map_without_any_start_position_is_a_warning() {
    // Without a level script, or with one that decides neither victory nor defeat, the level plays as a map: the
    // players start at their start positions. Without any, they start only with their placed objects.
    for abl in [None, Some(ABL)] {
        let (_dir, vfs, mut doc) = open_with(None, abl);
        doc.execute(Command::delete_objects([ObjectId(3)])).unwrap();
        let findings = doc.check(&vfs);
        assert!(
            subjects(&findings, FindingKind::NoStartPosition).is_empty(),
            "{abl:?}"
        );
        let warning = of_kind(&findings, FindingKind::MapWithoutStartPositions);
        assert_eq!(warning.len(), 1, "{abl:?}");
        assert_eq!(warning[0].severity, Severity::Warning);
        assert_eq!((warning[0].object, warning[0].slot), (None, None));
    }
}

#[test]
fn a_slot_taken_twice_is_an_error() {
    // Blue on slot 0 as well: two players share the slot (only a file can do that, the commands refuse it).
    let lvl = common::EDIT_LVL.replace("PLAYER_COLOR 1", "PLAYER_COLOR 0");
    let (_dir, vfs, doc) = open_with(Some(&lvl), None);
    let findings = doc.check(&vfs);
    let taken = of_kind(&findings, FindingKind::DuplicateSlot);
    assert_eq!(taken.len(), 1, "one finding per slot: {findings:#?}");
    assert_eq!(taken[0].severity, Severity::Error);
    assert_eq!(taken[0].slot, Some(0));
    assert_eq!(taken[0].args, ["0", "2"]);
    // Slot 0 has its start position; no other slot has a player.
    assert!(subjects(&findings, FindingKind::NoStartPosition).is_empty());
}

#[test]
fn an_object_outside_the_map_is_a_warning() {
    let (_dir, vfs, mut doc) = open();
    assert!(subjects(&doc.check(&vfs), FindingKind::OutsideMap).is_empty());
    // The map is 4 x 4 tiles of 128: x and z from 0 (inclusive) to 512 (exclusive), as the game creates objects.
    doc.execute(Command::move_objects([
        (ObjectId(0), 512.0, 10.0),
        (ObjectId(1), 0.0, 0.0),
        (ObjectId(4), 100.0, -0.5),
    ]))
    .unwrap();
    let findings = doc.check(&vfs);
    assert_eq!(
        subjects(&findings, FindingKind::OutsideMap),
        [(Some(ObjectId(0)), None), (Some(ObjectId(4)), None)]
    );
    let outside = &of_kind(&findings, FindingKind::OutsideMap)[0];
    assert_eq!(outside.severity, Severity::Warning);
    assert_eq!(outside.args, ["0", "Kiste"]);
}

#[test]
fn a_type_without_entry_in_the_type_data_is_a_warning() {
    let (_dir, vfs, doc) = open();
    let findings = doc.check(&vfs);
    // Only the ship: the crates are in `property.ini`, the start position is no game object.
    assert_eq!(
        subjects(&findings, FindingKind::UnknownType),
        [(Some(ObjectId(2)), None)]
    );
    let unknown = &of_kind(&findings, FindingKind::UnknownType)[0];
    assert_eq!(unknown.severity, Severity::Warning);
    assert_eq!(unknown.args, ["2", "Schiff", "12"]);
}

#[test]
fn a_deleted_name_the_level_script_uses_is_a_warning() {
    let (_dir, vfs, mut doc) = open_with(None, Some(ABL));
    assert!(subjects(&doc.check(&vfs), FindingKind::DeletedScriptName).is_empty());
    // `kiste_b` is not used by the script: deleting it is no finding.
    doc.execute(Command::delete_objects([ObjectId(4)])).unwrap();
    assert!(subjects(&doc.check(&vfs), FindingKind::DeletedScriptName).is_empty());

    doc.execute(Command::delete_objects([ObjectId(0)])).unwrap();
    let findings = doc.check(&vfs);
    let deleted = of_kind(&findings, FindingKind::DeletedScriptName);
    assert_eq!(deleted.len(), 1, "{findings:#?}");
    assert_eq!(deleted[0].severity, Severity::Warning);
    assert_eq!(deleted[0].args, ["kiste_a"]);
    assert_eq!((deleted[0].object, deleted[0].slot), (None, None));

    doc.undo();
    assert!(subjects(&doc.check(&vfs), FindingKind::DeletedScriptName).is_empty());
}

#[test]
fn an_owner_on_a_slot_without_player_is_a_warning() {
    let (_dir, vfs, mut doc) = open();
    assert!(subjects(&doc.check(&vfs), FindingKind::OwnerWithoutPlayer).is_empty());
    doc.execute(Command::PlaceObject {
        guid: 10,
        x: 200.0,
        z: 200.0,
        rotation_y: 0.0,
        owner: 5,
    })
    .unwrap();
    let crate_id = doc.last_created().unwrap();
    // A start position of a slot without player: allowed by the command, a warning here (and no missing start
    // position: the slot has no player).
    doc.execute(Command::SetStartPosition {
        slot: 6,
        x: 300.0,
        z: 100.0,
    })
    .unwrap();
    let start = doc.last_created().unwrap();
    // Neutral (8) is no slot.
    doc.execute(Command::SetOwner {
        objects: vec![ObjectId(1)],
        owner: 8,
    })
    .unwrap();

    let findings = doc.check(&vfs);
    assert_eq!(
        subjects(&findings, FindingKind::OwnerWithoutPlayer),
        [(Some(crate_id), Some(5)), (Some(start), Some(6))]
    );
    let owner = &of_kind(&findings, FindingKind::OwnerWithoutPlayer)[0];
    assert_eq!(owner.severity, Severity::Warning);
    assert_eq!(
        owner.args,
        [crate_id.0.to_string(), "Kiste".into(), "5".into()]
    );
    assert_eq!(
        subjects(&findings, FindingKind::NoStartPosition),
        [(None, Some(1))]
    );
}

#[test]
fn a_level_the_rules_cannot_load_is_an_error() {
    // The synthetic installation has none of the rule files.
    let (_dir, vfs, doc) = open();
    let findings = doc.check(&vfs);
    let rejected = of_kind(&findings, FindingKind::LevelRejected);
    assert_eq!(rejected.len(), 1, "{findings:#?}");
    assert_eq!(rejected[0].severity, Severity::Error);
    assert_eq!((rejected[0].object, rejected[0].slot), (None, None));
    assert!(
        rejected[0].args[0].contains("dropdown.ini"),
        "the cause names the file: {:?}",
        rejected[0].args
    );
}

#[test]
fn errors_come_before_warnings() {
    let (_dir, vfs, doc) = open();
    let findings = doc.check(&vfs);
    let severities: Vec<Severity> = findings.iter().map(|f| f.severity).collect();
    let mut sorted = severities.clone();
    sorted.sort_by_key(|s| *s != Severity::Error);
    assert_eq!(severities, sorted);
    assert!(severities.contains(&Severity::Warning));
}

/// The fixed order of the kinds: every error before every warning, the warnings from the level as a whole down to
/// single objects, the objects under the water level last (on the original levels they are by far the most).
#[test]
fn the_kinds_list_errors_first_and_objects_under_the_water_level_last() {
    let severities: Vec<Severity> = FindingKind::ALL.iter().map(|k| k.severity()).collect();
    let errors = severities.iter().filter(|s| **s == Severity::Error).count();
    assert!(
        severities[..errors].iter().all(|s| *s == Severity::Error),
        "{:?}",
        FindingKind::ALL
    );
    assert_eq!(
        FindingKind::ALL[errors..],
        [
            FindingKind::MapWithoutStartPositions,
            FindingKind::OutsideMap,
            FindingKind::UnknownType,
            FindingKind::DeletedScriptName,
            FindingKind::OwnerWithoutPlayer,
            FindingKind::StartPositionUnderWater,
            FindingKind::StartPositionSteep,
            FindingKind::BuildingOnSteepTile,
            FindingKind::FarFromTerrain,
            FindingKind::ObjectUnderWater,
        ]
    );
}

/// In the groups of the panel, a finding about a player slot stands directly under its kind, a finding about an
/// object of a type the game does not create under its type.
#[test]
fn a_finding_about_a_slot_has_no_type_group() {
    let (_dir, vfs, doc) = open();
    let findings = doc.check(&vfs);
    let groups = doc.group_findings(&findings);
    let group = |kind| groups.iter().find(|g| g.kind == kind).unwrap();
    let missing = group(FindingKind::NoStartPosition);
    assert_eq!(missing.types, []);
    assert_eq!(findings[missing.findings[0]].slot, Some(1));
    let unknown = group(FindingKind::UnknownType);
    assert_eq!(unknown.findings, Vec::<usize>::new());
    let names: Vec<&str> = unknown.types.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Schiff"], "{findings:#?}");
}

#[test]
fn errors_block_the_test_play_but_not_saving() {
    let (_dir, vfs, mut doc) = open();
    let errors: Vec<Finding> = doc
        .check(&vfs)
        .into_iter()
        .filter(|f| f.severity == Severity::Error)
        .collect();
    assert!(!errors.is_empty());

    assert_eq!(
        doc.test_play(&vfs, None).unwrap_err(),
        TestPlayError::Blocked(errors.clone())
    );
    assert_eq!(
        doc.check_test_play(&vfs),
        Err(TestPlayError::Blocked(errors))
    );
    let message = doc.test_play(&vfs, None).unwrap_err().to_string();
    assert!(
        message.contains("Slot 1 has no start position."),
        "the reason names the errors: {message}"
    );

    doc.save_as(&vfs, "Unfinished").unwrap();
    assert!(!doc.is_modified());
}

#[test]
fn findings_serialize_for_agents() {
    let (_dir, vfs, doc) = open();
    let findings = doc.check(&vfs);
    let missing = &of_kind(&findings, FindingKind::NoStartPosition)[0];
    assert_eq!(
        serde_json::to_value(missing).unwrap(),
        serde_json::json!({
            "severity": "error",
            "kind": "no_start_position",
            "text_id": FindingKind::NoStartPosition.text_id(),
            "args": ["1"],
            "object": null,
            "slot": 1,
        })
    );
    let unknown = &of_kind(&findings, FindingKind::UnknownType)[0];
    assert_eq!(serde_json::to_value(unknown).unwrap()["object"], 2);
}

#[test]
fn every_kind_of_finding_has_its_text_in_english_and_german() {
    let (_dir, vfs, doc) = open();
    let missing = of_kind(&doc.check(&vfs), FindingKind::NoStartPosition).remove(0);
    assert_eq!(
        missing.message(GameVersion::English),
        "Slot 1 has no start position."
    );
    assert_eq!(
        missing.message(GameVersion::German),
        "Platz 1 hat keine Startposition."
    );
    assert_eq!(missing.to_string(), "Slot 1 has no start position.");
    // One placeholder per argument of the kind.
    let args = [1, 1, 0, 2, 1, 0, 2, 3, 1, 3, 2, 1, 2, 2, 3];
    for (kind, args) in FindingKind::ALL.into_iter().zip(args) {
        for version in [GameVersion::English, GameVersion::German] {
            let text = own_texts::text(kind.text_id(), version)
                .unwrap_or_else(|| panic!("{kind:?} {version:?}"));
            assert_eq!(text.matches("%s").count(), args, "{kind:?} {version:?}");
        }
    }
}
