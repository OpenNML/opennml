//! Tints on the shipped levels: a tint stroke and a rect that removes a tint, the level loader reads the edited files
//! to the document's terrain, undo and saving give the original files byte for byte. Checks the first installation
//! and, if set, the second one (`NML_GAME_DIR_SECOND`).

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
fn tints_on_every_level_load_as_painted_and_undo_to_the_original_files() {
    let dirs = installations();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let user = tempfile::tempdir().unwrap();
        let mut vfs = Vfs::open_game_dir(&dir).unwrap();
        vfs.mount_user_levels(user.path().to_path_buf());
        let (mut levels, mut tinted) = (0, 0);
        for lvl in level_paths(&vfs) {
            let mut doc = Document::open(&vfs, &Origin::Original(lvl.clone()))
                .unwrap_or_else(|e| panic!("{lvl}: {e:#}"));
            let original: Vec<Vec<u8>> = doc.file_set().into_iter().map(|f| f.bytes).collect();

            // A line through the middle of the map with a color its middle grid point does not have.
            let terrain = doc.terrain();
            let (size_x, size_z) = (terrain.params.size_x, terrain.params.size_z);
            let (verts_x, verts_z) = (terrain.verts_x, terrain.verts_z);
            let (cx, cz) = (
                terrain.dim_x() as f32 * size_x / 2.0,
                terrain.dim_z() as f32 * size_z / 2.0,
            );
            let half = terrain.dim_x() as f32 * size_x / 8.0;
            let points = vec![[cx - half, cz - size_z], [cx, cz], [cx + half, cz + size_z]];
            let middle = doc.tint_at(cx, cz).unwrap();
            let colors: Vec<u32> = doc.project_colors().keys().copied().collect();
            let color = *colors.iter().find(|&&g| Some(g) != middle).unwrap();
            // The first tinted grid point of the level loses its tint.
            let first_tint = (0..verts_z)
                .flat_map(|z| (0..verts_x).map(move |x| (x, z)))
                .find(|&(x, z)| {
                    doc.tint_at(x as f32 * size_x, z as f32 * size_z)
                        .flatten()
                        .is_some()
                });
            doc.execute(Command::BrushStroke {
                tool: BrushTool::Tint { color: Some(color) },
                brush: Brush {
                    radius: 3.0,
                    strength: 1.0,
                    falloff: 0.5,
                },
                points,
            })
            .unwrap_or_else(|e| panic!("{lvl}: {e}"));
            assert_eq!(doc.tint_at(cx, cz), Some(Some(color)), "{lvl}");
            if let Some((x, z)) = first_tint {
                tinted += 1;
                let rect = [x as u32, z as u32, x as u32, z as u32];
                // The stroke may have tinted it anew; give it a tint first so removing it always changes it.
                let _ = doc.execute(Command::SetTintRect {
                    rect,
                    color: Some(color),
                });
                doc.execute(Command::SetTintRect { rect, color: None })
                    .unwrap_or_else(|e| panic!("{lvl}: {e}"));
                let at = (x as f32 * size_x, z as f32 * size_z);
                assert_eq!(doc.tint_at(at.0, at.1), Some(None), "{lvl}");
            }

            let scene = doc.scene(&vfs).unwrap_or_else(|e| panic!("{lvl}: {e:#}"));
            assert!(scene.terrain.vertices == doc.terrain().vertices, "{lvl}");

            while doc.undo() {}
            let undone: Vec<Vec<u8>> = doc.file_set().into_iter().map(|f| f.bytes).collect();
            assert!(undone == original, "{lvl}: not byte-identical after undo");
            let folder = doc
                .save_as(&vfs, "tint_check")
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
        eprintln!("{}: {levels} levels, {tinted} with tints", dir.display());
        assert!(levels >= 50, "{}", dir.display());
        assert!(
            tinted >= 16,
            "{}: {tinted} levels with tints",
            dir.display()
        );
    }
}
