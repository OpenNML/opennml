//! Commands of the editor document at its seam: execute, load the file set through the memory layer with the
//! level loader of the game, check the scene; undo and redo (synthetic installation, see `common`).

mod common;

use opennml_document::{Command, CommandError, Document, ObjectId, Origin};
use opennml_rda::Vfs;
use opennml_world::level::{LevelScene, PlacedObject};

fn open_edit(dir: &std::path::Path) -> (Vfs, Document) {
    let vfs = common::install_edit(dir);
    let doc = Document::open(&vfs, &Origin::Original(common::EDIT_LVL_PATH.into())).unwrap();
    (vfs, doc)
}

/// File set as (name, bytes) pairs.
fn files(doc: &Document) -> Vec<(String, Vec<u8>)> {
    doc.file_set()
        .into_iter()
        .map(|f| (f.name, f.bytes))
        .collect()
}

/// Id of the object with script name `name`.
fn named(doc: &Document, name: &str) -> ObjectId {
    doc.objects()
        .into_iter()
        .find(|o| o.script_name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no object {name}"))
        .id
}

/// The placed object of the scene with script name `name`.
fn placed<'a>(scene: &'a LevelScene, name: &str) -> &'a PlacedObject {
    scene
        .objects
        .iter()
        .find(|o| o.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no placed object {name}"))
}

#[test]
fn moving_an_object_sets_it_on_the_terrain() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_edit(dir.path());
    let id = named(&doc, "kiste_a");
    doc.execute(Command::move_objects([(id, 192.0, 64.0)]))
        .unwrap();

    let scene = doc.scene(&vfs).unwrap();
    let kiste = placed(&scene, "kiste_a");
    // Terrain height at (192, 64): 10 * 1.5 + 100 * 0.5.
    assert_eq!(kiste.position.to_array(), [192.0, 65.0, 64.0]);
    // Rotation and owner stay.
    assert_eq!(kiste.rotation.to_array(), [0.1, 0.5, 0.2]);
    assert_eq!(kiste.player, Some(0));
    assert!(doc.is_modified());
}

#[test]
fn moving_several_objects_is_one_step_and_undo_restores_the_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_edit(dir.path());
    let original = files(&doc);
    let (a, b) = (named(&doc, "kiste_a"), named(&doc, "kiste_b"));
    doc.execute(Command::move_objects([
        (a, 256.0, 128.0),
        (b, 384.0, 256.0),
    ]))
    .unwrap();

    let scene = doc.scene(&vfs).unwrap();
    // 10 * 2 + 100 * 1 and 10 * 3 + 100 * 2.
    assert_eq!(
        placed(&scene, "kiste_a").position.to_array(),
        [256.0, 120.0, 128.0]
    );
    assert_eq!(
        placed(&scene, "kiste_b").position.to_array(),
        [384.0, 230.0, 256.0]
    );

    assert!(doc.undo());
    assert_eq!(files(&doc), original, "byte-identical after one undo");
    assert!(!doc.undo(), "both objects were one step");
    assert!(!doc.is_modified());
}

#[test]
fn a_type_on_the_water_stays_at_least_at_the_water_level() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_edit(dir.path());
    let ship = doc.objects().into_iter().find(|o| o.guid == 12).unwrap().id;
    doc.execute(Command::move_objects([(ship, 384.0, 8.0)]))
        .unwrap();
    let scene = doc.scene(&vfs).unwrap();
    let placed = scene.objects.iter().find(|o| o.guid == 12).unwrap();
    // Terrain there: 30 + 6.25, below the water level 40.
    assert_eq!(placed.position.to_array(), [384.0, 40.0, 8.0]);

    // On land it stands on the terrain: 10 * 2 + 100 * 2.
    doc.execute(Command::move_objects([(ship, 256.0, 256.0)]))
        .unwrap();
    let scene = doc.scene(&vfs).unwrap();
    let placed = scene.objects.iter().find(|o| o.guid == 12).unwrap();
    assert_eq!(placed.position.to_array(), [256.0, 220.0, 256.0]);
}

