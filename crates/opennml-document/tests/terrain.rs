//! Terrain commands of the editor document at its seam: execute, load the file set through the memory layer with the
//! level loader of the game, check heights, normals and objects; undo and redo (synthetic installation, see
//! `common`).

mod common;

use opennml_document::{Command, CommandError, Document, ObjectId, Origin};
use opennml_formats::hlm::HlmFile;
use opennml_rda::Vfs;
use opennml_world::level::LevelScene;
use opennml_world::terrain::{GridRect, TerrainChange};

/// The edit level (4 x 4 tiles of 128, height `10 x / 128 + 100 z / 128`, water level 40) with one more object: a
/// crate floating at `(192, 200, 192)`, where the terrain is at 165. Path `data/levels/terrain/terrain.lvl`.
fn open_terrain(dir: &std::path::Path) -> (Vfs, Document) {
    let floating = "[OBJECT]\r\n{\r\n\tOBJ_GUID 10\r\n\tOBJ_NAME \"schwebt\"\r\n\tOBJ_POSITION 192 200 192\r\n}\r\n";
    let files: Vec<(String, Vec<u8>)> = common::edit_level_files()
        .into_iter()
        .map(|(name, bytes)| {
            let name = name.replace("edit", "terrain");
            let bytes = if name.ends_with(".wld") {
                [bytes, floating.as_bytes().to_vec()].concat()
            } else {
                bytes
            };
            (format!("data/levels/terrain/{name}"), bytes)
        })
        .chain([
            (
                "data/projects/edit.prj".to_string(),
                common::EDIT_PRJ.as_bytes().to_vec(),
            ),
            ("data/r3d/test/kiste.rdo".to_string(), b"model".to_vec()),
            ("data/r3d/test/schiff.rdo".to_string(), b"model".to_vec()),
        ])
        .collect();
    let extra: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, b)| (p.as_str(), b.clone())).collect();
    let vfs = common::install(dir, &extra);
    let doc = Document::open(
        &vfs,
        &Origin::Original("data/levels/terrain/terrain.lvl".into()),
    )
    .unwrap();
    (vfs, doc)
}

/// File set as (name, bytes) pairs.
fn files(doc: &Document) -> Vec<(String, Vec<u8>)> {
    doc.file_set()
        .into_iter()
        .map(|f| (f.name, f.bytes))
        .collect()
}

/// The `.hlm` of the file set.
fn hlm(doc: &Document) -> HlmFile {
    let bytes = doc
        .file_set()
        .into_iter()
        .find(|f| f.name.ends_with(".hlm"))
        .unwrap()
        .bytes;
    HlmFile::parse(&bytes, 4, 4).unwrap()
}

fn named(doc: &Document, name: &str) -> ObjectId {
    doc.objects()
        .into_iter()
        .find(|o| o.script_name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no object {name}"))
        .id
}

fn position(scene: &LevelScene, name: &str) -> [f32; 3] {
    scene
        .objects
        .iter()
        .find(|o| o.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no placed object {name}"))
        .position
        .to_array()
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

#[test]
fn setting_the_height_in_a_rect_sets_its_grid_points_only() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_terrain(dir.path());
    let before = doc.scene(&vfs).unwrap();
    doc.execute(Command::SetHeightRect {
        rect: [1, 0, 2, 3],
        height: 30.0,
    })
    .unwrap();

    let scene = doc.scene(&vfs).unwrap();
    for z in 0..=4 {
        for x in 0..=4 {
            let height = scene.terrain.vertex(x, z).position.y;
            if (1..=2).contains(&x) && z <= 3 {
                assert_eq!(height, 30.0, "({x}, {z})");
            } else {
                assert_eq!(height, before.terrain.vertex(x, z).position.y, "({x}, {z})");
            }
        }
    }
    // The document's terrain is the terrain of its files: the heights of moved objects follow it.
    assert_eq!(doc.terrain().vertices, scene.terrain.vertices);
    assert!(doc.is_modified());
}

#[test]
fn normals_are_rewritten_around_changed_grid_points_and_other_records_stay() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_terrain(dir.path());
    let original = hlm(&doc);
    doc.execute(Command::SetHeightRect {
        rect: [1, 1, 1, 1],
        height: 500.0,
    })
    .unwrap();

    let written = hlm(&doc);
    let scene = doc.scene(&vfs).unwrap();
    // The normal of a grid point follows the triangles around it: the point itself and the six grid points that
    // share a triangle with it get the normal of the game's formula.
    let around = [(1, 1), (0, 1), (2, 1), (1, 0), (1, 2), (2, 0), (0, 2)];
    for z in 0..=4 {
        for x in 0..=4 {
            let record = written.record(x, z);
            if around.contains(&(x, z)) {
                assert_eq!(
                    record.normal,
                    scene.terrain.vertex(x, z).normal.to_array(),
                    "({x}, {z})"
                );
                assert_ne!(record.normal, original.record(x, z).normal, "({x}, {z})");
            } else {
                assert_eq!(record, original.record(x, z), "({x}, {z})");
            }
        }
    }
    assert_eq!(written.record(1, 1).position, [128.0, 500.0, 128.0]);
}

#[test]
fn objects_on_the_terrain_follow_it_and_the_others_stay() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_terrain(dir.path());
    let before = doc.scene(&vfs).unwrap();
    // Grid points 0-2 in both directions: the tiles under the crate Kiste_A (64, 64), the ship (128, 16) and the
    // floating crate (192, 192).
    doc.execute(Command::SetHeightRect {
        rect: [0, 0, 2, 2],
        height: 30.0,
    })
    .unwrap();

    let scene = doc.scene(&vfs).unwrap();
    // On the terrain: goes along.
    assert_eq!(position(&scene, "kiste_a"), [64.0, 30.0, 64.0]);
    // A type standing on the water stood at the water level (40) and stays there: the terrain below rose to 30.
    assert_eq!(ship(&scene), [128.0, 40.0, 16.0]);
    // Floating above the terrain: stays.
    assert_eq!(position(&scene, "schwebt"), [192.0, 200.0, 192.0]);
    // Outside the changed tiles: stays.
    assert_eq!(position(&scene, "kiste_b"), position(&before, "kiste_b"));

    // On the terrain again: raised above the water level, the ship follows the terrain.
    doc.execute(Command::SetHeightRect {
        rect: [0, 0, 2, 2],
        height: 70.0,
    })
    .unwrap();
    let scene = doc.scene(&vfs).unwrap();
    assert_eq!(ship(&scene), [128.0, 70.0, 16.0]);
    assert_eq!(position(&scene, "kiste_a"), [64.0, 70.0, 64.0]);
}

