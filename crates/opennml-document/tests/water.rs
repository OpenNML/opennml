//! Water and steepness limit commands of the editor document at its seam: execute, load the file set through the
//! memory layer with the level loader of the game, check `[TERRAIN]` and the objects; undo and redo (synthetic
//! installation, see `common`).

mod common;

use opennml_document::{Command, CommandError, Document, Origin, WaterValues};
use opennml_rda::Vfs;
use opennml_world::level::LevelScene;
use opennml_world::terrain::TerrainChange;

/// The edit level: terrain height `10 x / 128 + 100 z / 128`, water level 40, a ship (type standing on the water)
/// at the water level at `(128, 16)` where the terrain is at 22.5, the crate `Kiste_A` on the terrain at
/// `(64, 55, 64)`.
fn open_edit(dir: &std::path::Path) -> (Vfs, Document) {
    let vfs = common::install_edit(dir);
    let doc = Document::open(&vfs, &Origin::Original(common::EDIT_LVL_PATH.into())).unwrap();
    (vfs, doc)
}

fn files(doc: &Document) -> Vec<(String, Vec<u8>)> {
    doc.file_set()
        .into_iter()
        .map(|f| (f.name, f.bytes))
        .collect()
}

fn ship(scene: &LevelScene) -> [f32; 3] {
    scene
        .objects
        .iter()
        .find(|o| o.guid == 12)
        .unwrap()
        .position
        .to_array()
}

fn kiste_a(scene: &LevelScene) -> [f32; 3] {
    scene
        .objects
        .iter()
        .find(|o| o.name.as_deref() == Some("kiste_a"))
        .unwrap()
        .position
        .to_array()
}

fn water_level(level: f32) -> Command {
    Command::SetWater(WaterValues {
        level: Some(level),
        ..WaterValues::default()
    })
}

#[test]
fn raising_the_water_level_takes_the_objects_on_the_water_along() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_edit(dir.path());
    doc.execute(water_level(60.0)).unwrap();

    let scene = doc.scene(&vfs).unwrap();
    assert_eq!(scene.world.terrain.water_level, 60.0);
    // The ship stood on the water: it goes along. The crate stands on the terrain above: it stays.
    assert_eq!(ship(&scene), [128.0, 60.0, 16.0]);
    assert_eq!(kiste_a(&scene), [64.0, 55.0, 64.0]);
    // The document's terrain is the terrain of its files.
    assert_eq!(doc.terrain().params, scene.terrain.params);
    assert_eq!(doc.terrain().vertices, scene.terrain.vertices);

    // Below the terrain under the ship (22.5) the ship stands on the terrain; from there it rises with the water
    // again once the water level is above the terrain.
    doc.execute(water_level(10.0)).unwrap();
    assert_eq!(ship(&doc.scene(&vfs).unwrap()), [128.0, 22.5, 16.0]);
    doc.execute(water_level(30.25)).unwrap();
    assert_eq!(ship(&doc.scene(&vfs).unwrap()), [128.0, 30.25, 16.0]);
}

#[test]
fn a_crate_at_the_water_level_is_no_object_on_the_water() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_edit(dir.path());
    // Kiste_A at (64, 64): terrain 55. Water to 55: it stands at the water level, but its type does not stand on
    // the water.
    doc.execute(water_level(55.0)).unwrap();
    doc.execute(water_level(70.0)).unwrap();
    assert_eq!(kiste_a(&doc.scene(&vfs).unwrap()), [64.0, 55.0, 64.0]);
}

#[test]
fn water_values_are_written_to_the_terrain_block_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_edit(dir.path());
    let original = files(&doc);
    let command = Command::SetWater(WaterValues {
        level: Some(-12.5),
        max_depth: Some(300),
        min_alpha: Some(20),
        max_alpha: Some(200),
        use_texture: Some(true),
        base_texture: Some(5),
        refraction_texture: Some(5),
        texture_tiling: Some(6),
    });
    doc.execute(command.clone()).unwrap();
    let executed = files(&doc);

    let terrain = doc.scene(&vfs).unwrap().world.terrain;
    assert_eq!(terrain.water_level, -12.5);
    assert_eq!(terrain.water_max_depth, 300);
    assert_eq!(
        (terrain.water_min_alpha, terrain.water_max_alpha),
        (20, 200)
    );
    assert!(terrain.water_use_texture);
    assert_eq!(
        (terrain.water_base_texture, terrain.water_refraction_texture),
        (5, 5)
    );
    assert_eq!(terrain.water_texture_tiling, 6);
    assert_eq!(doc.terrain().params, terrain);

    assert_eq!(doc.next_undo(), Some(&command));
    assert!(doc.undo());
    assert_eq!(files(&doc), original, "byte-identical after one undo");
    assert!(!doc.undo(), "one step of the history");
    assert_eq!(doc.terrain().params.water_level, 40.0);
    assert_eq!(ship(&doc.scene(&vfs).unwrap()), [128.0, 40.0, 16.0]);

    assert!(doc.redo());
    assert_eq!(files(&doc), executed, "redo gives the same files");
}

