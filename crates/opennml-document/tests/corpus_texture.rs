//! Ground textures on the shipped levels: a texture stroke and a rect, the level loader reads the edited files to
//! the document's terrain, undo and saving give the original files byte for byte. Checks the first installation and,
//! if set, the second one (`NML_GAME_DIR_SECOND`).

use std::path::PathBuf;

use opennml_document::brush::{Brush, BrushTool};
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
fn ground_textures_on_every_level_load_as_painted_and_undo_to_the_original_files() {
    let dirs = installations();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let user = tempfile::tempdir().unwrap();
        let mut vfs = Vfs::open_game_dir(&dir).unwrap();
        vfs.mount_user_levels(user.path().to_path_buf());
        let mut levels = 0;
        for lvl in level_paths(&vfs) {
            let mut doc = Document::open(&vfs, &Origin::Original(lvl.clone()))
                .unwrap_or_else(|e| panic!("{lvl}: {e:#}"));
            let original: Vec<Vec<u8>> = doc.file_set().into_iter().map(|f| f.bytes).collect();

            // A line through the middle of the map with a texture its middle tile does not have, and a 5 x 5 rect in
            // a corner with another one.
            let terrain = doc.terrain();
            let (size_x, size_z) = (terrain.params.size_x, terrain.params.size_z);
            let (cx, cz) = (
                terrain.dim_x() as f32 * size_x / 2.0,
                terrain.dim_z() as f32 * size_z / 2.0,
            );
            let half = terrain.dim_x() as f32 * size_x / 8.0;
            let points = vec![[cx - half, cz - size_z], [cx, cz], [cx + half, cz + size_z]];
            let middle = doc.texture_at(cx, cz);
            let corner = terrain.tile(0, 0);
            let textures: Vec<u32> = doc.project_textures().keys().copied().collect();
            let stroke = *textures.iter().find(|&&g| Some(g) != middle).unwrap();
            let rect = *textures.iter().find(|&&g| Some(g) != corner).unwrap();
            let brush = Brush {
                radius: 3.0,
                strength: 1.0,
                falloff: 0.5,
            };
            doc.execute(Command::BrushStroke {
                tool: BrushTool::Texture { guid: stroke },
                brush,
                points,
            })
            .unwrap_or_else(|e| panic!("{lvl}: {e}"));
            doc.execute(Command::SetTextureRect {
                rect: [0, 0, 4, 4],
                guid: rect,
            })
            .unwrap_or_else(|e| panic!("{lvl}: {e}"));
            assert_eq!(doc.texture_at(cx, cz), Some(stroke), "{lvl}");

            let scene = doc.scene(&vfs).unwrap_or_else(|e| panic!("{lvl}: {e:#}"));
            assert!(scene.terrain.tiles == doc.terrain().tiles, "{lvl}");
            assert!(scene.terrain.vertices == doc.terrain().vertices, "{lvl}");

            while doc.undo() {}
            let undone: Vec<Vec<u8>> = doc.file_set().into_iter().map(|f| f.bytes).collect();
            assert!(undone == original, "{lvl}: not byte-identical after undo");
            let folder = doc
                .save_as(&vfs, "texture_check")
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
        eprintln!("{}: {levels} levels", dir.display());
        assert!(levels >= 50, "{}", dir.display());
    }
}