#[test]
fn undo_restores_terrain_and_objects_byte_identical_and_redo_repeats() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_terrain(dir.path());
    let original = files(&doc);
    let original_terrain = doc.terrain().vertices.clone();
    let command = Command::SetHeightRect {
        rect: [0, 0, 2, 2],
        height: 30.0,
    };
    doc.execute(command.clone()).unwrap();
    let executed = files(&doc);
    assert_eq!(doc.next_undo(), Some(&command));

    assert!(doc.undo());
    assert_eq!(files(&doc), original, "byte-identical after one undo");
    assert!(!doc.undo(), "one step of the history");
    assert!(!doc.is_modified());
    assert_eq!(doc.terrain().vertices, original_terrain);
    let scene = doc.scene(&vfs).unwrap();
    assert_eq!(position(&scene, "kiste_a"), [64.0, 55.0, 64.0]);

    assert!(doc.redo());
    assert_eq!(files(&doc), executed, "redo gives the same files");
    assert_eq!(
        doc.terrain().vertices,
        doc.scene(&vfs).unwrap().terrain.vertices
    );
}

#[test]
fn the_document_reports_terrain_changes_of_commands_undo_and_redo() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_terrain(dir.path());
    assert!(doc.take_terrain_change().is_empty());
    let changed = TerrainChange {
        heights: Some(GridRect::new(1, 0, 2, 3)),
        ..TerrainChange::default()
    };
    doc.execute(Command::SetHeightRect {
        rect: [1, 0, 2, 3],
        height: 30.0,
    })
    .unwrap();
    assert_eq!(doc.take_terrain_change(), changed);
    assert!(doc.take_terrain_change().is_empty(), "taken once");

    // Object commands do not change the terrain.
    let id = named(&doc, "kiste_b");
    doc.execute(Command::move_objects([(id, 400.0, 400.0)]))
        .unwrap();
    assert!(doc.take_terrain_change().is_empty());

    assert!(doc.undo() && doc.undo());
    assert_eq!(doc.take_terrain_change(), changed);
    assert!(doc.redo());
    assert_eq!(doc.take_terrain_change(), changed);
}

#[test]
fn objects_moved_after_a_height_change_stand_on_the_new_terrain() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_terrain(dir.path());
    doc.execute(Command::SetHeightRect {
        rect: [3, 3, 4, 4],
        height: -12.5,
    })
    .unwrap();
    let id = named(&doc, "kiste_a");
    doc.execute(Command::move_objects([(id, 400.0, 420.0)]))
        .unwrap();
    let scene = doc.scene(&vfs).unwrap();
    assert_eq!(position(&scene, "kiste_a"), [400.0, -12.5, 420.0]);
}

#[test]
fn wrong_rects_and_heights_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_terrain(dir.path());
    let original = files(&doc);
    for rect in [[0, 0, 5, 4], [0, 0, 4, 5], [3, 0, 2, 4], [0, 3, 4, 2]] {
        assert_eq!(
            doc.execute(Command::SetHeightRect { rect, height: 1.0 }),
            Err(CommandError::InvalidRect {
                rect,
                max_x: 4,
                max_z: 4
            })
        );
    }
    assert_eq!(
        doc.execute(Command::SetHeightRect {
            rect: [0, 0, 1, 1],
            height: f32::NAN,
        }),
        Err(CommandError::NotFinite)
    );
    // Grid point (0, 0) is at height 0 already: nothing to change, no step of the history.
    assert_eq!(
        doc.execute(Command::SetHeightRect {
            rect: [0, 0, 0, 0],
            height: 0.0,
        }),
        Err(CommandError::NothingToChange)
    );
    assert_eq!(files(&doc), original);
    assert!(doc.next_undo().is_none());
    assert!(doc.take_terrain_change().is_empty());
}

#[test]
fn terrain_commands_are_plain_data_with_a_stable_shape() {
    let command = Command::SetHeightRect {
        rect: [1, 2, 3, 4],
        height: 37.5,
    };
    let json = r#"{"op":"set_height_rect","rect":[1,2,3,4],"height":37.5}"#;
    assert_eq!(serde_json::to_string(&command).unwrap(), json);
    assert_eq!(serde_json::from_str::<Command>(json).unwrap(), command);
}