#[test]
fn rotating_turns_about_the_vertical_axis_only() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_edit(dir.path());
    let original = files(&doc);
    let a = named(&doc, "kiste_a");
    let scaled = doc.objects()[1].id;
    doc.execute(Command::rotate_objects([(a, 1.25), (scaled, -2.0)]))
        .unwrap();

    let scene = doc.scene(&vfs).unwrap();
    let kiste = placed(&scene, "kiste_a");
    assert_eq!(kiste.rotation.to_array(), [0.1, 1.25, 0.2]);
    assert_eq!(kiste.position.to_array(), [64.0, 55.0, 64.0]);
    let other = scene.objects.iter().find(|o| o.index == 1).unwrap();
    assert_eq!(other.rotation.to_array(), [0.0, -2.0, 0.0]);
    // The scale stays: the world matrix still scales by 2.
    let x_axis = other.transform.matrix3.x_axis;
    assert!((x_axis.length() - 2.0).abs() < 1e-5, "{x_axis}");

    assert!(doc.undo());
    assert_eq!(files(&doc), original);
}

#[test]
fn rotating_about_a_center_moves_the_objects_on_the_terrain_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_edit(dir.path());
    let original = files(&doc);
    let before = doc.scene(&vfs).unwrap();
    let (a, b) = (named(&doc, "kiste_a"), named(&doc, "kiste_b"));
    // A group turned about its center: each object gets a new rotation and a new ground position; an object
    // without a position (here `b`) keeps its place.
    doc.execute(Command::rotate_objects_to([
        (a, 1.25, Some([192.0, 64.0])),
        (b, 0.5, None),
    ]))
    .unwrap();

    let scene = doc.scene(&vfs).unwrap();
    let kiste = placed(&scene, "kiste_a");
    assert_eq!(kiste.rotation.to_array(), [0.1, 1.25, 0.2]);
    // Terrain height at (192, 64): 10 * 1.5 + 100 * 0.5.
    assert_eq!(kiste.position.to_array(), [192.0, 65.0, 64.0]);
    assert_eq!(
        placed(&scene, "kiste_b").position,
        placed(&before, "kiste_b").position
    );
    assert_eq!(placed(&scene, "kiste_b").rotation.y, 0.5);

    assert!(doc.undo());
    assert_eq!(files(&doc), original, "byte-identical after one undo");
    assert!(!doc.undo(), "turn and move were one step");
}

#[test]
fn deleting_objects_takes_their_script_names_along_in_every_state() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_edit(dir.path());
    let original = files(&doc);
    let (a, b) = (named(&doc, "kiste_a"), named(&doc, "kiste_b"));
    let names = |doc: &Document| doc.script_names().into_iter().collect::<Vec<_>>();
    let scene_names = |doc: &Document| -> Vec<String> {
        let scene = doc.scene(&vfs).unwrap();
        scene
            .objects
            .iter()
            .filter_map(|o| o.name.clone())
            .collect()
    };
    let wld_has = |doc: &Document, name: &str| {
        let wld = &doc.file_set()[1];
        String::from_utf8_lossy(&wld.bytes).contains(name)
    };
    assert_eq!(names(&doc), ["kiste_a", "kiste_b"]);

    doc.execute(Command::delete_objects([b, a])).unwrap();
    assert_eq!(names(&doc), Vec::<String>::new());
    assert_eq!(scene_names(&doc), Vec::<String>::new());
    assert!(!wld_has(&doc, "Kiste_A") && !wld_has(&doc, "kiste_b"));
    assert_eq!(doc.object(a), None);
    let scene = doc.scene(&vfs).unwrap();
    // Left: the scaled crate and the ship (the start position is no placed object).
    assert_eq!(scene.objects.len(), 2);
    assert_eq!(scene.start_points.len(), 1);

    assert!(doc.undo());
    assert_eq!(files(&doc), original, "byte-identical after undo");
    assert_eq!(names(&doc), ["kiste_a", "kiste_b"]);
    assert_eq!(scene_names(&doc), ["kiste_a", "kiste_b"]);
    // The objects come back under their ids.
    assert_eq!(
        doc.object(a).unwrap().script_name.as_deref(),
        Some("kiste_a")
    );
    assert_eq!(
        doc.object(b).unwrap().script_name.as_deref(),
        Some("kiste_b")
    );

    assert!(doc.redo());
    assert_eq!(names(&doc), Vec::<String>::new());
    assert_eq!(scene_names(&doc), Vec::<String>::new());

    // Undo, then a new command: the deletion cannot be redone, the names stay.
    assert!(doc.undo());
    let ship = doc.objects().into_iter().find(|o| o.guid == 12).unwrap().id;
    doc.execute(Command::move_objects([(ship, 300.0, 10.0)]))
        .unwrap();
    assert!(!doc.redo());
    assert_eq!(names(&doc), ["kiste_a", "kiste_b"]);
}

