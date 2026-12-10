//! Lossless file model of all world files (`.wld`) of the shipped data: byte-identical round trip, the run-time view
//! equals the reader, and edits change only the edited object. Checks the original installation (`NML_GAME_DIR`) and,
//! if present, a second one (`NML_GAME_DIR_SECOND`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use opennml_formats::text::decode_cp1252;
use opennml_formats::wld::{NewObject, WldFile, World, WorldObject, parse_world};
use opennml_rda::testutil::corpus_game_dir;
use opennml_rda::{Vfs, normalize_path};

fn installations() -> Vec<PathBuf> {
    let second = std::env::var_os("NML_GAME_DIR_SECOND")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir());
    corpus_game_dir().into_iter().chain(second).collect()
}

/// `world` without object `index`.
fn without(world: &World, index: usize) -> World {
    let mut world = world.clone();
    world.objects.remove(index);
    world
}

#[test]
fn wld_round_trip_is_byte_identical_and_edits_stay_local() {
    let dirs = installations();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let paths: Vec<String> = vfs
            .files()
            .map(|(_, e)| normalize_path(&e.path))
            .filter(|p| p.starts_with("data/levels/") && p.ends_with(".wld"))
            .collect();
        // 55 levels and two orphaned files.
        assert_eq!(paths.len(), 57, "{}", dir.display());
        for path in &paths {
            let bytes = vfs.read(path).unwrap();
            let file = WldFile::parse(&bytes);
            assert_eq!(
                file.to_bytes(),
                bytes,
                "{path}: round trip not byte-identical"
            );
            let world = parse_world(&decode_cp1252(&bytes)).unwrap();
            assert_eq!(file.runtime().unwrap(), world, "{path}");
            assert_eq!(file.object_count(), world.objects.len(), "{path}");
            for (i, object) in world.objects.iter().enumerate() {
                assert_eq!(&file.object(i).unwrap(), object, "{path}: object {i}");
            }
            check_edits(path, &file, &world);
        }
    }
}

/// Edits on the first object, on the first object with `[CONFIG]` and removing/adding objects.
fn check_edits(path: &str, file: &WldFile, world: &World) {
    check_add(path, file, world);
    if world.objects.is_empty() {
        return;
    }
    // The first object and the first object with [CONFIG] (may be the same).
    let mut edited = file.clone();
    let before = edited.object_block(0).clone();
    edited.set_object_position(0, [64.0, 1.5, 96.25]);
    edited.set_object_rotation_y(0, -0.75);
    edited.set_object_color(0, 5);
    edited
        .set_object_config(0, 14, "123", Some("Hit Points"))
        .unwrap();
    let mut expected = world.clone();
    let object = &mut expected.objects[0];
    object.position = [64.0, 1.5, 96.25];
    object.rotation[1] = -0.75;
    object.color = Some(5);
    object.config.insert(14, 123);
    if let Some(i) = world.objects.iter().position(|o| !o.config.is_empty()) {
        let guid = *world.objects[i].config.keys().next().unwrap();
        edited.reset_object_config(i, guid).unwrap();
        edited.set_object_config(i, 9999, "7", None).unwrap();
        expected.objects[i].config.remove(&guid);
        expected.objects[i].config.insert(9999, 7);
    }
    assert_eq!(edited.runtime().unwrap(), expected, "{path}: edits");
    if let Some(i) = world.objects.iter().position(|o| !o.config.is_empty()) {
        edited.replace_object_block(i, file.object_block(i).clone());
    }
    edited.replace_object_block(0, before);
    assert_eq!(edited.to_bytes(), file.to_bytes(), "{path}: undo");

    if world.objects.len() < 2 {
        return;
    }
    let mut edited = file.clone();
    let last = world.objects.len() - 1;
    let removed = edited.remove_object(last);
    let removed_first = edited.remove_object(0);
    assert_eq!(
        edited.runtime().unwrap(),
        without(&without(world, last), 0),
        "{path}: remove"
    );
    edited.restore_object(removed_first);
    edited.restore_object(removed);
    assert_eq!(edited.to_bytes(), file.to_bytes(), "{path}: restore");
}

fn check_add(path: &str, file: &WldFile, world: &World) {
    let mut edited = file.clone();
    let new = NewObject {
        guid: 3500,
        position: [100.0, 2.0, 300.0],
        rotation_y: 1.25,
        color: 8,
    };
    let index = edited.add_object(&new);
    let mut expected = world.clone();
    expected.objects.push(WorldObject {
        guid: 3500,
        position: [100.0, 2.0, 300.0],
        scale: [1.0; 3],
        rotation: [0.0, 1.25, 0.0],
        color: Some(8),
        name: None,
        config: BTreeMap::new(),
    });
    assert_eq!(index, world.objects.len());
    assert_eq!(edited.runtime().unwrap(), expected, "{path}: add");
    edited.remove_object(index);
    assert_eq!(edited.to_bytes(), file.to_bytes(), "{path}: add undone");
}

/// A new world file ([`WldFile::new`]) written from the values of a shipped level without areas and cameras equals
/// the head of that level's file before its first object byte for byte, wherever that level keeps the layout of the
/// original editor (`BUILD_AREA_NORMAL 0.000000`, every key once, blank lines between the groups).
#[test]
fn a_new_world_file_writes_the_head_of_a_shipped_level() {
    let dirs = installations();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let mut equal = Vec::new();
        for path in level_world_paths(&vfs) {
            let bytes = vfs.read(&path).unwrap();
            let world = WldFile::parse(&bytes).runtime().unwrap();
            if !world.areas.is_empty() || !world.cameras.is_empty() {
                continue;
            }
            let (Some(light), Some(shadow), Some(fog)) = (&world.light, &world.shadow, &world.fog)
            else {
                continue;
            };
            let new = WldFile::new(&world.terrain, light, shadow, fog).to_bytes();
            let head = bytes.len().min(new.len());
            if bytes[..head] == new[..] && bytes[head..].starts_with(b"[OBJECT]") {
                equal.push(path);
            }
        }
        assert!(
            equal
                .iter()
                .any(|p| p.ends_with("[2players]-battlebeach.wld")),
            "{}: {equal:?}",
            dir.display()
        );
        // 15 levels in the German edition, all of them multiplayer maps.
        assert!(equal.len() >= 15, "{}: {equal:?}", dir.display());
    }
}

/// The `.wld` of every level (`.lvl`) of the installation.
fn level_world_paths(vfs: &Vfs) -> Vec<String> {
    vfs.files()
        .map(|(_, e)| normalize_path(&e.path))
        .filter(|p| p.starts_with("data/levels/") && p.ends_with(".lvl"))
        .map(|p| format!("{}.wld", p.trim_end_matches(".lvl")))
        .collect()
}
