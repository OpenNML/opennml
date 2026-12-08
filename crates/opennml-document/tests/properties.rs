//! Properties and owner of objects at the seam of the editor document: the property catalog from the game data
//! (`data/config/*.cfg` per object folder of the project file, defaults from `default.dat`), the properties of an
//! object, and the commands that set and reset them or set the owner, checked through the file set as the level
//! loader of the game reads it and after reopening the saved level (synthetic installation).

mod common;

use opennml_document::catalog::{DropdownOption, PropertyKind};
use opennml_document::{Command, CommandError, Document, ObjectId, Origin};
use opennml_formats::text::encode_cp1252;
use opennml_rda::Vfs;

const LVL_PATH: &str = "data/levels/props/props.lvl";

const LVL: &str = "LEVELFILE V1.08e\r\nPROJECT_FILE \"Data\\Projects\\props.prj\"\r\n[PLAYER]\r\n{\r\n\tPLAYER_NAME \"Red\"\r\n\tPLAYER_PLAYER \"SPA\"\r\n\tPLAYER_TYPE 0\r\n\tPLAYER_COLOR 0\r\n}\r\n[PLAYER]\r\n{\r\n\tPLAYER_NAME \"Blue\"\r\n\tPLAYER_PLAYER \"ENG\"\r\n\tPLAYER_TYPE 1\r\n\tPLAYER_COLOR 1\r\n}\r\n";

/// Object folders as in the shipped project file: a folder names the property file of its objects
/// (`OBJ_FOLDER_USECFGFILE`, `OBJ_FOLDER_FILENAME`), `[CLOSE]` ends it, folders nest; an object may name its own
/// file (`OBJ_USE_CONFIG 1`, `OBJ_CONFIG_FILENAME`). Soldier 10 (units), flag 11 (nation folder without a file),
/// gold mine 12 (own file), start position 4200 (things, after an upgrade folder that its own `[CLOSE]` ends).
const PRJ: &str = "PROJECTFILE V1.08f\r\n\
[OBJECTFOLDER]\r\n{\r\n\tOBJ_FOLDER_NAME \"Alle\"\r\n\tOBJ_FOLDER_USECFGFILE TRUE\r\n\tOBJ_FOLDER_FILENAME \"data\\config\\ding.cfg\"\r\n}\r\n\
[UPGRADEFOLDER]\r\n{\r\n\tUPG_FOLDER_NAME \"U\"\r\n}\r\n\
[UPGRADE]\r\n{\r\n\tUPG_NAME \"Wood\"\r\n\tUPG_GUID 2800\r\n}\r\n\
[CLOSE]\r\n\
[OBJECT]\r\n{\r\n\tOBJ_NAME \"4200_startpoint\"\r\n\tOBJ_GUID 4200\r\n\tOBJ_FILENAME \"data\\r3d\\test\\start.rdo\"\r\n\tOBJ_ONWATER 1\r\n\tOBJ_USE_CONFIG 0\r\n\tOBJ_CONFIG_FILENAME \"\"\r\n}\r\n\
[CLOSE]\r\n\
[OBJECTFOLDER]\r\n{\r\n\tOBJ_FOLDER_NAME \"ENG\"\r\n\tOBJ_FOLDER_USECFGFILE FALSE\r\n\tOBJ_FOLDER_FILENAME \"FALSE\"\r\n}\r\n\
[OBJECTFOLDER]\r\n{\r\n\tOBJ_FOLDER_NAME \"Einheiten\"\r\n\tOBJ_FOLDER_USECFGFILE TRUE\r\n\tOBJ_FOLDER_FILENAME \"data\\config\\einheiten.cfg\"\r\n}\r\n\
[OBJECT]\r\n{\r\n\tOBJ_NAME \"Soldat\"\r\n\tOBJ_GUID 10\r\n\tOBJ_FILENAME \"data\\r3d\\test\\soldat.rdo\"\r\n}\r\n\
[CLOSE]\r\n\
[OBJECT]\r\n{\r\n\tOBJ_NAME \"Fahne\"\r\n\tOBJ_GUID 11\r\n\tOBJ_FILENAME \"data\\r3d\\test\\fahne.rdo\"\r\n}\r\n\
[CLOSE]\r\n\
[OBJECTFOLDER]\r\n{\r\n\tOBJ_FOLDER_NAME \"Rohstoffe\"\r\n\tOBJ_FOLDER_USECFGFILE TRUE\r\n\tOBJ_FOLDER_FILENAME \"data\\config\\ding.cfg\"\r\n}\r\n\
[OBJECT]\r\n{\r\n\tOBJ_NAME \"Goldmine\"\r\n\tOBJ_GUID 12\r\n\tOBJ_FILENAME \"data\\r3d\\test\\mine.rdo\"\r\n\tOBJ_USE_CONFIG 1\r\n\tOBJ_CONFIG_FILENAME \"data\\config\\rohstoffe.cfg\"\r\n}\r\n\
[CLOSE]\r\n\
[TEXTURE]\r\n{\r\n\tTEX_NAME \"Grass\"\r\n\tTEX_GUID 5\r\n\tTEX_FILENAME \"data\\textures\\grass.tga\"\r\n\tTEX_GROUP_ID 1\r\n}\r\n";