#[test]
fn undoing_every_command_restores_the_bytes_and_redo_repeats_them() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_edit(dir.path());
    let original = files(&doc);
    let ids: Vec<ObjectId> = doc.objects().iter().map(|o| o.id).collect();
    let commands = [
        Command::move_objects([(ids[0], 10.5, 20.25), (ids[2], 500.0, 3.0)]),
        Command::delete_objects([ids[1]]),
        Command::rotate_objects([(ids[4], 0.75), (ids[0], 6.0)]),
        Command::move_objects([(ids[4], 1.0, 1.0)]),
        Command::delete_objects([ids[0], ids[3], ids[4]]),
    ];
    let mut states = vec![original.clone()];
    for command in commands {
        doc.execute(command).unwrap();
        states.push(files(&doc));
        doc.scene(&vfs).unwrap();
    }
    assert_eq!(doc.objects().len(), 1);
    for state in states.iter().rev().skip(1) {
        assert!(doc.undo());
        assert_eq!(&files(&doc), state);
    }
    assert!(!doc.undo());
    assert_eq!(files(&doc), original);
    for state in &states[1..] {
        assert!(doc.redo());
        assert_eq!(&files(&doc), state);
    }
    assert!(!doc.redo());
}

#[test]
fn undo_back_to_the_saved_state_is_unmodified() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_edit(dir.path());
    let a = named(&doc, "kiste_a");
    assert!(!doc.is_modified());
    doc.execute(Command::rotate_objects([(a, 1.0)])).unwrap();
    assert!(doc.is_modified());
    doc.save_as(&vfs, "Saved").unwrap();
    assert!(!doc.is_modified());

    doc.execute(Command::rotate_objects([(a, 2.0)])).unwrap();
    assert!(doc.is_modified());
    doc.undo();
    assert!(!doc.is_modified(), "back at the saved state");
    doc.undo();
    assert!(doc.is_modified(), "before the saved state");
    doc.redo();
    assert!(!doc.is_modified());

    // A new command after undo is a new state, even if it does the same.
    doc.undo();
    doc.execute(Command::rotate_objects([(a, 1.0)])).unwrap();
    assert!(doc.is_modified());
}

#[test]
fn an_invalid_command_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_edit(dir.path());
    let original = files(&doc);
    let a = named(&doc, "kiste_a");
    let cases = [
        (Command::delete_objects([]), CommandError::NoObjects),
        (
            Command::delete_objects([a, ObjectId(99)]),
            CommandError::UnknownObject(ObjectId(99)),
        ),
        (
            Command::move_objects([(a, 1.0, 1.0), (a, 2.0, 2.0)]),
            CommandError::DuplicateObject(a),
        ),
        (
            Command::move_objects([(a, f32::NAN, 1.0)]),
            CommandError::NotFinite,
        ),
        (
            Command::rotate_objects([(a, f32::INFINITY)]),
            CommandError::NotFinite,
        ),
        (
            Command::rotate_objects_to([(a, 1.0, Some([f32::NAN, 1.0]))]),
            CommandError::NotFinite,
        ),
    ];
    for (command, error) in cases {
        assert_eq!(doc.execute(command.clone()), Err(error), "{command:?}");
        assert_eq!(files(&doc), original);
    }
    assert!(!doc.is_modified());
    assert_eq!(doc.next_undo(), None);
}

