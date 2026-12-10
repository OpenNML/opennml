//! Terrain queries of the editor document at its seam: terrain at a place, the raster of a rect, the walkability of
//! a rect and the water values, compared with worked examples and with the file set loaded anew (synthetic
//! installation, see `common`).

mod common;

use opennml_document::terrain_query::{
    MAX_RASTER_TILES, MAX_WALKABILITY_TILES, QueryError, Walkability,
};
use opennml_document::{Command, Document, Origin, WaterValues};
use opennml_formats::hlm::HlmFile;
use opennml_formats::testutil::flat_heightmap;
use opennml_formats::tlm::{TextureMap, parse_tlm};
use opennml_rda::Vfs;

const PRJ: &str = "PROJECTFILE V1.08f\r\n[TEXTURE]\r\n{\r\n\tTEX_NAME \"Grass\"\r\n\tTEX_GUID 5\r\n\tTEX_FILENAME \"data\\textures\\grass.tga\"\r\n\tTEX_GROUP_ID 1\r\n}\r\n[TEXTURE]\r\n{\r\n\tTEX_NAME \"Rock\"\r\n\tTEX_GUID 6\r\n\tTEX_FILENAME \"data\\textures\\rock.tga\"\r\n\tTEX_BITS 4\r\n}\r\n[COLOR]\r\n{\r\n\tCOLOR_NAME \"Shadow\"\r\n\tCOLOR_GUID 16\r\n\tCOLOR_DIFFUSE 4210752\r\n}\r\n";

const LVL: &str = "LEVELFILE V1.08e\r\nPROJECT_FILE \"Data\\Projects\\query.prj\"\r\n[PLAYER]\r\n{\r\n\tPLAYER_NAME \"Red\"\r\n\tPLAYER_PLAYER \"SPA\"\r\n\tPLAYER_TYPE 0\r\n\tPLAYER_COLOR 0\r\n}\r\n";

const WLD: &str = "WORLDFILE V1.08e\r\n[TERRAIN]\r\n{\r\n\tTERRAIN_DIM_X 4\r\n\tTERRAIN_DIM_Z 4\r\n\tTERRAIN_SIZE_X 128\r\n\tTERRAIN_SIZE_Z 128\r\n\tLIGHT_POSITION 0 1 0\r\n\tLIGHT_COLOR 255 255 255\r\n\tLIGHT_INTENSITY 100\r\n\tCHUNK_SIZE 2\r\n\tWATER_LEVEL 0\r\n\tWATER_MAXDEPTH 300\r\n\tWATER_MINALPHA 20\r\n\tWATER_MAXALPHA 200\r\n\tPATH_NORMAL 0.8\r\n}\r\n";

/// Heights of the grid points, row by row (z outer, x inner): deep water in the corner, a shallow strip, a slope up
/// to the plateau at 50, and a peak of 400 at grid point (1, 4).
const HEIGHTS: [[f32; 5]; 5] = [
    [-200.0, -200.0, -20.0, 50.0, 50.0],
    [-200.0, -200.0, -20.0, 50.0, 50.0],
    [50.0, 50.0, 50.0, 50.0, 50.0],
    [50.0, 50.0, 50.0, 50.0, 50.0],
    [50.0, 400.0, 50.0, 50.0, 50.0],
];

/// The query level: [`HEIGHTS`], tint 16 at grid point (2, 2), texture 6 ("not buildable", `TEX_BITS 4`) at tiles
/// (2, 0) and (1, 2), grass elsewhere. Path `data/levels/query/query.lvl`.
fn open_query(dir: &std::path::Path) -> (Vfs, Document) {
    let mut map = flat_heightmap(4, 4, 128.0, 0.0);
    for (k, point) in map.points.iter_mut().enumerate() {
        point.position[1] = HEIGHTS[k / 5][k % 5];
    }
    let mut hlm = HlmFile::from_heightmap(&map);
    hlm.record_mut(2, 2).color_guid = 16;
    let mut tlm = TextureMap {
        dim_x: 4,
        dim_z: 4,
        guids: vec![5; 16],
    };
    *tlm.guid_mut(2, 0) = 6;
    *tlm.guid_mut(1, 2) = 6;
    let files = [
        ("data/levels/query/query.lvl", LVL.as_bytes().to_vec()),
        ("data/levels/query/query.wld", WLD.as_bytes().to_vec()),
        ("data/levels/query/query.hlm", hlm.to_bytes()),
        ("data/levels/query/query.tlm", tlm.to_bytes()),
        ("data/projects/query.prj", PRJ.as_bytes().to_vec()),
    ];
    let vfs = common::install(dir, &files);
    let doc = Document::open(
        &vfs,
        &Origin::Original("data/levels/query/query.lvl".into()),
    )
    .unwrap();
    (vfs, doc)
}

/// Rows of walkability as their letters.
fn letters(rows: &[Vec<Walkability>]) -> Vec<String> {
    rows.iter()
        .map(|row| row.iter().map(|w| w.letter()).collect())
        .collect()
}

