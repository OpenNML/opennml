//! Test play at the document seam: the working state goes into the memory layer of a copy of the VFS, under the path
//! of the level, and the chosen slot is the player's (synthetic installation, see `common`). The match itself is
//! started in `corpus_test_play.rs` (it needs the game data). The synthetic installation has no rule files, so the
//! check of the level would block every test play here: these tests prepare it without the check
//! (`Document::prepare_test_play`; the check that blocks it: `check.rs`).

mod common;

use opennml_document::{Command, Document, Origin, TestPlayError, TestPlayKind};
use opennml_formats::lvl::parse_lvl;

/// A level script that decides the match (action 13, victory): the level is a scenario.
const SCENARIO_ABL: &str = "{\r\n[BESCHREIBUNG=s]\r\n[AKTION=n13;0:Zahl]\r\n}\r\n";

fn edit_doc(vfs: &opennml_rda::Vfs) -> Document {
    Document::open(vfs, &Origin::Original(common::EDIT_LVL_PATH.into())).unwrap()
}

#[test]
fn the_test_play_reads_the_working_state_from_the_memory_layer() {
    let dir = tempfile::tempdir().unwrap();
    let vfs = common::install_edit(dir.path());
    let mut doc = edit_doc(&vfs);
    doc.execute(Command::move_objects([(
        opennml_document::ObjectId(0),
        200.0,
        200.0,
    )]))
    .unwrap();
    let before = doc.file_set();

    let play = doc.prepare_test_play(&vfs, None).unwrap();

    assert_eq!(play.level_path, common::EDIT_LVL_PATH);
    for file in &before {
        let path = format!("data/levels/edit/{}", file.name);
        assert_eq!(play.vfs.read(&path).unwrap(), file.bytes, "{path}");
    }
    // The VFS of the editor and the document stay as they were.
    let original_wld = vfs.read("data/levels/edit/edit.wld").unwrap();
    assert_eq!(original_wld, common::EDIT_WLD.as_bytes());
    assert_ne!(original_wld, before[1].bytes);
    assert_eq!(doc.file_set(), before);
    assert!(doc.is_modified());
    // Without a choice the player takes the first human slot; a level without a deciding script is a map.
    assert_eq!(play.slot, 0);
    assert_eq!(play.kind, TestPlayKind::Map);
}

#[test]
fn the_player_chooses_a_slot_of_the_level() {
    let dir = tempfile::tempdir().unwrap();
    let vfs = common::install_edit(dir.path());
    let doc = edit_doc(&vfs);
    assert_eq!(doc.prepare_test_play(&vfs, Some(1)).unwrap().slot, 1);
    assert_eq!(
        doc.prepare_test_play(&vfs, Some(5)).unwrap_err(),
        TestPlayError::NoPlayer(5)
    );
    // A map keeps its `.lvl` as it is: the lobby of the match makes the chosen slot human.
    let play = doc.prepare_test_play(&vfs, Some(1)).unwrap();
    assert_eq!(
        play.vfs.read(common::EDIT_LVL_PATH).unwrap(),
        common::EDIT_LVL.as_bytes()
    );
}

#[test]
fn a_scenario_plays_the_chosen_slot_as_human() {
    let dir = tempfile::tempdir().unwrap();
    let mut vfs = common::install_edit(dir.path());
    vfs.insert_memory_file(
        "data/levels/edit/edit.abl",
        SCENARIO_ABL.as_bytes().to_vec(),
    );
    let doc = edit_doc(&vfs);
    let before = doc.file_set();

    let play = doc.prepare_test_play(&vfs, Some(1)).unwrap();

    assert_eq!(play.kind, TestPlayKind::Scenario);
    assert_eq!(play.slot, 1);
    let lvl = parse_lvl(&play.vfs.read(common::EDIT_LVL_PATH).unwrap())
        .unwrap()
        .runtime()
        .unwrap();
    let kinds: Vec<(i32, u32)> = lvl.players.iter().map(|p| (p.color, p.kind)).collect();
    // Slot 1 (an AI opponent in the level) is the player's: human; the others keep their type.
    assert_eq!(kinds, [(0, 0), (1, 0)]);
    assert_eq!(doc.file_set(), before);
    assert!(!doc.is_modified());
}