const EINHEITEN_CFG: &str = "PROPERTY\r\n{\r\n\tGUID 14\r\n\tLABEL \"Hit Points\"\r\n\tCHECKBOX\r\n\tSLIDER\r\n\t{\r\n\t\tMIN 0\r\n\t\tMAX 10000\r\n\t}\r\n}\r\n\r\nPROPERTY\r\n{\r\n\tGUID 17\r\n\tLABEL \"Tragekapazität\"\r\n\tCHECKBOX\r\n\tSLIDER\r\n\t{\r\n\t\tMIN 0\r\n\t\tMAX 1000\r\n\t}\r\n}\r\n\r\nPROPERTY\r\n{\r\n\tGUID 18\r\n\tLABEL \"Sichtweite\"\r\n\tCHECKBOX\r\n\tDROPDOWN\r\n\t{\r\n\t\t\"Niedrig\"\r\n\t\t\"Mittel\"\r\n\t}\r\n}\r\n";
const DING_CFG: &str = "PROPERTY\r\n{\r\n\tGUID 18\r\n\tLABEL \"Sichtweite\"\r\n\tCHECKBOX\r\n\tDROPDOWN\r\n\t{\r\n\t\t\"Niedrig\"\r\n\t\t\"Mittel\"\r\n\t}\r\n}\r\n";
const ROHSTOFFE_CFG: &str = "PROPERTY\r\n{\r\n\tGUID 26\r\n\tLABEL \"Ertrag Gold\"\r\n\tCHECKBOX\r\n\tSLIDER\r\n\t{\r\n\t\tMIN 0\r\n\t\tMAX 10000\r\n\t}\r\n}\r\n\r\nPROPERTY\r\n{\r\n\tGUID 14\r\n\tLABEL \"Hit Points\"\r\n\tCHECKBOX\r\n\tSLIDER\r\n\t{\r\n\t\tMIN 0\r\n\t\tMAX 10000\r\n\t}\r\n}\r\n";

/// Defaults of the types: soldier 14 = 120, 17 disabled (no default), 18 = `Mittel`; gold mine 26 = 3000.
const DEFAULT_DAT: &str = "PROJECT CONFIGFILE V1.4b\r\n\r\n[CONFIGDATA]\r\n{\r\n\tOBJECT_GUID 10\r\n\t{\r\n\t\tCONFIG_GUID 14\r\n\t\t{\r\n\t\t\tCONFIG_LABEL\t\"Hit Points\"\r\n\t\t\tCONFIG_ENABLE\tTRUE\r\n\t\t\tCONFIG_VALUE\t\"120\"\r\n\t\t}\r\n\t\tCONFIG_GUID 17\r\n\t\t{\r\n\t\t\tCONFIG_ENABLE\tFALSE\r\n\t\t\tCONFIG_VALUE\t\"20\"\r\n\t\t}\r\n\t\tCONFIG_GUID 18\r\n\t\t{\r\n\t\t\tCONFIG_ENABLE\tTRUE\r\n\t\t\tCONFIG_VALUE\t\"Mittel\"\r\n\t\t}\r\n\t}\r\n\tOBJECT_GUID 12\r\n\t{\r\n\t\tCONFIG_GUID 26\r\n\t\t{\r\n\t\t\tCONFIG_ENABLE\tTRUE\r\n\t\t\tCONFIG_VALUE\t\"3000\"\r\n\t\t}\r\n\t}\r\n}\r\n[UPGRADES]\r\n{\r\n}\r\n[PATTERNS]\r\n{\r\n}\r\n";
const DROPDOWN_INI: &str = "VALUEGUID 18 Sichtweite\r\nDROPDOWN 16 Sehr Niedrig\r\nDROPDOWN 20 Niedrig\r\nDROPDOWN 32 Mittel\r\n\r\n";

