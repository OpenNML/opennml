//! Water and steepness limit commands on the shipped levels: the objects on the water go along with the water level,
//! the level loader reads the new values, undo gives the original files byte for byte. Checks the first installation
//! and, if set, the second one (`NML_GAME_DIR_SECOND`).

use std::path::PathBuf;

use opennml_document::{Command, Document, ObjectInfo, Origin, WaterValues};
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
fn raising_the_water_on_every_level_takes_the_ships_along_and_undoes_to_the_original_files() {
    let dirs = installations();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let (mut levels, mut along) = (0, 0);
        for lvl in level_paths(&vfs) {
            let mut doc = Document::open(&vfs, &Origin::Original(lvl.clone()))
                .unwrap_or_else(|e| panic!("{lvl}: {e:#}"));
            let original: Vec<Vec<u8>> = doc.file_set().into_iter().map(|f| f.bytes).collect();
            let level = doc.terrain().params.water_level;
            let objects = doc.objects();
            // On the water: a type standing on the water, at the water level where the terrain is below it.
            let on_water = |doc: &Document, o: &ObjectInfo| {
                let [x, y, z] = o.position;
                let ground = doc.ground_height(o.guid, x, z);
                (y - ground).abs() < 0.5 && ground > doc.terrain().height_at(x, z)
            };
            let was_on_water: Vec<bool> = objects.iter().map(|o| on_water(&doc, o)).collect();

            doc.execute(Command::SetWater(WaterValues {
                level: Some(level + 25.0),
                ..WaterValues::default()
            }))
            .unwrap_or_else(|e| panic!("{lvl}: {e}"));
            doc.execute(Command::SetSteepnessLimit { limit: 0.55 })
                .unwrap_or_else(|e| panic!("{lvl}: {e}"));

            for (object, was) in objects.iter().zip(&was_on_water) {
                let now = doc.object(object.id).unwrap();
                if *was {
                    let [x, _, z] = object.position;
                    assert_eq!(now.position, [x, level + 25.0, z], "{lvl} {}", object.id);
                    along += 1;
                } else if now.position != object.position {
                    // Only types standing on the water move, from the terrain up to the new water level.
                    assert!(now.position[1] > object.position[1], "{lvl} {}", object.id);
                    assert_eq!(now.position[1], level + 25.0, "{lvl} {}", object.id);
                }
            }
            let scene = doc.scene(&vfs).unwrap_or_else(|e| panic!("{lvl}: {e:#}"));
            assert_eq!(scene.world.terrain.water_level, level + 25.0, "{lvl}");
            assert_eq!(scene.world.terrain.path_normal, 0.55, "{lvl}");
            assert!(scene.terrain.params == doc.terrain().params, "{lvl}");
            assert!(scene.terrain.vertices == doc.terrain().vertices, "{lvl}");

            assert!(doc.undo() && doc.undo(), "{lvl}");
            let undone: Vec<Vec<u8>> = doc.file_set().into_iter().map(|f| f.bytes).collect();
            assert!(undone == original, "{lvl}: not byte-identical after undo");
            levels += 1;
        }
        eprintln!(
            "{}: {levels} levels, {along} objects went along with the water",
            dir.display()
        );
        assert!(levels >= 50 && along > 0, "{}", dir.display());
    }
}
