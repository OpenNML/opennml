//! Ground texture commands of the editor document at its seam: execute, load the file set through the memory layer
//! with the level loader of the game, check the textures of the tiles; undo and redo (synthetic installation, see
//! `common`).

mod common;

use opennml_document::brush::{Brush, BrushTool, PaintCells, PaintStroke, paint_stamp};
use opennml_document::{Command, CommandError, Document, Origin};
use opennml_rda::Vfs;
use opennml_world::terrain::{GridRect, TerrainChange};

/// Grass (5, group 1, the whole edit level), sand (6, group 2), rock (7, no group).
const GRASS: u32 = 5;
const SAND: u32 = 6;
const ROCK: u32 = 7;

/// The edit level (4 x 4 tiles of 128) with a project of three ground textures; tile (3, 3) holds a GUID the project
/// does not know (`0xFFFFFFFF`), all other tiles grass.
fn open_textures(dir: &std::path::Path) -> (Vfs, Document) {
    let textures = "[TEXTURE]\r\n{\r\n\tTEX_NAME \"Sand\"\r\n\tTEX_GUID 6\r\n\tTEX_FILENAME \"data\\textures\\sand.tga\"\r\n\tTEX_GROUP_ID 2\r\n}\r\n\
[TEXTURE]\r\n{\r\n\tTEX_NAME \"Rock\"\r\n\tTEX_GUID 7\r\n\tTEX_FILENAME \"data\\textures\\rock.tga\"\r\n\tTEX_GROUP_ID 0\r\n}\r\n";
    let mut guids = vec![GRASS; 16];
    guids[15] = u32::MAX;
    let tlm = opennml_formats::tlm::TextureMap {
        dim_x: 4,
        dim_z: 4,
        guids,
    }
    .to_bytes();
    let mut files: Vec<(String, Vec<u8>)> = common::edit_level_files()
        .into_iter()
        .map(|(name, bytes)| {
            let bytes = if name.ends_with(".tlm") {
                tlm.clone()
            } else {
                bytes
            };
            (format!("data/levels/edit/{name}"), bytes)
        })
        .collect();
    files.push((
        "data/projects/edit.prj".into(),
        [common::EDIT_PRJ, textures].concat().into_bytes(),
    ));
    files.push(("data/r3d/test/kiste.rdo".into(), b"model".to_vec()));
    files.push(("data/r3d/test/schiff.rdo".into(), b"model".to_vec()));
    let extra: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, b)| (p.as_str(), b.clone())).collect();
    let vfs = common::install(dir, &extra);
    let doc = Document::open(&vfs, &Origin::Original(common::EDIT_LVL_PATH.into())).unwrap();
    (vfs, doc)
}

/// File set as (name, bytes) pairs.
fn files(doc: &Document) -> Vec<(String, Vec<u8>)> {
    doc.file_set()
        .into_iter()
        .map(|f| (f.name, f.bytes))
        .collect()
}

/// The ground textures of the tiles as the level loader reads them from the file set, z outer, x inner.
fn tiles(vfs: &Vfs, doc: &Document) -> Vec<Option<u32>> {
    let scene = doc.scene(vfs).unwrap();
    assert_eq!(
        doc.terrain().tiles,
        scene.terrain.tiles,
        "the document's terrain is the terrain of its files"
    );
    scene.terrain.tiles
}

/// Tiles of the level after `set`: `(x, z, texture)` changed, all others as at the start.
fn expected(set: &[(usize, usize, u32)]) -> Vec<Option<u32>> {
    let mut tiles = vec![Some(GRASS); 16];
    tiles[15] = None;
    for &(x, z, guid) in set {
        tiles[z * 4 + x] = Some(guid);
    }
    tiles
}

#[test]
fn setting_the_ground_texture_in_a_rect_sets_its_tiles_only() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_textures(dir.path());
    doc.execute(Command::SetTextureRect {
        rect: [1, 0, 2, 3],
        guid: SAND,
    })
    .unwrap();
    let set: Vec<(usize, usize, u32)> = (0..=3)
        .flat_map(|z| (1..=2).map(move |x| (x, z, SAND)))
        .collect();
    assert_eq!(tiles(&vfs, &doc), expected(&set));
    assert!(doc.is_modified());
    assert_eq!(
        doc.take_terrain_change(),
        TerrainChange {
            tiles: Some(GridRect::new(1, 0, 2, 3)),
            ..TerrainChange::default()
        }
    );
}