/// Objects in file order: soldier `soldat_a` (slot 0), gold mine `mine` (neutral, 26 = 5000 and the property 99
/// that no property file knows), flag (slot 1), start position of slot 0.
const WLD: &str = "WORLDFILE V1.08e\r\n[TERRAIN]\r\n{\r\n\tTERRAIN_DIM_X 2\r\n\tTERRAIN_DIM_Z 2\r\n\tTERRAIN_SIZE_X 128\r\n\tTERRAIN_SIZE_Z 128\r\n\tLIGHT_POSITION 0 1 0\r\n\tLIGHT_COLOR 255 255 255\r\n\tLIGHT_INTENSITY 100\r\n\tCHUNK_SIZE 2\r\n}\r\n\
[OBJECT]\r\n{\r\n\tOBJ_NAME \"Soldat_A\"\r\n\tOBJ_GUID 10\r\n\tOBJ_POSITION 64.000000 0.000000 64.000000\r\n\tOBJ_XROT 0.000000\r\n\tOBJ_YROT 0.000000\r\n\tOBJ_ZROT 0.000000\r\n\tOBJ_COLOR 0\r\n\tOBJ_STAND_ON 0\r\n}\r\n\
[OBJECT]\r\n{\r\n\tOBJ_NAME \"Mine\"\r\n\tOBJ_GUID 12\r\n\tOBJ_POSITION 128.000000 0.000000 128.000000\r\n\tOBJ_XROT 0.000000\r\n\tOBJ_YROT 0.000000\r\n\tOBJ_ZROT 0.000000\r\n\tOBJ_COLOR 8\r\n\tOBJ_STAND_ON 0\r\n\t[CONFIG]\r\n\t{\r\n\t\tCONFIG_GUID 26\r\n\t\t{\r\n\t\t\tCONFIG_LABEL\t\"Ertrag Gold\"\r\n\t\t\tCONFIG_ENABLE\tTRUE\r\n\t\t\tCONFIG_VALUE\t\"5000\"\r\n\t\t}\r\n\t\tCONFIG_GUID 99\r\n\t\t{\r\n\t\t\tCONFIG_LABEL\t\"Alt\"\r\n\t\t\tCONFIG_ENABLE\tTRUE\r\n\t\t\tCONFIG_VALUE\t\"7\"\r\n\t\t}\r\n\t}\r\n}\r\n\
[OBJECT]\r\n{\r\n\tOBJ_GUID 11\r\n\tOBJ_POSITION 192.000000 0.000000 64.000000\r\n\tOBJ_XROT 0.000000\r\n\tOBJ_YROT 0.000000\r\n\tOBJ_ZROT 0.000000\r\n\tOBJ_COLOR 1\r\n\tOBJ_STAND_ON 0\r\n}\r\n\
[OBJECT]\r\n{\r\n\tOBJ_GUID 4200\r\n\tOBJ_POSITION 100.000000 0.000000 100.000000\r\n\tOBJ_XROT 0.000000\r\n\tOBJ_YROT 0.000000\r\n\tOBJ_ZROT 0.000000\r\n\tOBJ_COLOR 0\r\n\tOBJ_STAND_ON 0\r\n}\r\n";

const SOLDAT: ObjectId = ObjectId(0);
const MINE: ObjectId = ObjectId(1);
const FAHNE: ObjectId = ObjectId(2);
const START: ObjectId = ObjectId(3);

