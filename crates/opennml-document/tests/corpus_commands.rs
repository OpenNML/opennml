//! Commands on the shipped levels: the height rule of moved objects against the objects of the original levels, and
//! commands on every level, undone to byte-identical files and redone. Checks the first installation and, if set,
//! the second one (`NML_GAME_DIR_SECOND`).

use std::path::PathBuf;

use opennml_document::{Command, Document, ObjectId, Origin};
use opennml_rda::Vfs;
use opennml_rda::testutil::corpus_game_dir;
use opennml_world::level::level_paths;

/// Installations to check: `NML_GAME_DIR` and `NML_GAME_DIR_SECOND`.
fn installations() -> Vec<PathBuf> {
    let second = std::env::var_os("NML_GAME_DIR_SECOND")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir());
    corpus_game_dir().into_iter().chain(second).collect()
}

fn open(vfs: &Vfs, lvl: &str) -> Document {
    Document::open(vfs, &Origin::Original(lvl.to_string()))
        .unwrap_or_else(|e| panic!("{lvl}: {e:#}"))
}

#[test]
fn the_height_rule_gives_the_heights_of_the_original_objects() {
    let dirs = installations();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let (mut objects, mut other) = (0, Vec::new());
        for lvl in level_paths(&vfs) {
            let doc = open(&vfs, &lvl);
            for object in doc.objects() {
                let [x, y, z] = object.position;
                let height = doc.ground_height(object.guid, x, z);
                objects += 1;
                if (height - y).abs() >= 0.5 {
                    other.push(format!(
                        "{lvl} {} type {}: {y} != {height}",
                        object.id, object.guid
                    ));
                }
            }
        }
        eprintln!(
            "{}: {objects} objects, {} other heights",
            dir.display(),
            other.len()
        );
        for line in &other {
            eprintln!("  {line}");
        }
        // As the format notes measure: all but 2 objects stand on the terrain or, standing on the water, at the
        // water level.
        assert_eq!(other.len(), 2, "{}", dir.display());
    }
}

/// File set as (name, bytes) pairs.
fn files(doc: &Document) -> Vec<(String, Vec<u8>)> {
    doc.file_set()
        .into_iter()
        .map(|f| (f.name, f.bytes))
        .collect()
}

#[test]
fn commands_on_every_level_load_and_undo_to_the_original_bytes() {
    let dirs = installations();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let mut edited = 0;
        for lvl in level_paths(&vfs) {
            let mut doc = open(&vfs, &lvl);
            let objects = doc.objects();
            if objects.len() < 6 {
                continue;
            }
            let original = files(&doc);
            let ids: Vec<ObjectId> = objects.iter().map(|o| o.id).collect();
            let (first, middle, last) = (ids[0], ids[ids.len() / 2], ids[ids.len() - 1]);
            // Deleted: the first named object if there is one (its script name must go with it).
            let named = objects.iter().find(|o| o.script_name.is_some());
            let deleted: Vec<ObjectId> = [ids[1], ids[ids.len() - 2]]
                .into_iter()
                .chain(named.map(|o| o.id))
                .filter(|id| ![first, middle, last].contains(id))
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            let moved: Vec<(ObjectId, f32, f32)> = [first, middle, last]
                .iter()
                .map(|&id| {
                    let [x, _, z] = doc.object(id).unwrap().position;
                    (id, x + 64.0, z + 32.5)
                })
                .collect();
            let commands = [
                Command::move_objects(moved.clone()),
                Command::rotate_objects([(first, 1.0), (last, -0.5)]),
                Command::delete_objects(deleted.clone()),
            ];
            let mut states = vec![original.clone()];
            for command in commands {
                doc.execute(command)
                    .unwrap_or_else(|e| panic!("{lvl}: {e}"));
                states.push(files(&doc));
            }

            // The level loader reads the edited file set.
            let scene = doc.scene(&vfs).unwrap_or_else(|e| panic!("{lvl}: {e:#}"));
            for &(id, x, z) in &moved {
                let object = doc.object(id).unwrap();
                // The file keeps 6 decimals.
                let expected = [x, doc.ground_height(object.guid, x, z), z];
                let close = object
                    .position
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| (a - b).abs() < 1e-3);
                assert!(close, "{lvl} {id}: {:?} != {expected:?}", object.position);
            }
            assert_eq!(doc.objects().len(), objects.len() - deleted.len(), "{lvl}");
            if let Some(name) = named.and_then(|o| o.script_name.as_ref())
                && deleted.contains(&named.unwrap().id)
                && objects
                    .iter()
                    .filter(|o| o.script_name.as_ref() == Some(name))
                    .count()
                    == 1
            {
                assert!(!doc.script_names().contains(name), "{lvl}: {name}");
                assert!(
                    scene.objects.iter().all(|o| o.name.as_ref() != Some(name)),
                    "{lvl}: {name}"
                );
            }

            while doc.undo() {}
            assert!(
                files(&doc) == original,
                "{lvl}: not byte-identical after undo"
            );
            assert!(!doc.is_modified(), "{lvl}");
            for state in &states[1..] {
                assert!(doc.redo(), "{lvl}");
                assert!(&files(&doc) == state, "{lvl}: redo differs");
            }
            edited += 1;
        }
        eprintln!("{}: {edited} levels edited", dir.display());
        assert!(edited >= 50, "{}: {edited}", dir.display());
    }
}