#[test]
fn undo_of_a_ground_texture_is_byte_identical_and_redo_repeats() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_textures(dir.path());
    let original = files(&doc);
    let original_tiles = tiles(&vfs, &doc);
    // The rect holds the tile with the unknown GUID: undo brings its raw value back.
    let command = Command::SetTextureRect {
        rect: [2, 2, 3, 3],
        guid: ROCK,
    };
    doc.execute(command.clone()).unwrap();
    let executed = files(&doc);
    doc.take_terrain_change();

    assert!(doc.undo());
    assert_eq!(files(&doc), original, "byte-identical after one undo");
    assert!(!doc.undo(), "one step of the history");
    assert_eq!(tiles(&vfs, &doc), original_tiles);
    assert_eq!(
        doc.take_terrain_change().tiles,
        Some(GridRect::new(2, 2, 3, 3))
    );

    assert!(doc.redo());
    assert_eq!(files(&doc), executed, "redo gives the same files");
    assert_eq!(doc.next_undo(), Some(&command));
}

#[test]
fn wrong_rects_and_unknown_textures_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_textures(dir.path());
    let original = files(&doc);
    // Tiles are 0-3 in both directions.
    for rect in [[0, 0, 4, 3], [0, 0, 3, 4], [2, 0, 1, 3]] {
        assert_eq!(
            doc.execute(Command::SetTextureRect { rect, guid: SAND }),
            Err(CommandError::InvalidRect {
                rect,
                max_x: 3,
                max_z: 3
            })
        );
    }
    assert_eq!(
        doc.execute(Command::SetTextureRect {
            rect: [0, 0, 1, 1],
            guid: 99,
        }),
        Err(CommandError::UnknownTexture(99))
    );
    // The tiles have grass already: no step of the history.
    assert_eq!(
        doc.execute(Command::SetTextureRect {
            rect: [0, 0, 1, 1],
            guid: GRASS,
        }),
        Err(CommandError::NothingToChange)
    );
    assert_eq!(files(&doc), original);
    assert!(doc.next_undo().is_none());
    assert!(doc.take_terrain_change().is_empty());
}

#[test]
fn ground_texture_commands_are_plain_data_with_a_stable_shape() {
    let command = Command::SetTextureRect {
        rect: [1, 2, 3, 4],
        guid: 17,
    };
    let json = r#"{"op":"set_texture_rect","rect":[1,2,3,4],"guid":17}"#;
    assert_eq!(serde_json::to_string(&command).unwrap(), json);
    assert_eq!(serde_json::from_str::<Command>(json).unwrap(), command);
}

/// The texture brush with radius `radius`; strength and falloff do not matter for it.
fn brush(radius: f32, strength: f32, falloff: f32) -> Brush {
    Brush {
        radius,
        strength,
        falloff,
    }
}

fn texture_stroke(guid: u32, brush: Brush, points: &[[f32; 2]]) -> Command {
    Command::BrushStroke {
        tool: BrushTool::Texture { guid },
        brush,
        points: points.to_vec(),
    }
}

#[test]
fn the_texture_brush_paints_the_tiles_whose_center_lies_in_the_circle() {
    let dir = tempfile::tempdir().unwrap();
    for (strength, falloff) in [(1.0, 0.0), (0.05, 1.0)] {
        let (vfs, mut doc) = open_textures(dir.path().join(format!("{falloff}")).as_path());
        // Grid point (2, 2): the four tile centers around it lie 0.71 tiles away, the next ones 1.58.
        doc.execute(texture_stroke(
            SAND,
            brush(1.0, strength, falloff),
            &[[256.0, 256.0]],
        ))
        .unwrap();
        let set = [(1, 1, SAND), (2, 1, SAND), (1, 2, SAND), (2, 2, SAND)];
        assert_eq!(tiles(&vfs, &doc), expected(&set), "strength {strength}");
        // The heights stay.
        assert_eq!(doc.take_terrain_change().heights, None);
    }
}

#[test]
fn a_texture_stroke_paints_along_its_line_however_dense_its_points() {
    let dir = tempfile::tempdir().unwrap();
    // Along the middle of tile row 1 (z = 192): the centers of its tiles lie on the line, those of rows 0 and 2 a
    // tile away.
    let sparse = [[64.0, 192.0], [448.0, 192.0]];
    let dense: Vec<[f32; 2]> = (0..=12).map(|i| [64.0 + 32.0 * i as f32, 192.0]).collect();
    let mut file_sets = Vec::new();
    for (i, points) in [&sparse[..], &dense[..]].into_iter().enumerate() {
        let (vfs, mut doc) = open_textures(dir.path().join(i.to_string()).as_path());
        doc.execute(texture_stroke(ROCK, brush(0.75, 0.5, 0.5), points))
            .unwrap();
        let set: Vec<(usize, usize, u32)> = (0..4).map(|x| (x, 1, ROCK)).collect();
        assert_eq!(tiles(&vfs, &doc), expected(&set));
        file_sets.push(files(&doc));
    }
    assert_eq!(file_sets[0], file_sets[1], "byte-identical file sets");
}