fn install(dir: &std::path::Path) -> Vfs {
    let mut extra: Vec<(&str, Vec<u8>)> = vec![
        ("data/levels/props/props.lvl", LVL.as_bytes().to_vec()),
        ("data/levels/props/props.wld", WLD.as_bytes().to_vec()),
        ("data/levels/props/props.hlm", common::hlm()),
        ("data/levels/props/props.tlm", common::tlm()),
        ("data/projects/props.prj", PRJ.as_bytes().to_vec()),
        ("data/projects/default.dat", DEFAULT_DAT.as_bytes().to_vec()),
        (
            "data/projects/dropdown.ini",
            DROPDOWN_INI.as_bytes().to_vec(),
        ),
        ("data/config/einheiten.cfg", encode_cp1252(EINHEITEN_CFG)),
        ("data/config/ding.cfg", DING_CFG.as_bytes().to_vec()),
        (
            "data/config/rohstoffe.cfg",
            ROHSTOFFE_CFG.as_bytes().to_vec(),
        ),
    ];
    for model in ["start", "soldat", "fahne", "mine"] {
        let path: &'static str = Box::leak(format!("data/r3d/test/{model}.rdo").into_boxed_str());
        extra.push((path, b"model".to_vec()));
    }
    common::install(dir, &extra)
}

fn open(dir: &std::path::Path) -> (Vfs, Document) {
    let vfs = install(dir);
    let doc = Document::open(&vfs, &Origin::Original(LVL_PATH.into())).unwrap();
    (vfs, doc)
}

fn slider(min: i32, max: i32) -> Option<PropertyKind> {
    Some(PropertyKind::Slider { min, max })
}

#[test]
fn the_catalog_names_the_properties_of_a_type_with_range_and_default() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, doc) = open(dir.path());
    let catalog = doc.catalog();

    let soldat = catalog.properties(10);
    let summary: Vec<(u32, &str, Option<String>)> = soldat
        .iter()
        .map(|p| (p.guid, p.label.as_str(), catalog.default_value(10, p.guid)))
        .collect();
    assert_eq!(
        summary,
        [
            (14, "Hit Points", Some("120".to_string())),
            (17, "Tragekapazität", None),
            (18, "Sichtweite", Some("Mittel".to_string())),
        ]
    );
    assert_eq!(Some(soldat[0].kind.clone()), slider(0, 10000));
    assert_eq!(
        soldat[2].kind,
        PropertyKind::Dropdown {
            options: vec![
                DropdownOption {
                    text: "Niedrig".into(),
                    value: Some(20)
                },
                DropdownOption {
                    text: "Mittel".into(),
                    value: Some(32)
                },
            ]
        }
    );
    assert_eq!(catalog.config_file(10), Some("data/config/einheiten.cfg"));
    // The own file of the gold mine wins over its folder.
    assert_eq!(catalog.config_file(12), Some("data/config/rohstoffe.cfg"));
    let mine: Vec<u32> = catalog.properties(12).iter().map(|p| p.guid).collect();
    assert_eq!(mine, [26, 14]);
    assert_eq!(catalog.default_value(12, 26).as_deref(), Some("3000"));
    // A folder without a file: its objects have no properties.
    assert_eq!(catalog.config_file(11), None);
    assert!(catalog.properties(11).is_empty());
    // The `[CLOSE]` of the upgrade folder before it does not end its folder.
    assert_eq!(catalog.config_file(4200), Some("data/config/ding.cfg"));
    // Unknown type.
    assert!(catalog.properties(77).is_empty());
}

/// (property, label, value set in the object, default) of the properties of object `id`.
fn shown(doc: &Document, id: ObjectId) -> Vec<(u32, String, Option<String>, Option<String>)> {
    doc.object_properties(id)
        .unwrap()
        .into_iter()
        .map(|p| (p.guid, p.label, p.value, p.default))
        .collect()
}

fn row(
    guid: u32,
    label: &str,
    value: Option<&str>,
    default: Option<&str>,
) -> (u32, String, Option<String>, Option<String>) {
    (
        guid,
        label.into(),
        value.map(str::to_string),
        default.map(str::to_string),
    )
}

#[test]
fn an_object_shows_the_properties_of_its_type_and_its_own_values() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, doc) = open(dir.path());
    assert_eq!(
        shown(&doc, SOLDAT),
        [
            row(14, "Hit Points", None, Some("120")),
            row(17, "Tragekapazität", None, None),
            row(18, "Sichtweite", None, Some("Mittel")),
        ]
    );
    // A property no property file knows stays visible, with the label of the level and without a kind.
    assert_eq!(
        shown(&doc, MINE),
        [
            row(26, "Ertrag Gold", Some("5000"), Some("3000")),
            row(14, "Hit Points", None, None),
            row(99, "Alt", Some("7"), None),
        ]
    );
    let mine = doc.object_properties(MINE).unwrap();
    assert_eq!(mine[0].kind, slider(0, 10000));
    assert_eq!(mine[2].kind, None);
    assert!(shown(&doc, FAHNE).is_empty());
    assert_eq!(doc.object_properties(ObjectId(42)), None);
}

