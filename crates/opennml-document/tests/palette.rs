//! Palette and placing at the seam of the document: the palette from the game data, placing objects and setting
//! start positions as commands; the file set is loaded through the memory layer with the level loader of the game,
//! undo restores the bytes (synthetic installation: the edit level of `common` with a project file with folders,
//! `property.ini` and `translate.ini`).

mod common;

use opennml_document::palette::EntryKind;
use opennml_document::{Command, CommandError, Document, NEUTRAL, ObjectId, Origin};
use opennml_rda::Vfs;
use opennml_world::level::{LevelScene, ObjectClass};

/// Project of the edit level with editor folders: the start position for all nations, a crate and a rider of the
/// Spanish, a ship of the English, fish in the neutral nature folder and a type the game does not create (14, no
/// entry in `property.ini`).
const PRJ: &str = "PROJECTFILE V1.08f\r\n\
[OBJECTFOLDER]\r\n{\r\n\tOBJ_FOLDER_NAME \"Alle Voelker\"\r\n\tOBJ_FOLDER_NEUTRAL FALSE\r\n\tOBJ_FOLDER_FOR_ALL TRUE\r\n}\r\n\
[OBJECT]\r\n{\r\n\tOBJ_NAME \"Startpunkt\"\r\n\tOBJ_GUID 4200\r\n\tOBJ_FILENAME \"data\\r3d\\test\\start.rdo\"\r\n\tOBJ_ONWATER 1\r\n}\r\n\
[CLOSE]\r\n\
[OBJECTFOLDER]\r\n{\r\n\tOBJ_FOLDER_NAME \"SPA\"\r\n}\r\n\
[OBJECTFOLDER]\r\n{\r\n\tOBJ_FOLDER_NAME \"Gebaeude\"\r\n}\r\n\
[OBJECT]\r\n{\r\n\tOBJ_NAME \"Kiste\"\r\n\tOBJ_GUID 10\r\n\tOBJ_FILENAME \"data\\r3d\\test\\kiste.rdo\"\r\n}\r\n\
[CLOSE]\r\n\
[OBJECTFOLDER]\r\n{\r\n\tOBJ_FOLDER_NAME \"Einheiten\"\r\n}\r\n\
[OBJECT]\r\n{\r\n\tOBJ_NAME \"Reiter\"\r\n\tOBJ_GUID 15\r\n\tOBJ_FILENAME \"data\\r3d\\test\\Reiter.rdw\"\r\n\tOBJ_YROT 0.5\r\n\tOBJ_RANDOM_ROT 1\r\n}\r\n\
[CLOSE]\r\n\
[CLOSE]\r\n\
[OBJECTFOLDER]\r\n{\r\n\tOBJ_FOLDER_NAME \"ENG\"\r\n}\r\n\
[OBJECTFOLDER]\r\n{\r\n\tOBJ_FOLDER_NAME \"Einheiten\"\r\n}\r\n\
[OBJECT]\r\n{\r\n\tOBJ_NAME \"Schiff\"\r\n\tOBJ_GUID 12\r\n\tOBJ_FILENAME \"data\\r3d\\test\\schiff.rdo\"\r\n\tOBJ_ONWATER 1\r\n}\r\n\
[CLOSE]\r\n\
[CLOSE]\r\n\
[OBJECTFOLDER]\r\n{\r\n\tOBJ_FOLDER_NAME \"Nature\"\r\n\tOBJ_FOLDER_NEUTRAL TRUE\r\n}\r\n\
[OBJECTFOLDER]\r\n{\r\n\tOBJ_FOLDER_NAME \"Fische\"\r\n}\r\n\
[OBJECT]\r\n{\r\n\tOBJ_NAME \"Fische\"\r\n\tOBJ_GUID 3411\r\n\tOBJ_FILENAME \"data\\r3d\\test\\fisch.rdo\"\r\n\tOBJ_ONWATER 1\r\n}\r\n\
[CLOSE]\r\n\
[OBJECT]\r\n{\r\n\tOBJ_NAME \"Ohne\"\r\n\tOBJ_GUID 14\r\n\tOBJ_FILENAME \"data\\r3d\\test\\kiste.rdo\"\r\n}\r\n\
[CLOSE]\r\n\
[TEXTURE]\r\n{\r\n\tTEX_NAME \"Grass\"\r\n\tTEX_GUID 5\r\n\tTEX_FILENAME \"data\\textures\\grass.tga\"\r\n\tTEX_GROUP_ID 1\r\n}\r\n";

const PROPERTY: &str =
    "[OBJECT]\r\nGUID 10\r\nNAME Kiste\r\n[OBJECT]\r\nGUID 12\r\nNAME Schiff\r\n";