#[test]
fn duplicating_copies_the_objects_without_their_script_names_and_survives_saving() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_edit(dir.path());
    let original = files(&doc);
    let (a, b) = (named(&doc, "kiste_a"), named(&doc, "kiste_b"));
    let scaled = doc.objects()[1].id;
    doc.execute(Command::duplicate_objects([a, scaled, b], 16.0, 32.0))
        .unwrap();

    // The ids of the opened objects are 0-4; the copies get new ones in the order of the command.
    let copies = doc.last_created_objects().to_vec();
    assert_eq!(copies, [ObjectId(5), ObjectId(6), ObjectId(7)]);
    assert_eq!(doc.last_created(), Some(ObjectId(7)));
    assert_eq!(doc.objects().len(), 8);
    // The originals stay where they are.
    assert_eq!(doc.object(a).unwrap().position, [64.0, 55.0, 64.0]);
    let after = files(&doc);

    // One step: undo is byte-identical, redo gives the copies the same ids again.
    assert!(doc.undo());
    assert_eq!(files(&doc), original, "byte-identical after one undo");
    assert_eq!(doc.object(copies[0]), None);
    assert!(doc.redo());
    assert_eq!(files(&doc), after);
    assert_eq!(doc.last_created_objects(), copies);

    // Saved and opened again through the user levels folder: the copies follow the originals in file order.
    doc.save_as(&vfs, "Duplicated").unwrap();
    let reopened = Document::open(&vfs, &Origin::Own("Duplicated".into())).unwrap();
    let world = reopened.scene(&vfs).unwrap().world;
    assert_eq!(world.objects.len(), 8);
    let (kiste_a, scaled_copy, kiste_b) = (&world.objects[5], &world.objects[6], &world.objects[7]);
    // Type, owner, all three rotations, scale and properties are copied; the height follows the terrain at the new
    // ground position (10 x / 128 + 100 z / 128).
    assert_eq!(kiste_a.guid, 10);
    assert_eq!(kiste_a.position, [80.0, 81.25, 96.0]);
    assert_eq!(kiste_a.rotation, [0.1, 0.5, 0.2]);
    assert_eq!(kiste_a.color, Some(0));
    assert_eq!(scaled_copy.position, [336.0, 301.25, 352.0]);
    assert_eq!(scaled_copy.scale, [2.0, 2.0, 2.0]);
    assert_eq!(scaled_copy.color, Some(1));
    assert_eq!(kiste_b.position, [464.0, 411.25, 480.0]);
    assert_eq!(kiste_b.config, [(101, 50)].into());
    // No copy takes a script name along: the level script still finds each name once.
    assert!(
        world.objects[5..].iter().all(|o| o.name.is_none()),
        "{:?}",
        &world.objects[5..]
    );
    assert_eq!(
        reopened.script_names().into_iter().collect::<Vec<_>>(),
        ["kiste_a", "kiste_b"]
    );
}

#[test]
fn duplicating_rejects_start_positions_and_invalid_lists() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_edit(dir.path());
    let original = files(&doc);
    let a = named(&doc, "kiste_a");
    let start = doc
        .objects()
        .into_iter()
        .find(|o| o.guid == opennml_document::START_POSITION_GUID)
        .unwrap()
        .id;
    let cases = [
        // A slot keeps at most one start position.
        (
            Command::duplicate_objects([a, start], 16.0, 16.0),
            CommandError::DuplicateStartPosition(start),
        ),
        (
            Command::duplicate_objects([], 16.0, 16.0),
            CommandError::NoObjects,
        ),
        (
            Command::duplicate_objects([ObjectId(99)], 16.0, 16.0),
            CommandError::UnknownObject(ObjectId(99)),
        ),
        (
            Command::duplicate_objects([a, a], 16.0, 16.0),
            CommandError::DuplicateObject(a),
        ),
        (
            Command::duplicate_objects([a], f32::NAN, 16.0),
            CommandError::NotFinite,
        ),
    ];
    for (command, error) in cases {
        assert_eq!(doc.execute(command.clone()), Err(error), "{command:?}");
        assert_eq!(files(&doc), original);
    }
    assert!(!doc.is_modified());
    assert_eq!(doc.last_created_objects(), []);
}

#[test]
fn commands_are_plain_data_with_a_stable_shape() {
    let cases = [
        (
            Command::move_objects([(ObjectId(3), 192.5, 64.0)]),
            r#"{"op":"move_objects","objects":[{"id":3,"x":192.5,"z":64.0}]}"#,
        ),
        (
            Command::rotate_objects([(ObjectId(0), 1.5), (ObjectId(7), -0.25)]),
            r#"{"op":"rotate_objects","objects":[{"id":0,"rotation_y":1.5},{"id":7,"rotation_y":-0.25}]}"#,
        ),
        (
            Command::rotate_objects_to([
                (ObjectId(2), 0.5, Some([96.0, 32.5])),
                (ObjectId(5), 1.0, None),
            ]),
            r#"{"op":"rotate_objects","objects":[{"id":2,"rotation_y":0.5,"position":[96.0,32.5]},{"id":5,"rotation_y":1.0}]}"#,
        ),
        (
            Command::delete_objects([ObjectId(4), ObjectId(1)]),
            r#"{"op":"delete_objects","objects":[4,1]}"#,
        ),
        (
            Command::duplicate_objects([ObjectId(4), ObjectId(1)], 16.0, -8.5),
            r#"{"op":"duplicate_objects","objects":[4,1],"dx":16.0,"dz":-8.5}"#,
        ),
    ];
    for (command, json) in cases {
        assert_eq!(serde_json::to_string(&command).unwrap(), json);
        assert_eq!(serde_json::from_str::<Command>(json).unwrap(), command);
    }
}