/// File set as (name, bytes) pairs.
fn files(doc: &Document) -> Vec<(String, Vec<u8>)> {
    doc.file_set()
        .into_iter()
        .map(|f| (f.name, f.bytes))
        .collect()
}

/// The `.wld` of the file set as text.
fn wld_text(doc: &Document) -> String {
    let file = doc
        .file_set()
        .into_iter()
        .find(|f| f.name.ends_with(".wld"))
        .unwrap();
    String::from_utf8(file.bytes).unwrap()
}

/// Saves the document as own level `name` and opens it anew.
fn reopened(vfs: &Vfs, doc: &mut Document, name: &str) -> Document {
    doc.save_as(vfs, name).unwrap();
    Document::open(vfs, &Origin::Own(name.into())).unwrap()
}

#[test]
fn setting_a_property_enables_it_in_the_object_and_survives_reloading() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open(dir.path());
    doc.execute(Command::set_object_property([SOLDAT], 14, " 450 "))
        .unwrap();
    doc.execute(Command::set_object_property([SOLDAT], 18, "mittel"))
        .unwrap();

    // The run time reads the number (a dropdown text it does not take, as the game).
    let scene = doc.scene(&vfs).unwrap();
    assert_eq!(scene.world.objects[0].config, [(14, 450)].into());
    // New entries with the label of the catalog, the value as the catalog spells it.
    assert!(
        wld_text(&doc).contains(
            "\t[CONFIG]\r\n\t{\r\n\t\tCONFIG_GUID 14\r\n\t\t{\r\n\t\t\tCONFIG_LABEL\t\"Hit Points\"\r\n\t\t\tCONFIG_ENABLE\tTRUE\r\n\t\t\tCONFIG_VALUE\t\"450\"\r\n\t\t}\r\n\t\tCONFIG_GUID 18\r\n\t\t{\r\n\t\t\tCONFIG_LABEL\t\"Sichtweite\"\r\n\t\t\tCONFIG_ENABLE\tTRUE\r\n\t\t\tCONFIG_VALUE\t\"Mittel\"\r\n\t\t}\r\n\t}\r\n}"
        ),
        "{}",
        wld_text(&doc)
    );

    let doc = reopened(&vfs, &mut doc, "Props_Set");
    assert_eq!(
        shown(&doc, SOLDAT),
        [
            row(14, "Hit Points", Some("450"), Some("120")),
            row(17, "Tragekapazität", None, None),
            row(18, "Sichtweite", Some("Mittel"), Some("Mittel")),
        ]
    );
}

#[test]
fn resetting_a_property_returns_to_the_default_and_keeps_unknown_properties_byte_identical() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open(dir.path());
    let before = wld_text(&doc);
    doc.execute(Command::reset_object_property([MINE], 26))
        .unwrap();

    let scene = doc.scene(&vfs).unwrap();
    assert_eq!(scene.world.objects[1].config, [(99, 7)].into());
    // Only the switch of the reset property changed.
    let expected = before.replacen(
        "\"Ertrag Gold\"\r\n\t\t\tCONFIG_ENABLE\tTRUE",
        "\"Ertrag Gold\"\r\n\t\t\tCONFIG_ENABLE\tFALSE",
        1,
    );
    assert_eq!(wld_text(&doc), expected);

    let doc = reopened(&vfs, &mut doc, "Props_Reset");
    assert_eq!(
        shown(&doc, MINE),
        [
            row(26, "Ertrag Gold", None, Some("3000")),
            row(14, "Hit Points", None, None),
            row(99, "Alt", Some("7"), None),
        ]
    );
}

#[test]
fn setting_the_owner_of_several_objects_is_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open(dir.path());
    let original = files(&doc);
    doc.execute(Command::set_owner([SOLDAT, FAHNE], 8)).unwrap();
    doc.execute(Command::set_owner([MINE], 1)).unwrap();

    let scene = doc.scene(&vfs).unwrap();
    let owners: Vec<Option<i32>> = scene.world.objects.iter().map(|o| o.color).collect();
    assert_eq!(owners, [Some(8), Some(1), Some(8), Some(0)]);
    let reopened = reopened(&vfs, &mut doc, "Props_Owner");
    let owners: Vec<Option<i32>> = reopened.objects().iter().map(|o| o.owner).collect();
    assert_eq!(owners, [Some(8), Some(1), Some(8), Some(0)]);

    assert!(doc.undo());
    assert!(doc.undo());
    assert_eq!(
        files(&doc),
        original
            .iter()
            .map(|(n, b)| (n.replace("props", "Props_Owner"), b.clone()))
            .collect::<Vec<_>>()
    );
}