fn file(doc: &Document, ext: &str) -> Vec<u8> {
    doc.file_set()
        .into_iter()
        .find(|f| f.name.ends_with(ext))
        .unwrap()
        .bytes
}

/// The five classes of the walkability on a worked example: deep water below the wading depth, shallow water above
/// it (also on a slope), steep slopes after the steepness limit, the texture bit "not buildable", walkable ground.
#[test]
fn the_walkability_of_a_rect_names_the_five_classes() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, doc) = open_query(dir.path());
    let rows = doc.walkability([0, 0, 3, 3]).unwrap();
    assert_eq!(letters(&rows), ["=~x.", "^^..", ".x..", "^^.."]);
    assert_eq!(
        [rows[0][0], rows[0][1], rows[1][0], rows[0][2], rows[0][3]],
        [
            Walkability::DeepWater,
            Walkability::ShallowWater,
            Walkability::Steep,
            Walkability::NotBuildable,
            Walkability::Walkable,
        ]
    );
    // Serialized by name; the letters of the rows differ.
    let names: Vec<_> = Walkability::ALL
        .iter()
        .map(|w| (serde_json::to_value(w).unwrap(), w.name(), w.letter()))
        .collect();
    assert_eq!(
        names,
        [
            (serde_json::json!("walkable"), "walkable", '.'),
            (serde_json::json!("steep"), "steep", '^'),
            (serde_json::json!("shallow_water"), "shallow_water", '~'),
            (serde_json::json!("deep_water"), "deep_water", '='),
            (serde_json::json!("not_buildable"), "not_buildable", 'x'),
        ]
    );
    // A part of the map: rows from z0, columns from x0.
    assert_eq!(
        letters(&doc.walkability([1, 2, 2, 3]).unwrap()),
        ["x.", "^."]
    );
    // The whole map at once, and the tile under a world position.
    let map = doc.walkability_map();
    assert_eq!((map.dim_x, map.dim_z), (4, 4));
    assert_eq!(map.get(1, 2), Walkability::NotBuildable);
    assert!(doc.steep_tile(0, 3));
    assert!(!doc.steep_tile(2, 3));
    assert!(doc.steep_at(64.0, 200.0), "tile (0, 1)");
    assert!(!doc.steep_at(300.0, 200.0), "tile (2, 1)");
    assert!(!doc.steep_at(-1.0, 200.0), "outside the map");
}

/// Raising the steepness limit makes more tiles steep, raising the water level puts more under water, a ground texture
/// can forbid building: the walkability follows every command, undo and redo.
#[test]
fn the_walkability_follows_commands_undo_and_redo() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_query(dir.path());
    let before = letters(&doc.walkability([0, 0, 3, 3]).unwrap());
    doc.execute(Command::SetSteepnessLimit { limit: 0.9 })
        .unwrap();
    assert_eq!(
        letters(&doc.walkability([0, 0, 3, 3]).unwrap()),
        ["=~^.", "^^^.", ".x..", "^^.."],
        "the slope from the shallow strip is steep now"
    );
    doc.execute(Command::SetWater(WaterValues {
        level: Some(60.0),
        ..Default::default()
    }))
    .unwrap();
    assert_eq!(
        letters(&doc.walkability([0, 0, 3, 3]).unwrap()),
        ["==~~", "~~~~", "~~~~", "^^~~"]
    );
    doc.undo();
    doc.undo();
    assert_eq!(letters(&doc.walkability([0, 0, 3, 3]).unwrap()), before);
    doc.redo();
    assert_eq!(letters(&doc.walkability([0, 0, 3, 3]).unwrap())[0], "=~^.");
    // A ground texture whose bits forbid building.
    doc.execute(Command::SetTextureRect {
        rect: [3, 3, 3, 3],
        guid: 6,
    })
    .unwrap();
    assert_eq!(letters(&doc.walkability([0, 3, 3, 3]).unwrap()), ["^^.x"]);
    doc.undo();
    assert_eq!(letters(&doc.walkability([0, 3, 3, 3]).unwrap()), ["^^.."]);
}

/// The terrain at a place: the height of the terrain there, the tile with its ground texture and walkability, the
/// nearest grid point with its tint.
#[test]
fn the_terrain_at_a_place_gives_height_texture_tint_and_walkability() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, doc) = open_query(dir.path());
    let at = doc.terrain_at(250.0, 270.0).unwrap();
    assert_eq!(at.height, 50.0);
    assert_eq!(at.tile, [1, 2]);
    assert_eq!(at.texture, 6);
    assert_eq!(at.walkability, Walkability::NotBuildable);
    assert_eq!(at.grid_point, [2, 2]);
    assert_eq!(at.tint, Some(16));
    // Halfway down the slope of tile (2, 0) and just before the far edge of the map.
    let at = doc.terrain_at(256.0, 64.0).unwrap();
    assert_eq!((at.height, at.texture, at.tint), (-20.0, 6, None));
    let at = doc.terrain_at(511.9, 511.9).unwrap();
    assert_eq!((at.tile, at.grid_point), ([3, 3], [4, 4]));
    for (x, z) in [(-0.5, 10.0), (10.0, 512.0), (512.0, 10.0), (f32::NAN, 0.0)] {
        assert!(
            matches!(doc.terrain_at(x, z), Err(QueryError::OutsideMap { .. })),
            "({x}, {z})"
        );
    }
}

