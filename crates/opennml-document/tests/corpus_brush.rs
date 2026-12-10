//! Brush strokes on the shipped levels: objects on the terrain follow them, the level loader reads the edited files
//! to the document's terrain, undo and saving give the original files byte for byte. Checks the first installation
//! and, if set, the second one (`NML_GAME_DIR_SECOND`).

use std::path::PathBuf;

use opennml_document::brush::{Brush, BrushTool};
use opennml_document::{Command, Document, ObjectInfo, Origin};
use opennml_rda::Vfs;
use opennml_rda::testutil::corpus_game_dir;
use opennml_world::level::level_paths;

fn installations() -> Vec<PathBuf> {
    let second = std::env::var_os("NML_GAME_DIR_SECOND")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir());
    corpus_game_dir().into_iter().chain(second).collect()
}

fn on_ground(doc: &Document, object: &ObjectInfo) -> bool {
    let [x, y, z] = object.position;
    (y - doc.ground_height(object.guid, x, z)).abs() < 0.5
}

#[test]
fn brush_strokes_on_every_level_move_the_objects_on_the_terrain_and_undo_to_the_original_files() {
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
            let was_on_ground: Vec<bool> = objects.iter().map(|o| on_ground(&doc, o)).collect();

            // A line through the middle of the map, a quarter of its width long: raised, smoothed, then flattened
            // to the height under its first point.
            let terrain = doc.terrain();
            let (size_x, size_z) = (terrain.params.size_x, terrain.params.size_z);
            let (cx, cz) = (
                terrain.dim_x() as f32 * size_x / 2.0,
                terrain.dim_z() as f32 * size_z / 2.0,
            );
            let half = terrain.dim_x() as f32 * size_x / 8.0;
            let points = vec![[cx - half, cz - size_z], [cx, cz], [cx + half, cz + size_z]];
            let brush = Brush {
                radius: 4.0,
                strength: 1.0,
                falloff: 0.5,
            };
            let first = terrain.height_at(points[0][0], points[0][1]);
            for tool in [
                BrushTool::Raise,
                BrushTool::Smooth,
                BrushTool::Flatten { height: first },
            ] {
                doc.execute(Command::BrushStroke {
                    tool,
                    brush,
                    points: points.clone(),
                })
                .unwrap_or_else(|e| panic!("{lvl} {tool:?}: {e}"));
            }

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
            let scene = doc.scene(&vfs).unwrap_or_else(|e| panic!("{lvl}: {e:#}"));
            assert!(scene.terrain.vertices == doc.terrain().vertices, "{lvl}");

            while doc.undo() {}
            let undone: Vec<Vec<u8>> = doc.file_set().into_iter().map(|f| f.bytes).collect();
            assert!(undone == original, "{lvl}: not byte-identical after undo");
            let folder = doc
                .save_as(&vfs, "brush_check")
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