#[test]
fn the_preview_of_a_texture_stroke_point_by_point_equals_the_command() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_textures(dir.path());
    let points = [[40.0, 40.0], [200.0, 90.0], [300.0, 380.0]];
    let b = brush(1.5, 0.5, 0.5);
    let mut stroke = PaintStroke::new(PaintCells::Tiles, b, doc.terrain()).unwrap();
    let mut shown = Vec::new();
    for point in points {
        for tile in stroke.push(point).unwrap() {
            assert!(!shown.contains(&tile), "a tile is new only once");
            shown.push(tile);
        }
    }
    shown.sort_by_key(|&(x, z)| (z, x));
    assert_eq!(shown, stroke.hits());
    doc.execute(texture_stroke(SAND, b, &points)).unwrap();
    for z in 0..4 {
        for x in 0..4 {
            let painted = doc.terrain().tile(x, z) == Some(SAND);
            assert_eq!(painted, shown.contains(&(x, z)), "({x}, {z})");
        }
    }
}

#[test]
fn a_texture_stroke_is_one_step_and_its_undo_byte_identical() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_textures(dir.path());
    let original = files(&doc);
    let command = texture_stroke(
        SAND,
        brush(2.0, 1.0, 0.0),
        &[[100.0, 100.0], [400.0, 400.0]],
    );
    doc.execute(command.clone()).unwrap();
    let executed = files(&doc);
    assert!(doc.undo());
    assert_eq!(files(&doc), original, "byte-identical after one undo");
    assert!(!doc.undo());
    assert_eq!(tiles(&vfs, &doc), expected(&[]));
    assert!(doc.redo());
    assert_eq!(files(&doc), executed);
    assert_eq!(doc.next_undo(), Some(&command));
}

#[test]
fn texture_strokes_that_hit_nothing_or_paint_an_unknown_texture_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_textures(dir.path());
    let original = files(&doc);
    let b = brush(1.0, 1.0, 0.0);
    // Outside the map, on grass with grass, no points, unknown texture.
    for (command, error) in [
        (
            texture_stroke(SAND, b, &[[-500.0, -500.0], [-300.0, -500.0]]),
            CommandError::NothingToChange,
        ),
        (
            texture_stroke(GRASS, b, &[[100.0, 100.0]]),
            CommandError::NothingToChange,
        ),
        (texture_stroke(SAND, b, &[]), CommandError::NothingToChange),
        (
            texture_stroke(99, b, &[[100.0, 100.0]]),
            CommandError::UnknownTexture(99),
        ),
        (
            texture_stroke(SAND, brush(0.0, 1.0, 0.0), &[[100.0, 100.0]]),
            CommandError::InvalidBrush,
        ),
    ] {
        assert_eq!(doc.execute(command), Err(error));
    }
    assert_eq!(files(&doc), original);
    assert!(doc.next_undo().is_none());
}

#[test]
fn the_texture_brush_is_plain_data_with_a_stable_shape() {
    let command = texture_stroke(6, brush(2.0, 0.5, 0.25), &[[1.0, 2.0]]);
    let json = r#"{"op":"brush_stroke","tool":{"kind":"texture","guid":6},"brush":{"radius":2.0,"strength":0.5,"falloff":0.25},"points":[[1.0,2.0]]}"#;
    assert_eq!(serde_json::to_string(&command).unwrap(), json);
    assert_eq!(serde_json::from_str::<Command>(json).unwrap(), command);
}

/// The pipette's source: the texture of the tile under a world position; none outside the map or for a GUID the
/// project file does not know.
#[test]
fn the_texture_at_a_position_is_that_of_its_tile() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_textures(dir.path());
    doc.execute(Command::SetTextureRect {
        rect: [1, 2, 1, 2],
        guid: ROCK,
    })
    .unwrap();
    assert_eq!(doc.texture_at(200.0, 300.0), Some(ROCK));
    assert_eq!(doc.texture_at(128.0, 256.0), Some(ROCK), "tile edge");
    assert_eq!(doc.texture_at(127.9, 300.0), Some(GRASS));
    assert_eq!(doc.texture_at(450.0, 450.0), None, "unknown GUID");
    assert_eq!(doc.texture_at(-1.0, 10.0), None);
    assert_eq!(doc.texture_at(10.0, 512.0), None);
}

/// A painting brush on grid points (tints) hits the grid points closer to a stamp's center than the radius.
#[test]
fn a_painting_brush_on_grid_points_hits_those_within_the_radius() {
    assert_eq!(
        paint_stamp(PaintCells::GridPoints, 1.0, [2.0, 2.0], (5, 5)),
        vec![(2, 2)]
    );
    assert_eq!(
        paint_stamp(PaintCells::GridPoints, 1.01, [2.0, 2.0], (5, 5)),
        vec![(2, 1), (1, 2), (2, 2), (3, 2), (2, 3)]
    );
    assert_eq!(
        paint_stamp(PaintCells::GridPoints, 1.5, [0.0, 0.0], (5, 5)),
        vec![(0, 0), (1, 0), (0, 1), (1, 1)]
    );
    assert_eq!(
        paint_stamp(PaintCells::Tiles, 0.5, [4.0, 4.0], (4, 4)),
        Vec::<(usize, usize)>::new()
    );
}