/// The raster of a rect of tiles: the ground textures of the tiles, heights and tints of the grid points around
/// them; after a command they equal the file set as it is saved.
#[test]
fn the_raster_of_a_rect_equals_the_saved_files() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_query(dir.path());
    let raster = doc.terrain_raster([1, 1, 2, 2]).unwrap();
    assert_eq!(raster.rect, [1, 1, 2, 2]);
    assert_eq!(raster.textures, [[5, 5], [6, 5]]);
    assert_eq!(
        raster.heights,
        [
            [-200.0, -20.0, 50.0],
            [50.0, 50.0, 50.0],
            [50.0, 50.0, 50.0]
        ]
    );
    assert_eq!(
        raster.tints,
        [
            [None, None, None],
            [None, Some(16), None],
            [None, None, None]
        ]
    );

    doc.execute(Command::SetHeightRect {
        rect: [0, 0, 2, 1],
        height: 33.5,
    })
    .unwrap();
    let raster = doc.terrain_raster([0, 0, 3, 3]).unwrap();
    let hlm = HlmFile::parse(&file(&doc, ".hlm"), 4, 4).unwrap();
    let tlm = parse_tlm(&file(&doc, ".tlm"), 4, 4).unwrap();
    for z in 0..5 {
        for x in 0..5 {
            let record = hlm.record(x, z);
            assert_eq!(raster.heights[z][x], record.position[1], "({x}, {z})");
            let tint = (record.color_guid != u32::MAX).then_some(record.color_guid);
            assert_eq!(raster.tints[z][x], tint, "({x}, {z})");
        }
    }
    for z in 0..4 {
        for x in 0..4 {
            assert_eq!(raster.textures[z][x], tlm.guid(x, z), "({x}, {z})");
        }
    }
    assert_eq!(raster.heights[1][2], 33.5);
    assert_eq!(doc.terrain_at(128.0, 128.0).unwrap().height, 33.5);
}

/// Rects outside the map or with the corners swapped are invalid; rects with more tiles than the limit are refused
/// with their own error.
#[test]
fn wrong_and_too_large_rects_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, doc) = open_query(dir.path());
    for rect in [[0, 0, 4, 3], [0, 0, 3, 4], [2, 0, 1, 3], [0, 3, 3, 2]] {
        assert!(
            matches!(
                doc.terrain_raster(rect),
                Err(QueryError::InvalidRect { .. })
            ),
            "{rect:?}"
        );
        assert!(
            matches!(doc.walkability(rect), Err(QueryError::InvalidRect { .. })),
            "{rect:?}"
        );
    }
    // The limits hold on any map: 4096 tiles for the raster, 16384 for the walkability.
    assert_eq!((MAX_RASTER_TILES, MAX_WALKABILITY_TILES), (4096, 16_384));
    let error = QueryError::too_large([0, 0, 64, 63], MAX_RASTER_TILES);
    assert_eq!(
        error,
        Some(QueryError::RectTooLarge {
            rect: [0, 0, 64, 63],
            tiles: 65 * 64,
            max: 4096,
        })
    );
    assert_eq!(
        QueryError::too_large([0, 0, 63, 63], MAX_RASTER_TILES),
        None
    );
    assert!(error.unwrap().to_string().contains("at most 4096 tiles"));
}

/// The water values and the steepness limit read back what the commands set.
#[test]
fn the_water_values_and_the_steepness_limit_read_back_the_commands() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_query(dir.path());
    assert_eq!(
        doc.water_values(),
        WaterValues {
            level: Some(0.0),
            max_depth: Some(300),
            min_alpha: Some(20),
            max_alpha: Some(200),
            use_texture: Some(false),
            base_texture: Some(0),
            refraction_texture: Some(0),
            texture_tiling: Some(1),
        }
    );
    assert_eq!(doc.steepness_limit(), 0.8);
    let set = WaterValues {
        level: Some(-12.5),
        max_depth: Some(450),
        min_alpha: Some(10),
        max_alpha: Some(250),
        use_texture: Some(true),
        base_texture: Some(5),
        refraction_texture: Some(6),
        texture_tiling: Some(7),
    };
    doc.execute(Command::SetWater(set)).unwrap();
    doc.execute(Command::SetSteepnessLimit { limit: 0.65 })
        .unwrap();
    assert_eq!(doc.water_values(), set);
    assert_eq!(doc.steepness_limit(), 0.65);
}