/// The rider is created as crate and ship.
const TRANSLATE: &str = "# Reiter\r\n15=10+12\r\n";

/// The edit level of `common` with the project [`PRJ`] and the type data.
fn open() -> (tempfile::TempDir, Vfs, Document) {
    let dir = tempfile::tempdir().unwrap();
    let mut files: Vec<(String, Vec<u8>)> = common::edit_level_files()
        .into_iter()
        .map(|(name, bytes)| (format!("data/levels/edit/{name}"), bytes))
        .collect();
    files.push(("data/projects/edit.prj".into(), PRJ.as_bytes().to_vec()));
    files.push((
        "data/gifcon/property.ini".into(),
        PROPERTY.as_bytes().to_vec(),
    ));
    files.push((
        "data/gifcon/translate.ini".into(),
        TRANSLATE.as_bytes().to_vec(),
    ));
    for model in ["start", "kiste", "reiter", "schiff", "fisch"] {
        files.push((format!("data/r3d/test/{model}.rdo"), b"model".to_vec()));
    }
    let files: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, b)| (p.as_str(), b.clone())).collect();
    let vfs = common::install(dir.path(), &files);
    let doc = Document::open(&vfs, &Origin::Original(common::EDIT_LVL_PATH.into())).unwrap();
    (dir, vfs, doc)
}

/// File set as (name, bytes) pairs.
fn files(doc: &Document) -> Vec<(String, Vec<u8>)> {
    doc.file_set()
        .into_iter()
        .map(|f| (f.name, f.bytes))
        .collect()
}

/// Start position objects of the document as (id, slot).
fn start_positions(doc: &Document) -> Vec<(ObjectId, Option<i32>)> {
    doc.objects()
        .into_iter()
        .filter(|o| o.guid == 4200)
        .map(|o| (o.id, o.owner))
        .collect()
}

fn place(guid: u32, x: f32, z: f32, rotation_y: f32, owner: i32) -> Command {
    Command::PlaceObject {
        guid,
        x,
        z,
        rotation_y,
        owner,
    }
}

fn start(slot: i32, x: f32, z: f32) -> Command {
    Command::SetStartPosition { slot, x, z }
}

/// The placed objects of the scene that the document has as object `id`.
fn placed_object(
    doc: &Document,
    scene: &LevelScene,
    id: ObjectId,
) -> opennml_world::level::PlacedObject {
    let index = doc.object_index(id).unwrap();
    scene
        .objects
        .iter()
        .find(|o| o.index == index)
        .unwrap_or_else(|| panic!("object {id} not in the scene"))
        .clone()
}

#[test]
fn the_palette_holds_the_types_the_game_creates_grouped_by_nation_and_category() {
    let (_dir, _vfs, doc) = open();
    let palette = doc.palette();
    let guids: Vec<u32> = palette.entries().iter().map(|e| e.guid).collect();
    // Without 14 (no entry in `property.ini`); the rider counts (the game creates crate and ship for it).
    let mut sorted = guids.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, [10, 12, 15, 3411, 4200]);

    let crate_ = palette.get(10).unwrap();
    assert_eq!(crate_.name, "Kiste");
    assert_eq!(crate_.kind, EntryKind::Object);
    assert_eq!(crate_.nation.as_deref(), Some("SPA"));
    assert_eq!(crate_.category, "Gebaeude");
    assert!(!crate_.neutral);
    assert_eq!(crate_.model, "data/r3d/test/kiste.rdo");

    let rider = palette.get(15).unwrap();
    assert_eq!(
        (rider.nation.as_deref(), rider.category.as_str()),
        (Some("SPA"), "Einheiten")
    );
    assert_eq!(rider.model, "data/r3d/test/reiter.rdo");
    assert_eq!(rider.default_rotation_y, 0.5);
    assert!(rider.random_rotation);

    let ship = palette.get(12).unwrap();
    assert_eq!(ship.nation.as_deref(), Some("ENG"));
    assert!(ship.on_water);

    let fish = palette.get(3411).unwrap();
    assert_eq!(fish.kind, EntryKind::Ambient);
    assert_eq!(fish.nation, None);
    assert_eq!(fish.category, "Nature/Fische");
    assert!(fish.neutral);

    let start = palette.get(4200).unwrap();
    assert_eq!(start.kind, EntryKind::StartPosition);
    assert_eq!(
        (start.nation.as_deref(), start.category.as_str()),
        (None, "Alle Voelker")
    );

    // Grouped: entries of a nation and category stand together.
    let groups: Vec<(Option<&str>, &str)> = palette
        .entries()
        .iter()
        .map(|e| (e.nation.as_deref(), e.category.as_str()))
        .collect();
    let mut seen = Vec::new();
    for group in &groups {
        if seen.last() != Some(group) {
            assert!(!seen.contains(group), "group {group:?} split: {groups:?}");
            seen.push(*group);
        }
    }
}

