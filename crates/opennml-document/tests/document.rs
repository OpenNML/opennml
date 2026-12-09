//! Editor document at its seam: open, file set, save (synthetic installation, see `common`).

mod common;

use opennml_document::name::{MAX_NAME_LEN, NameError};
use opennml_document::user_levels::own_levels;
use opennml_document::{Document, Origin, SaveError};

/// File set as (name, bytes) pairs.
fn files(doc: &Document) -> Vec<(String, Vec<u8>)> {
    doc.file_set()
        .into_iter()
        .map(|f| (f.name, f.bytes))
        .collect()
}

#[test]
fn an_original_level_yields_its_files_byte_identical() {
    let dir = tempfile::tempdir().unwrap();
    let vfs = common::install(dir.path(), &[]);
    let doc = Document::open(&vfs, &Origin::Original(common::LVL_PATH.into())).unwrap();
    let expected: Vec<(String, Vec<u8>)> = common::level_files()
        .into_iter()
        .map(|(name, bytes)| (name.to_string(), bytes))
        .collect();
    // Level script and the dialog it starts (once, the missing one skipped); `fremd.abl` is not part of the level.
    assert_eq!(files(&doc), expected);
    assert_eq!(doc.base_name(), "test");
    assert!(!doc.is_modified());
}

#[test]
fn players_are_listed_in_file_order() {
    let dir = tempfile::tempdir().unwrap();
    let vfs = common::install(dir.path(), &[]);
    let doc = Document::open(&vfs, &Origin::Original(common::LVL_PATH.into())).unwrap();
    let players = doc.players();
    let rows: Vec<(i32, &str, &str, u32)> = players
        .iter()
        .map(|p| (p.slot, p.name.as_str(), p.nation.as_str(), p.kind))
        .collect();
    assert_eq!(rows, [(0, "29081 RED", "SPA", 0), (7, "Dummy", "PAT", 2)]);
}

#[test]
fn the_scene_loads_the_file_set_with_the_level_loader() {
    let dir = tempfile::tempdir().unwrap();
    let vfs = common::install(dir.path(), &[]);
    let mut doc = Document::open(&vfs, &Origin::Original(common::LVL_PATH.into())).unwrap();
    let scene = doc.scene(&vfs).unwrap();
    assert_eq!(scene.lvl_path, common::LVL_PATH);
    assert_eq!(scene.level.players.len(), 2);
    assert_eq!(scene.start_points[&0].x, 100.0);
    assert_eq!((scene.terrain.verts_x, scene.terrain.verts_z), (3, 3));

    // After saving, the document loads from the path of the own level.
    doc.save_as(&vfs, "Own").unwrap();
    assert_eq!(doc.scene(&vfs).unwrap().lvl_path, "userlevels:/own/own.lvl");
}

#[test]
fn an_original_level_is_saved_only_under_a_new_name() {
    let dir = tempfile::tempdir().unwrap();
    let vfs = common::install(dir.path(), &[]);
    let mut doc = Document::open(&vfs, &Origin::Original(common::LVL_PATH.into())).unwrap();
    assert_eq!(doc.save(&vfs), Err(SaveError::NameRequired));
    assert!(!dir.path().join("user").exists(), "nothing written");
}

#[test]
fn a_saved_level_opens_again_as_own_level() {
    let dir = tempfile::tempdir().unwrap();
    let vfs = common::install(dir.path(), &[]);
    let mut doc = Document::open(&vfs, &Origin::Original(common::LVL_PATH.into())).unwrap();
    let folder = doc.save_as(&vfs, "My_Level-2").unwrap();
    assert_eq!(folder, dir.path().join("user/levels/My_Level-2"));
    assert_eq!(doc.origin(), &Origin::Own("My_Level-2".into()));
    assert_eq!(doc.base_name(), "My_Level-2");

    // On disk: the files of the level under the new base name, dialog scripts under their own names.
    let mut on_disk: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    on_disk.sort();
    let names = [
        "My_Level-2.abl",
        "My_Level-2.hlm",
        "My_Level-2.ldg",
        "My_Level-2.lvl",
        "My_Level-2.tlm",
        "My_Level-2.wld",
        "gut.abl",
    ];
    assert_eq!(on_disk, names);

    // Reopened through the user levels folder: the same bytes as the original level.
    let reopened = Document::open(&vfs, &Origin::Own("My_Level-2".into())).unwrap();
    let renamed: Vec<(String, Vec<u8>)> = common::level_files()
        .into_iter()
        .map(|(name, bytes)| (name.replace("test.", "My_Level-2."), bytes))
        .collect();
    assert_eq!(files(&reopened), renamed);

    // An own level is saved again under its name.
    let mut reopened = reopened;
    assert_eq!(reopened.save(&vfs), Ok(folder.clone()));
    assert_eq!(files(&reopened), renamed);
}

