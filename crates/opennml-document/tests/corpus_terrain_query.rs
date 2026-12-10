//! Terrain queries on shipped levels: the walkability of a level with water and slopes equals the classification of
//! the tiles the simulation makes when it loads the level, also after terrain commands; the raster equals the
//! reloaded file set. Checks the first installation and, if set, the second one (`NML_GAME_DIR_SECOND`).

use std::path::PathBuf;

use opennml_document::terrain_query::{MAX_WALKABILITY_TILES, Walkability};
use opennml_document::{Command, Document, Origin};
use opennml_formats::hlm::HlmFile;
use opennml_formats::tlm::parse_tlm;
use opennml_rda::Vfs;
use opennml_rda::testutil::corpus_game_dir;
use opennml_sim::rules::Rules;
use opennml_world::level::level_paths;

fn installations() -> Vec<PathBuf> {
    let second = std::env::var_os("NML_GAME_DIR_SECOND")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir());
    corpus_game_dir().into_iter().chain(second).collect()
}

/// The walkability of every tile, queried in rects of at most [`MAX_WALKABILITY_TILES`] tiles.
fn queried(doc: &Document) -> Vec<Walkability> {
    let (dim_x, dim_z) = (doc.terrain().dim_x() as u32, doc.terrain().dim_z() as u32);
    let band = (MAX_WALKABILITY_TILES / dim_x).max(1);
    let mut out = Vec::new();
    let mut z0 = 0;
    while z0 < dim_z {
        let z1 = (z0 + band - 1).min(dim_z - 1);
        let rows = doc.walkability([0, z0, dim_x - 1, z1]).unwrap();
        out.extend(rows.into_iter().flatten());
        z0 = z1 + 1;
    }
    out
}

/// The walkability the simulation's classification gives for the file set of `doc` loaded anew.
fn simulated(vfs: &Vfs, doc: &Document) -> Vec<Walkability> {
    let scene = doc.scene(vfs).unwrap();
    let rules = Rules::load(vfs, &scene, "DEU").unwrap();
    rules
        .tile_classes
        .iter()
        .map(|&c| Walkability::of_class(c))
        .collect()
}

fn count(tiles: &[Walkability], class: Walkability) -> usize {
    tiles.iter().filter(|&&t| t == class).count()
}

#[test]
fn the_walkability_of_a_level_with_water_and_slopes_equals_the_simulation() {
    let dirs = installations();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let lvl = level_paths(&vfs)
            .into_iter()
            .find(|path| path.ends_with("[2players]-battlebeach.lvl"))
            .expect("battlebeach");
        let mut doc = Document::open(&vfs, &Origin::Original(lvl.clone())).unwrap();
        let tiles = queried(&doc);
        assert_eq!(tiles, simulated(&vfs, &doc), "{lvl}");
        assert_eq!(tiles, doc.walkability_map().tiles, "{lvl}");
        // 64 x 64 tiles: 570 deep, 292 more under water (re/path-grid 6.1), slopes, buildable land.
        assert_eq!(count(&tiles, Walkability::DeepWater), 570, "{lvl}");
        assert_eq!(count(&tiles, Walkability::ShallowWater), 862 - 570, "{lvl}");
        assert!(count(&tiles, Walkability::Steep) > 0, "{lvl}");
        assert!(count(&tiles, Walkability::Walkable) > 0, "{lvl}");

        // A plateau in the middle, a higher water level and a stricter steepness limit: still the simulation's.
        doc.execute(Command::SetHeightRect {
            rect: [20, 20, 30, 30],
            height: 300.0,
        })
        .unwrap();
        doc.execute(Command::SetSteepnessLimit { limit: 0.9 })
            .unwrap();
        doc.execute(Command::SetWater(opennml_document::WaterValues {
            level: Some(25.0),
            ..Default::default()
        }))
        .unwrap();
        let edited = queried(&doc);
        assert_ne!(edited, tiles, "{lvl}");
        assert_eq!(edited, simulated(&vfs, &doc), "{lvl}: after the commands");
        while doc.undo() {}
        assert_eq!(queried(&doc), tiles, "{lvl}: after undo");
    }
}

/// The raster of every level equals its files as the document saves them, over the whole map; 16 levels have tints.
#[test]
fn the_raster_of_a_level_equals_its_files() {
    let dirs = installations();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let mut tinted = 0;
        for lvl in level_paths(&vfs) {
            let doc = Document::open(&vfs, &Origin::Original(lvl.clone())).unwrap();
            let (dim_x, dim_z) = (doc.terrain().dim_x(), doc.terrain().dim_z());
            let file = |ext: &str| {
                doc.file_set()
                    .into_iter()
                    .find(|f| f.name.ends_with(ext))
                    .unwrap()
                    .bytes
            };
            let hlm = HlmFile::parse(&file(".hlm"), dim_x as u32, dim_z as u32).unwrap();
            let tlm = parse_tlm(&file(".tlm"), dim_x as u32, dim_z as u32).unwrap();
            let mut any_tint = false;
            for z0 in (0..dim_z).step_by(64) {
                for x0 in (0..dim_x).step_by(64) {
                    let (x1, z1) = ((x0 + 63).min(dim_x - 1), (z0 + 63).min(dim_z - 1));
                    let rect = [x0, z0, x1, z1].map(|v| v as u32);
                    let raster = doc.terrain_raster(rect).unwrap();
                    for (r, z) in (z0..=z1 + 1).enumerate() {
                        for (c, x) in (x0..=x1 + 1).enumerate() {
                            let record = hlm.record(x, z);
                            let tint = (record.color_guid != u32::MAX).then_some(record.color_guid);
                            assert_eq!(
                                raster.heights[r][c], record.position[1],
                                "{lvl} ({x}, {z})"
                            );
                            assert_eq!(raster.tints[r][c], tint, "{lvl} ({x}, {z})");
                            any_tint |= tint.is_some();
                        }
                    }
                    for (r, z) in (z0..=z1).enumerate() {
                        for (c, x) in (x0..=x1).enumerate() {
                            let guid = tlm.guid(x, z);
                            assert_eq!(raster.textures[r][c], guid, "{lvl} ({x}, {z})");
                        }
                    }
                }
            }
            tinted += usize::from(any_tint);
        }
        assert_eq!(tinted, 16, "levels with tints");
    }
}