#[test]
fn the_steepness_limit_is_written_and_undone() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_edit(dir.path());
    let original = files(&doc);
    doc.execute(Command::SetSteepnessLimit { limit: 0.65 })
        .unwrap();
    let terrain = doc.scene(&vfs).unwrap().world.terrain;
    assert_eq!(terrain.path_normal, 0.65);
    assert_eq!(doc.terrain().params, terrain);
    assert!(doc.undo());
    assert_eq!(files(&doc), original);
    assert_eq!(doc.terrain().params.path_normal, 0.0);
}

#[test]
fn the_document_reports_water_and_steepness_changes() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_edit(dir.path());
    let water = TerrainChange {
        water_params: true,
        ..TerrainChange::default()
    };
    let steepness = TerrainChange {
        steepness: true,
        ..TerrainChange::default()
    };
    doc.execute(water_level(50.0)).unwrap();
    assert_eq!(doc.take_terrain_change(), water);
    doc.execute(Command::SetSteepnessLimit { limit: 0.5 })
        .unwrap();
    assert_eq!(doc.take_terrain_change(), steepness);
    assert!(doc.undo());
    assert_eq!(doc.take_terrain_change(), steepness);
    assert!(doc.undo());
    assert_eq!(doc.take_terrain_change(), water);
    assert!(doc.redo());
    assert_eq!(doc.take_terrain_change(), water);
}

#[test]
fn wrong_water_values_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_edit(dir.path());
    let original = files(&doc);
    let invalid = |field: &str, value: &str, allowed: &str| CommandError::InvalidTerrainValue {
        field: field.into(),
        value: value.into(),
        allowed: allowed.into(),
    };
    let values = |values: WaterValues| Command::SetWater(values);
    let cases = [
        (water_level(f32::NAN), CommandError::NotFinite),
        (
            values(WaterValues::default()),
            CommandError::NothingToChange,
        ),
        (water_level(40.0), CommandError::NothingToChange),
        (
            values(WaterValues {
                max_depth: Some(0),
                ..WaterValues::default()
            }),
            invalid("max_depth", "0", "1-100000"),
        ),
        (
            values(WaterValues {
                min_alpha: Some(-1),
                ..WaterValues::default()
            }),
            invalid("min_alpha", "-1", "0-255"),
        ),
        (
            values(WaterValues {
                max_alpha: Some(256),
                ..WaterValues::default()
            }),
            invalid("max_alpha", "256", "0-255"),
        ),
        (
            values(WaterValues {
                texture_tiling: Some(0),
                ..WaterValues::default()
            }),
            invalid("texture_tiling", "0", "1-1000"),
        ),
        (
            values(WaterValues {
                base_texture: Some(99),
                ..WaterValues::default()
            }),
            CommandError::UnknownTexture(99),
        ),
        // The textures of the level are 0 (none): the game would draw no water at all with them.
        (
            values(WaterValues {
                use_texture: Some(true),
                ..WaterValues::default()
            }),
            CommandError::UnknownTexture(0),
        ),
        (
            Command::SetSteepnessLimit { limit: 1.5 },
            invalid("limit", "1.5", "0-1"),
        ),
        (
            Command::SetSteepnessLimit {
                limit: f32::INFINITY,
            },
            CommandError::NotFinite,
        ),
        (
            Command::SetSteepnessLimit { limit: 0.0 },
            CommandError::NothingToChange,
        ),
    ];
    for (command, error) in cases {
        assert_eq!(doc.execute(command.clone()), Err(error), "{command:?}");
    }
    assert_eq!(files(&doc), original);
    assert!(doc.next_undo().is_none());
    assert!(doc.take_terrain_change().is_empty());
}

#[test]
fn water_commands_are_plain_data_with_a_stable_shape() {
    let cases = [
        (water_level(-10.0), r#"{"op":"set_water","level":-10.0}"#),
        (
            Command::SetWater(WaterValues {
                level: Some(5.0),
                max_depth: Some(600),
                min_alpha: Some(60),
                max_alpha: Some(150),
                use_texture: Some(true),
                base_texture: Some(34),
                refraction_texture: Some(35),
                texture_tiling: Some(8),
            }),
            r#"{"op":"set_water","level":5.0,"max_depth":600,"min_alpha":60,"max_alpha":150,"use_texture":true,"base_texture":34,"refraction_texture":35,"texture_tiling":8}"#,
        ),
        (
            Command::SetSteepnessLimit { limit: 0.7 },
            r#"{"op":"set_steepness_limit","limit":0.7}"#,
        ),
    ];
    for (command, json) in cases {
        assert_eq!(serde_json::to_string(&command).unwrap(), json);
        assert_eq!(serde_json::from_str::<Command>(json).unwrap(), command);
    }
}
