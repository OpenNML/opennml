//! A new level at the seam of the editor document: made from size, base texture, start height and water level
//! without a file, loaded through the memory layer with the level loader of the game, saved under a name only
//! (synthetic installation, see `common`).

mod common;

use opennml_document::new_level::{
    EmptyLevel, NewLevel, NewLevelError, RandomMapLevel, max_players,
};
use opennml_document::{Command, CommandError, Document, Origin, SaveError, Season};
use opennml_rda::Vfs;

/// Grass (5, the project of every level of the game is `nml-wiese.prj`) and sand (6).
const GRASS: u32 = 5;
const SAND: u32 = 6;

/// The test installation with a project `data/projects/nml-wiese.prj` of two ground textures and the property file
/// of the level defaults.
fn install(dir: &std::path::Path) -> Vfs {
    let project = [
        common::EDIT_PRJ,
        "[TEXTURE]\r\n{\r\n\tTEX_NAME \"Sand\"\r\n\tTEX_GUID 6\r\n\tTEX_FILENAME \"data\\textures\\sand.tga\"\r\n\tTEX_GROUP_ID 2\r\n}\r\n",
    ]
    .concat();
    let resources = "PROPERTY\r\n{\r\n\tGUID 0\r\n\tLABEL \"Holz\"\r\n\tCHECKBOX\r\n\tSLIDER\r\n\t{\r\n\t\tMIN 0\r\n\t\tMAX 100000\r\n\t}\r\n}\r\n\
PROPERTY\r\n{\r\n\tGUID 40\r\n\tLABEL \"Jahres-/ Tageszeit\"\r\n\tCHECKBOX\r\n\tDROPDOWN\r\n\t{\r\n\t\t\"Sommer Tag\"\r\n\t}\r\n}\r\n";
    common::install(
        dir,
        &[
            ("data/projects/nml-wiese.prj", project.into_bytes()),
            (
                "data/config/levelresources.cfg",
                resources.as_bytes().to_vec(),
            ),
            ("data/r3d/test/kiste.rdo", b"model".to_vec()),
            ("data/r3d/test/schiff.rdo", b"model".to_vec()),
        ],
    )
}

fn empty(size: u32, base_texture: u32, height: f32, water_level: f32) -> NewLevel {
    NewLevel::Empty(EmptyLevel {
        size,
        base_texture,
        height,
        water_level,
    })
}

#[test]
fn a_new_empty_level_has_the_chosen_size_texture_height_and_water_level() {
    let dir = tempfile::tempdir().unwrap();
    let vfs = install(dir.path());

    let doc = Document::new_level(&vfs, &empty(64, SAND, 120.5, -10.0)).unwrap();

    assert_eq!(doc.origin(), &Origin::New);
    assert!(
        !doc.is_modified(),
        "nothing to save before the first change"
    );
    assert!(doc.players().is_empty());
    assert!(doc.objects().is_empty());
    let scene = doc.scene(&vfs).unwrap();
    let terrain = &scene.world.terrain;
    assert_eq!((terrain.dim_x, terrain.dim_z), (64, 64));
    assert_eq!((terrain.size_x, terrain.size_z), (128.0, 128.0));
    assert_eq!(terrain.water_level, -10.0);
    for z in 0..=64 {
        for x in 0..=64 {
            let vertex = scene.terrain.vertex(x, z);
            assert_eq!(vertex.position.y, 120.5, "grid point ({x}, {z})");
        }
    }
    for z in 0..64 {
        for x in 0..64 {
            assert_eq!(scene.terrain.tile(x, z), Some(SAND), "tile ({x}, {z})");
        }
    }
    assert!(
        doc.terrain().vertices == scene.terrain.vertices,
        "the document's terrain"
    );
    assert!(scene.objects.is_empty());
    // Level defaults of a typical original level.
    let defaults = doc.level_defaults();
    assert_eq!(defaults.season, Some(Season::SummerDay));
    assert_eq!(
        (
            defaults.resources.wood,
            defaults.resources.food,
            defaults.resources.gold
        ),
        (Some(1000), Some(1000), Some(1000))
    );
}

#[test]
fn the_values_besides_the_chosen_ones_are_those_of_a_typical_original_level() {
    let dir = tempfile::tempdir().unwrap();
    let vfs = install(dir.path());

    let doc = Document::new_level(&vfs, &empty(128, GRASS, 0.0, 0.0)).unwrap();

    // `[2players]-battlebeach`: every value of its blocks except the size of the map.
    let wld = doc
        .file_set()
        .into_iter()
        .find(|f| f.name.ends_with(".wld"))
        .unwrap();
    let text = String::from_utf8(wld.bytes).unwrap();
    for line in [
        "\tTERRAIN_DIM_X 128\r\n\tTERRAIN_DIM_Z 128\r\n\tTERRAIN_SIZE_X 128\r\n\tTERRAIN_SIZE_Z 128\r\n",
        "\tLIGHT_POSITION 800.000000 400.000000 -1300.000000\r\n\tLIGHT_COLOR 255 241 193\r\n\tLIGHT_INTENSITY 20\r\n",
        "\tWATER_USETEXTURE 1\r\n\tWATER_BASE_TEXTUREGUID 34\r\n\tWATER_REFRACTION_TEXTUREGUID 35\r\n\tWATER_TEXTURETILING 8\r\n\tWATER_MAXDEPTH 500\r\n\tWATER_MINALPHA 0\r\n\tWATER_MAXALPHA 250\r\n",
        "\tPATH_NORMAL 0.700000\r\n",
        "[LIGHT]\r\n{\r\n\tLIGHT_POSITION 800.000000 400.000000 -1300.000000\r\n\tLIGHT_COLOR 255 241 193\r\n\tLIGHT_INTENSITY 40\r\n}\r\n",
        "[SHADOW]\r\n{\r\n\tSHADOW_LIGHT_POSITION 400.000000 1300.000000 -400.000000\r\n\tSHADOW_INTENSITY 128\r\n}\r\n",
        "[FOG]\r\n{\r\n\tFOG_COLOR 0 0 0\r\n\tFOG_START 2000.000000\r\n\tFOG_END 2500.000000\r\n}\r\n",
    ] {
        assert!(text.contains(line), "{line:?} in\n{text}");
    }
    assert!(
        !text.contains("[CAMERA]"),
        "no cameras, as no map of the game"
    );
}