#[test]
fn undo_of_every_property_command_restores_the_bytes_and_redo_repeats_it() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open(dir.path());
    let commands = [
        Command::set_object_property([SOLDAT, MINE], 14, "900"),
        Command::set_object_property([MINE], 26, "0"),
        Command::reset_object_property([MINE, SOLDAT], 14),
        Command::reset_object_property([MINE], 99),
        Command::set_owner([SOLDAT, MINE, FAHNE], 3),
    ];
    let mut states = vec![files(&doc)];
    for command in commands {
        doc.execute(command.clone())
            .unwrap_or_else(|e| panic!("{command:?}: {e}"));
        states.push(files(&doc));
    }
    for state in states.iter().rev().skip(1) {
        assert!(doc.undo());
        assert_eq!(&files(&doc), state);
    }
    assert!(!doc.is_modified());
    for state in states.iter().skip(1) {
        assert!(doc.redo());
        assert_eq!(&files(&doc), state);
    }
}

#[test]
fn invalid_property_and_owner_commands_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open(dir.path());
    let original = files(&doc);
    let cases = [
        (
            Command::set_object_property([SOLDAT], 26, "5"),
            CommandError::UnknownProperty {
                object: SOLDAT,
                property: 26,
            },
        ),
        // The second object fails: the first stays unchanged too.
        (
            Command::set_object_property([SOLDAT, FAHNE], 14, "5"),
            CommandError::UnknownProperty {
                object: FAHNE,
                property: 14,
            },
        ),
        (
            Command::set_object_property([SOLDAT], 14, "10001"),
            CommandError::InvalidValue {
                property: 14,
                value: "10001".into(),
            },
        ),
        (
            Command::set_object_property([SOLDAT], 14, "viel"),
            CommandError::InvalidValue {
                property: 14,
                value: "viel".into(),
            },
        ),
        (
            Command::set_object_property([SOLDAT], 18, "Hoch"),
            CommandError::InvalidValue {
                property: 18,
                value: "Hoch".into(),
            },
        ),
        // An unknown property is kept, but not set.
        (
            Command::set_object_property([MINE], 99, "8"),
            CommandError::UnknownProperty {
                object: MINE,
                property: 99,
            },
        ),
        (
            Command::reset_object_property([FAHNE], 14),
            CommandError::UnknownProperty {
                object: FAHNE,
                property: 14,
            },
        ),
        (
            Command::set_owner([SOLDAT], 9),
            CommandError::InvalidOwner(9),
        ),
        (
            Command::set_owner([SOLDAT], -1),
            CommandError::InvalidOwner(-1),
        ),
        (
            Command::set_owner([SOLDAT, START], 1),
            CommandError::StartPosition(START),
        ),
        (Command::set_owner([], 1), CommandError::NoObjects),
    ];
    for (command, error) in cases {
        assert_eq!(doc.execute(command.clone()), Err(error), "{command:?}");
        assert_eq!(files(&doc), original);
    }
    assert!(!doc.is_modified());
}

#[test]
fn property_and_owner_commands_are_plain_data_with_a_stable_shape() {
    let cases = [
        (
            Command::set_object_property([ObjectId(3), ObjectId(5)], 14, "500"),
            r#"{"op":"set_object_property","objects":[3,5],"property":14,"value":"500"}"#,
        ),
        (
            Command::reset_object_property([ObjectId(3)], 26),
            r#"{"op":"reset_object_property","objects":[3],"property":26}"#,
        ),
        (
            Command::set_owner([ObjectId(1), ObjectId(2)], 8),
            r#"{"op":"set_owner","objects":[1,2],"owner":8}"#,
        ),
    ];
    for (command, json) in cases {
        assert_eq!(serde_json::to_string(&command).unwrap(), json);
        assert_eq!(serde_json::from_str::<Command>(json).unwrap(), command);
    }
}