#[test]
fn placing_an_object_stands_it_on_the_terrain_and_survives_saving() {
    let (_dir, vfs, mut doc) = open();
    let original = files(&doc);
    doc.execute(place(10, 256.0, 128.0, 1.5, 1)).unwrap();
    let id = doc.last_created().unwrap();
    // The ids of the opened objects are 0-4; a new object gets a new one.
    assert_eq!(id, ObjectId(5));
    let info = doc.object(id).unwrap();
    assert_eq!(info.guid, 10);
    // Terrain height at (256, 128): 10 * 2 + 100 * 1.
    assert_eq!(info.position, [256.0, 120.0, 128.0]);

    let scene = doc.scene(&vfs).unwrap();
    let placed = placed_object(&doc, &scene, id);
    assert_eq!(placed.guid, 10);
    assert_eq!(placed.position.to_array(), [256.0, 120.0, 128.0]);
    assert_eq!(placed.rotation.to_array(), [0.0, 1.5, 0.0]);
    assert_eq!(placed.player, Some(1));
    let after_place = files(&doc);

    assert!(doc.undo());
    assert_eq!(files(&doc), original, "byte-identical after undo");
    assert_eq!(doc.object(id), None);
    assert!(doc.redo());
    assert_eq!(files(&doc), after_place);
    assert_eq!(doc.object(id).unwrap().guid, 10, "redo keeps the id");
    assert_eq!(doc.last_created(), Some(id));

    // Saved and opened again: the object is there.
    doc.save_as(&vfs, "Placed").unwrap();
    let reopened = Document::open(&vfs, &Origin::Own("Placed".into())).unwrap();
    let again = reopened.objects().into_iter().last().unwrap();
    assert_eq!(
        (again.guid, again.position, again.rotation_y, again.owner),
        (10, [256.0, 120.0, 128.0], 1.5, Some(1))
    );
}

#[test]
fn an_id_is_never_given_twice() {
    let (_dir, _vfs, mut doc) = open();
    doc.execute(place(10, 10.0, 10.0, 0.0, 0)).unwrap();
    let first = doc.last_created().unwrap();
    doc.undo();
    doc.execute(place(12, 20.0, 20.0, 0.0, 8)).unwrap();
    let second = doc.last_created().unwrap();
    assert_ne!(first, second);
    assert_eq!(doc.object(second).unwrap().guid, 12);
    // A command that creates nothing: no new object.
    let crate_a = doc.objects()[0].id;
    doc.execute(Command::rotate_objects([(crate_a, 1.0)]))
        .unwrap();
    assert_eq!(doc.last_created(), None);
}

#[test]
fn ambient_effects_are_placed_like_objects() {
    let (_dir, vfs, mut doc) = open();
    let original = files(&doc);
    doc.execute(place(3411, 384.0, 8.0, 0.0, 8)).unwrap();
    let id = doc.last_created().unwrap();
    let scene = doc.scene(&vfs).unwrap();
    let fish = placed_object(&doc, &scene, id);
    assert_eq!(fish.class, ObjectClass::Ambient);
    // Terrain there: 30 + 6.25, below the water level 40.
    assert_eq!(fish.position.to_array(), [384.0, 40.0, 8.0]);
    assert!(doc.undo());
    assert_eq!(files(&doc), original);
}

#[test]
fn a_chosen_type_suggests_its_owner() {
    // Players of the edit level: slot 0 Spanish, slot 1 English.
    let (_dir, _vfs, doc) = open();
    let owner =
        |guid: u32, current: i32| doc.default_owner(doc.palette().get(guid).unwrap(), current);
    // A type of a nation: the current owner if it is a player of that nation, else the first player of it.
    assert_eq!(owner(12, 0), 1);
    assert_eq!(owner(12, NEUTRAL), 1);
    assert_eq!(owner(12, 1), 1);
    assert_eq!(owner(10, 1), 0);
    // Neutral folders and ambient effects: neutral.
    assert_eq!(owner(3411, 0), NEUTRAL);
    // The start position: the current slot if it is one, else the first player's.
    assert_eq!(owner(4200, 5), 5);
    assert_eq!(owner(4200, NEUTRAL), 0);
}