#[test]
fn a_new_level_is_saved_only_under_a_name_and_then_is_an_own_level() {
    let dir = tempfile::tempdir().unwrap();
    let vfs = install(dir.path());
    let mut doc = Document::new_level(&vfs, &empty(64, GRASS, 50.0, 0.0)).unwrap();
    doc.execute(Command::SetHeightRect {
        rect: [0, 0, 2, 2],
        height: 80.0,
    })
    .unwrap();
    assert!(doc.is_modified());

    assert_eq!(doc.save(&vfs), Err(SaveError::NewLevelNeedsName));
    assert!(doc.is_modified());
    assert_eq!(doc.origin(), &Origin::New);

    doc.save_as(&vfs, "Insel").unwrap();
    assert_eq!(doc.origin(), &Origin::Own("Insel".into()));
    assert!(!doc.is_modified());
    let reopened = Document::open(&vfs, &Origin::Own("Insel".into())).unwrap();
    assert_eq!(reopened.file_set(), doc.file_set());
    let names: Vec<String> = doc.file_set().into_iter().map(|f| f.name).collect();
    assert_eq!(names, ["Insel.lvl", "Insel.wld", "Insel.hlm", "Insel.tlm"]);
    // From now on it saves under its name.
    doc.execute(Command::SetSeason {
        season: Season::WinterDay,
    })
    .unwrap();
    doc.save(&vfs).unwrap();
}

#[test]
fn wrong_values_make_no_level() {
    let dir = tempfile::tempdir().unwrap();
    let vfs = install(dir.path());
    let invalid = |level: NewLevel| match Document::new_level(&vfs, &level) {
        Err(NewLevelError::Invalid(error)) => error,
        other => panic!("{other:?}"),
    };

    assert_eq!(
        invalid(empty(100, GRASS, 0.0, 0.0)),
        CommandError::InvalidTerrainValue {
            field: "size".into(),
            value: "100".into(),
            allowed: "64, 128, 256".into(),
        }
    );
    assert_eq!(
        invalid(empty(64, 99, 0.0, 0.0)),
        CommandError::UnknownTexture(99)
    );
    assert_eq!(
        invalid(empty(64, GRASS, f32::NAN, 0.0)),
        CommandError::NotFinite
    );
    assert_eq!(
        invalid(empty(64, GRASS, 0.0, f32::INFINITY)),
        CommandError::NotFinite
    );
}

#[test]
fn the_new_level_values_are_plain_data_with_a_stable_shape() {
    let level = empty(128, SAND, 100.0, -10.0);
    let json = r#"{"kind":"empty","size":128,"base_texture":6,"height":100.0,"water_level":-10.0}"#;
    assert_eq!(serde_json::to_string(&level).unwrap(), json);
    assert_eq!(serde_json::from_str::<NewLevel>(json).unwrap(), level);
}

fn random(seed: &str, size: u32, players: u32) -> NewLevel {
    NewLevel::RandomMap(RandomMapLevel {
        seed: seed.into(),
        size,
        terrain: 3,
        landscape: 4,
        daytime: 0,
        players,
    })
}

#[test]
fn a_random_map_needs_a_seed_a_size_and_players_the_size_takes() {
    let dir = tempfile::tempdir().unwrap();
    let vfs = install(dir.path());
    let invalid = |level: NewLevel| match Document::new_level(&vfs, &level) {
        Err(NewLevelError::Invalid(CommandError::InvalidTerrainValue {
            field, allowed, ..
        })) => (field, allowed),
        other => panic!("{other:?}"),
    };

    assert_eq!(
        invalid(random("Islands", 100, 2)),
        ("size".into(), "64, 128, 256".into())
    );
    assert_eq!(
        invalid(random("", 64, 2)),
        ("seed".into(), "1-30 characters".into())
    );
    assert_eq!(
        invalid(random(&"x".repeat(31), 64, 2)),
        ("seed".into(), "1-30 characters".into())
    );
    assert_eq!(
        invalid(random("Islands", 64, 3)),
        ("players".into(), "2-2".into())
    );
    assert_eq!(
        invalid(random("Islands", 128, 5)),
        ("players".into(), "2-4".into())
    );
    assert_eq!(
        invalid(random("Islands", 256, 1)),
        ("players".into(), "2-8".into())
    );
    assert_eq!(
        [64, 128, 256].map(max_players),
        [2, 4, 8],
        "the highest player count per size"
    );
}

#[test]
fn the_random_map_values_are_plain_data_with_a_stable_shape() {
    let level = random("Islands", 128, 4);
    let json = r#"{"kind":"random_map","seed":"Islands","size":128,"terrain":3,"landscape":4,"daytime":0,"players":4}"#;
    assert_eq!(serde_json::to_string(&level).unwrap(), json);
    assert_eq!(serde_json::from_str::<NewLevel>(json).unwrap(), level);
}
