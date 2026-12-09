//! The palette and placing on the shipped levels: every type of the original levels is in the palette, and placing
//! an object, an ambient effect and start positions on every level loads and undoes to the original bytes. Checks the
//! first installation and, if set, the second one (`NML_GAME_DIR_SECOND`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use opennml_document::{Command, Document, EntryKind, Origin};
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

/// File set as (name, bytes) pairs.
fn files(doc: &Document) -> Vec<(String, Vec<u8>)> {
    doc.file_set()
        .into_iter()
        .map(|f| (f.name, f.bytes))
        .collect()
}

#[test]
fn every_type_of_the_original_levels_is_in_the_palette() {
    let dirs = installations();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let (mut levels, mut objects) = (0, 0);
        // Types of the levels the palette does not hold, with the number of objects.
        let mut missing: BTreeMap<u32, usize> = BTreeMap::new();
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        let mut entries = 0;
        for lvl in level_paths(&vfs) {
            let doc = open(&vfs, &lvl);
            let palette = doc.palette();
            entries = palette.entries().len();
            for object in doc.objects() {
                objects += 1;
                if palette.get(object.guid).is_none() {
                    *missing.entry(object.guid).or_default() += 1;
                }
            }
            levels += 1;
        }
        // All levels use the same project file, so they have the same palette.
        let doc = open(&vfs, &level_paths(&vfs)[0]);
        for entry in doc.palette().entries() {
            *kinds.entry(format!("{:?}", entry.kind)).or_default() += 1;
        }
        eprintln!(
            "{}: {levels} levels, {objects} objects, palette {entries} types {kinds:?}, not in the palette {missing:?}",
            dir.display()
        );
        assert_eq!(levels, 55, "{}", dir.display());
        // Start position and the five ambient effects (surf 4104-4106, fish, eagle) are in it.
        assert_eq!(kinds["StartPosition"], 1);
        assert_eq!(kinds["Ambient"], 5);
        // Only types the game does not create are left out: the project types 0 (a barrel) and 1 (a rock) have no
        // entry in `property.ini` (the barrel's entry there is 4207); the game skips these objects.
        assert_eq!(
            missing.keys().copied().collect::<BTreeSet<_>>(),
            BTreeSet::from([0, 1]),
            "{}",
            dir.display()
        );
    }
}

#[test]
fn placing_on_every_level_loads_and_undoes_to_the_original_bytes() {
    let dirs = installations();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let (mut placed, mut created) = (0, 0);
        for lvl in level_paths(&vfs) {
            let mut doc = open(&vfs, &lvl);
            let original = files(&doc);
            let scene = doc.scene(&vfs).unwrap_or_else(|e| panic!("{lvl}: {e:#}"));
            let terrain = &scene.world.terrain;
            let (cx, cz) = (terrain.width() / 2.0, terrain.depth() / 2.0);
            let palette = doc.palette();
            let object = palette
                .entries()
                .iter()
                .find(|e| e.kind == EntryKind::Object)
                .unwrap()
                .guid;
            let surf = palette.get(4104).expect("surf in the palette").guid;
            // A slot without start position if there is one (8-player maps have all): it gets one.
            let free_slot = opennml_document::owner::SLOTS
                .clone()
                .find(|slot| !scene.start_points.contains_key(slot))
                .unwrap_or(opennml_document::owner::LAST_SLOT);
            let commands = [
                Command::PlaceObject {
                    guid: object,
                    x: cx,
                    z: cz,
                    rotation_y: 0.5,
                    owner: 8,
                },
                Command::PlaceObject {
                    guid: surf,
                    x: cx + 100.0,
                    z: cz,
                    rotation_y: 0.0,
                    owner: 8,
                },
                Command::SetStartPosition {
                    slot: free_slot,
                    x: cx,
                    z: cz + 200.0,
                },
            ];
            let mut states = vec![original.clone()];
            for command in commands {
                doc.execute(command)
                    .unwrap_or_else(|e| panic!("{lvl}: {e}"));
                states.push(files(&doc));
            }
            let start_count = |doc: &Document| {
                doc.objects()
                    .iter()
                    .filter(|o| o.guid == 4200 && o.owner == Some(free_slot))
                    .count()
            };
            let before = {
                let mut doc = doc.clone();
                while doc.undo() {}
                start_count(&doc)
            };
            created += usize::from(before == 0);
            // Setting it again moves it.
            doc.execute(Command::SetStartPosition {
                slot: free_slot,
                x: cx + 50.0,
                z: cz + 200.0,
            })
            .unwrap();
            states.push(files(&doc));
            assert_eq!(start_count(&doc), before.max(1), "{lvl}");

            let scene = doc.scene(&vfs).unwrap_or_else(|e| panic!("{lvl}: {e:#}"));
            assert_eq!(
                scene.start_points[&free_slot].x,
                cx + 50.0,
                "{lvl}: start position"
            );
            assert!(
                scene.objects.iter().any(|o| o.guid == object),
                "{lvl}: placed object"
            );
            assert!(
                scene.objects.iter().any(|o| o.guid == surf),
                "{lvl}: placed surf"
            );

            while doc.undo() {}
            assert!(
                files(&doc) == original,
                "{lvl}: not byte-identical after undo"
            );
            for state in &states[1..] {
                assert!(doc.redo(), "{lvl}");
                assert!(&files(&doc) == state, "{lvl}: redo differs");
            }
            placed += 1;
        }
        eprintln!(
            "{}: placed on {placed} levels, {created} with a new start position",
            dir.display()
        );
        assert_eq!(placed, 55, "{}", dir.display());
        assert!(created >= 40, "{}: {created}", dir.display());
    }
}
