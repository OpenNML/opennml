//! Property catalog against the shipped levels: every `[CONFIG]` property of every object of the original levels is
//! in the catalog of the object's type (property file of its folder in the project file), with the label the level
//! writes, and the object shows no property outside the catalog. Checks the first installation and, if set, the
//! second one (`NML_GAME_DIR_SECOND`).

use std::path::PathBuf;

use opennml_document::{Document, Origin};
use opennml_formats::wld::WldFile;
use opennml_rda::Vfs;
use opennml_rda::testutil::corpus_game_dir;
use opennml_world::level::level_paths;

/// Second installation (other edition): `NML_GAME_DIR_SECOND`.
fn second_game_dir() -> Option<PathBuf> {
    std::env::var_os("NML_GAME_DIR_SECOND")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir())
}

/// Counts of one installation.
#[derive(Debug, Default, PartialEq)]
struct Counts {
    /// Objects with a `[CONFIG]` entry.
    objects: usize,
    /// `CONFIG_GUID` entries.
    entries: usize,
}

fn check_installation(vfs: &Vfs) -> Counts {
    let mut counts = Counts::default();
    for lvl in level_paths(vfs) {
        let doc = Document::open(vfs, &Origin::Original(lvl.clone()))
            .unwrap_or_else(|e| panic!("{lvl}: {e:#}"));
        let catalog = doc.catalog();
        let wld_path = lvl.replace(".lvl", ".wld");
        let wld = WldFile::parse(&vfs.read(&wld_path).unwrap());
        for object in doc.objects() {
            let index = doc.object_index(object.id).unwrap();
            let entries = wld.object_block(index).config_entries();
            for entry in &entries {
                let def = catalog
                    .property(object.guid, entry.guid)
                    .unwrap_or_else(|| {
                        panic!(
                            "{lvl}: object {} (type {}, {:?}): property {} not in the catalog",
                            object.id,
                            object.guid,
                            catalog.config_file(object.guid),
                            entry.guid
                        )
                    });
                if let Some(label) = &entry.label {
                    assert_eq!(label, &def.label, "{lvl}: object {}", object.id);
                }
            }
            let shown = doc.object_properties(object.id).unwrap();
            assert!(
                shown.iter().all(|p| p.kind.is_some()),
                "{lvl}: object {}",
                object.id
            );
            counts.objects += usize::from(!entries.is_empty());
            counts.entries += entries.len();
        }
    }
    counts
}

#[test]
fn every_config_property_of_the_original_levels_is_in_the_catalog() {
    let dirs: Vec<PathBuf> = corpus_game_dir()
        .into_iter()
        .chain(second_game_dir())
        .collect();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        // Measured in both editions: 606 objects with 2 424 entries (properties 14, 24, 25, 26 of resources).
        let expected = Counts {
            objects: 606,
            entries: 2424,
        };
        assert_eq!(check_installation(&vfs), expected, "{}", dir.display());
    }
}