#[test]
fn invalid_and_taken_names_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let vfs = common::install(dir.path(), &[]);
    let mut doc = Document::open(&vfs, &Origin::Original(common::LVL_PATH.into())).unwrap();
    doc.save_as(&vfs, "Taken").unwrap();
    let mut doc = Document::open(&vfs, &Origin::Original(common::LVL_PATH.into())).unwrap();
    let long = "a".repeat(MAX_NAME_LEN + 1);
    let cases: &[(&str, NameError)] = &[
        ("", NameError::Empty),
        ("a b", NameError::InvalidCharacter(' ')),
        ("Kühe", NameError::InvalidCharacter('ü')),
        ("a.b", NameError::InvalidCharacter('.')),
        ("../x", NameError::InvalidCharacter('.')),
        (&long, NameError::TooLong),
        ("CON", NameError::Reserved),
        ("lpt1", NameError::Reserved),
        ("taken", NameError::Taken),
        ("TEST", NameError::ShadowsOriginal),
        ("Gut", NameError::ClashesWithDialog),
    ];
    for (name, error) in cases {
        assert_eq!(doc.check_name(&vfs, name), Err(error.clone()), "{name:?}");
        assert_eq!(
            doc.save_as(&vfs, name),
            Err(SaveError::Name(error.clone())),
            "{name:?}"
        );
    }
    let mut levels = std::fs::read_dir(dir.path().join("user/levels"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap());
    assert_eq!(levels.next().as_deref(), Some("Taken"));
    assert_eq!(levels.next(), None, "nothing else written");
    assert_eq!(doc.check_name(&vfs, &"a".repeat(MAX_NAME_LEN)), Ok(()));

    // Its own name is not taken for an own level.
    let mut own = Document::open(&vfs, &Origin::Own("Taken".into())).unwrap();
    assert_eq!(own.check_name(&vfs, "TAKEN"), Ok(()));
    assert!(own.save_as(&vfs, "Taken").is_ok());
}

#[test]
fn saving_needs_a_user_levels_folder() {
    let dir = tempfile::tempdir().unwrap();
    common::install(dir.path(), &[]);
    // The same installation without the mounted folder.
    let vfs = opennml_rda::Vfs::open_game_dir(dir.path().join("game")).unwrap();
    let mut doc = Document::open(&vfs, &Origin::Original(common::LVL_PATH.into())).unwrap();
    assert_eq!(doc.save_as(&vfs, "x"), Err(SaveError::NoUserFolder));
    assert_eq!(doc.check_name(&vfs, "x"), Ok(()));
}

#[test]
fn own_levels_are_listed_from_the_user_levels_folder() {
    let dir = tempfile::tempdir().unwrap();
    let vfs = common::install(dir.path(), &[]);
    assert_eq!(own_levels(&vfs), Vec::<String>::new());
    let mut doc = Document::open(&vfs, &Origin::Original(common::LVL_PATH.into())).unwrap();
    doc.save_as(&vfs, "beta").unwrap();
    doc.save_as(&vfs, "Alpha").unwrap();
    // A folder without its `.lvl` is no level.
    std::fs::create_dir_all(dir.path().join("user/levels/empty")).unwrap();
    assert_eq!(own_levels(&vfs), ["Alpha", "beta"]);
}

#[test]
fn own_levels_are_the_levels_the_game_lists() {
    let dir = tempfile::tempdir().unwrap();
    let vfs = common::install(dir.path(), &[]);
    let level = |folder: &str| {
        let path = dir.path().join("user/levels").join(folder);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join(format!("{folder}.lvl")), b"x").unwrap();
    };
    level("beta");
    // Folders whose names the game does not accept as own levels.
    level("with space");
    level("Grün");
    assert_eq!(own_levels(&vfs), ["beta"]);
}