#[test]
fn a_slot_gets_at_most_one_start_position() {
    let (_dir, vfs, mut doc) = open();
    let original = files(&doc);
    let existing = start_positions(&doc);
    assert_eq!(existing.len(), 1);
    let (slot0, _) = existing[0];

    // Slot 0 has one: it moves (height on the terrain, at least the water level).
    doc.execute(start(0, 256.0, 256.0)).unwrap();
    assert_eq!(doc.last_created(), None);
    assert_eq!(start_positions(&doc), [(slot0, Some(0))]);
    let scene = doc.scene(&vfs).unwrap();
    assert_eq!(scene.start_points[&0].to_array(), [256.0, 220.0, 256.0]);
    let moved = files(&doc);

    // Slot 1 has none: one is placed; setting it again moves it.
    doc.execute(start(1, 384.0, 8.0)).unwrap();
    let slot1 = doc.last_created().unwrap();
    assert_eq!(start_positions(&doc), [(slot0, Some(0)), (slot1, Some(1))]);
    let created = files(&doc);
    doc.execute(start(1, 128.0, 128.0)).unwrap();
    assert_eq!(start_positions(&doc), [(slot0, Some(0)), (slot1, Some(1))]);
    let scene = doc.scene(&vfs).unwrap();
    assert_eq!(scene.start_points[&1].to_array(), [128.0, 110.0, 128.0]);

    // Undo step by step, byte-identical; redo creates the start position under its id again.
    assert!(doc.undo());
    assert_eq!(files(&doc), created);
    let scene = doc.scene(&vfs).unwrap();
    // Placed on the water: water level 40.
    assert_eq!(scene.start_points[&1].to_array(), [384.0, 40.0, 8.0]);
    assert!(doc.undo());
    assert_eq!(files(&doc), moved);
    assert!(doc.undo());
    assert_eq!(files(&doc), original);
    assert!(doc.redo() && doc.redo());
    assert_eq!(files(&doc), created);
    assert_eq!(start_positions(&doc), [(slot0, Some(0)), (slot1, Some(1))]);
}

#[test]
fn placing_rejects_what_the_level_cannot_hold() {
    let (_dir, _vfs, mut doc) = open();
    let original = files(&doc);
    let cases = [
        (place(14, 1.0, 1.0, 0.0, 8), CommandError::UnknownType(14)),
        (place(99, 1.0, 1.0, 0.0, 8), CommandError::UnknownType(99)),
        // The start position has its own command (one per slot).
        (
            place(4200, 1.0, 1.0, 0.0, 0),
            CommandError::StartPositionByPlace,
        ),
        (place(10, 1.0, 1.0, 0.0, 9), CommandError::InvalidOwner(9)),
        (place(10, 1.0, 1.0, 0.0, -1), CommandError::InvalidOwner(-1)),
        (place(10, f32::NAN, 1.0, 0.0, 0), CommandError::NotFinite),
        (
            place(10, 1.0, 1.0, f32::INFINITY, 0),
            CommandError::NotFinite,
        ),
        (start(8, 1.0, 1.0), CommandError::InvalidSlot(8)),
        (start(-1, 1.0, 1.0), CommandError::InvalidSlot(-1)),
        (start(0, 1.0, f32::NAN), CommandError::NotFinite),
    ];
    for (command, error) in cases {
        assert_eq!(doc.execute(command.clone()), Err(error), "{command:?}");
        assert_eq!(files(&doc), original);
    }
    assert!(!doc.is_modified());
    assert_eq!(doc.last_created(), None);
}

#[test]
fn placing_commands_are_plain_data_with_a_stable_shape() {
    let cases = [
        (
            place(10, 192.5, 64.0, 1.5, 8),
            r#"{"op":"place_object","guid":10,"x":192.5,"z":64.0,"rotation_y":1.5,"owner":8}"#,
        ),
        (
            start(3, 100.0, 200.0),
            r#"{"op":"set_start_position","slot":3,"x":100.0,"z":200.0}"#,
        ),
    ];
    for (command, json) in cases {
        assert_eq!(serde_json::to_string(&command).unwrap(), json);
        assert_eq!(serde_json::from_str::<Command>(json).unwrap(), command);
    }
}

#[test]
fn the_palette_serializes_for_agents() {
    let (_dir, _vfs, doc) = open();
    let json = serde_json::to_value(doc.palette().get(10).unwrap()).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "guid": 10,
            "name": "Kiste",
            "kind": "object",
            "nation": "SPA",
            "category": "Gebaeude",
            "neutral": false,
            "model": "data/r3d/test/kiste.rdo",
            "on_water": false,
            "default_rotation_y": 0.0,
            "random_rotation": false,
        })
    );
}
