//! Terrain commands on the shipped levels: objects on the terrain follow it, undo and saving give the original files
//! byte for byte. Checks the first installation and, if set, the second one (`NML_GAME_DIR_SECOND`).

use std::path::PathBuf;

use opennml_document::{Command, Document, Origin};
use opennml_rda::Vfs;
use opennml_rda::testutil::corpus_game_dir;
use opennml_world::level::level_paths;

fn installations() -> Vec<PathBuf> {
    let second = std::env::var_os("NML_GAME_DIR_SECOND")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir());
    corpus_game_dir().into_iter().chain(second).collect()
}

#[test]
fn a_height_rect_on_every_level_moves_the_objects_on_the_terrain_and_undoes_to_the_original_files()
{
    let dirs = installations();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let user = tempfile::tempdir().unwrap();
        let mut vfs = Vfs::open_game_dir(&dir).unwrap();
        vfs.mount_user_levels(user.path().to_path_buf());
        let (mut levels, mut followed) = (0, 0);
        for lvl in level_paths(&vfs) {
            let mut doc = Document::open(&vfs, &Origin::Original(lvl.clone()))
                .unwrap_or_else(|e| panic!("{lvl}: {e:#}"));
            let original: Vec<Vec<u8>> = doc.file_set().into_iter().map(|f| f.bytes).collect();
            let objects = doc.objects();
            let on_ground = |doc: &Document, o: &opennml_document::ObjectInfo| {
                let [x, y, z] = o.position;
                (y - doc.ground_height(o.guid, x, z)).abs() < 0.5
            };
            let was_on_ground: Vec<bool> = objects.iter().map(|o| on_ground(&doc, o)).collect();

            // A square of 25 x 25 grid points around the middle, raised to 5 above the water level: a shore where
            // the terrain was below the water.
            let terrain = doc.terrain();
            let (cx, cz) = (terrain.dim_x() as u32 / 2, terrain.dim_z() as u32 / 2);
            let r = 12.min(cx).min(cz);
            let height = terrain.params.water_level + 5.0;
            doc.execute(Command::SetHeightRect {
                rect: [cx - r, cz - r, cx + r, cz + r],
                height,
            })
            .unwrap_or_else(|e| panic!("{lvl}: {e}"));

            for (object, was) in objects.iter().zip(&was_on_ground) {
                let now = doc.object(object.id).unwrap();
                if *was {
                    assert!(
                        on_ground(&doc, &now),
                        "{lvl} {}: {:?}",
                        object.id,
                        now.position
                    );
                    followed += usize::from(now.position != object.position);
                } else {
                    assert_eq!(now.position, object.position, "{lvl} {}", object.id);
                }
            }
            // The level loader reads the edited files to the same terrain.
            let scene = doc.scene(&vfs).unwrap_or_else(|e| panic!("{lvl}: {e:#}"));
            assert!(scene.terrain.vertices == doc.terrain().vertices, "{lvl}");

            assert!(doc.undo(), "{lvl}");
            let undone: Vec<Vec<u8>> = doc.file_set().into_iter().map(|f| f.bytes).collect();
            assert!(undone == original, "{lvl}: not byte-identical after undo");
            let folder = doc
                .save_as(&vfs, "terrain_check")
                .unwrap_or_else(|e| panic!("{lvl}: {e}"));
            for (file, original) in doc.file_set().iter().zip(&original) {
                let saved = std::fs::read(folder.join(&file.name)).unwrap();
                assert!(
                    &saved == original,
                    "{lvl}: saved {} differs from the original",
                    file.name
                );
            }
            std::fs::remove_dir_all(&folder).unwrap();
            levels += 1;
        }
        eprintln!(
            "{}: {levels} levels, {followed} objects followed the terrain",
            dir.display()
        );
        assert!(levels >= 50 && followed > 0, "{}", dir.display());
    }
}
