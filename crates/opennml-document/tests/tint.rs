//! Tint commands of the editor document at its seam: execute, read the `.hlm` of the file set back and load it with
//! the level loader of the game; undo and redo (synthetic installation, see `common`).

mod common;

use opennml_document::brush::{Brush, BrushTool, PaintCells, PaintStroke};
use opennml_document::{Command, CommandError, Document, Origin};
use opennml_formats::hlm::HlmFile;
use opennml_rda::Vfs;
use opennml_world::terrain::{GridRect, TerrainChange};

/// Project colors: red (`COLOR_DIFFUSE` 0x0000FF) and shadow (0x404040).
const RED: u32 = 20;
const SHADOW: u32 = 21;
/// A color GUID the project file does not know, at grid point (4, 4).
const UNKNOWN: u32 = 0x12345;
const NONE: u32 = u32::MAX;

/// The edit level (4 x 4 tiles of 128, 5 x 5 grid points) with a project of two colors; grid point (1, 1) is tinted
/// red, (4, 4) holds a color GUID the project does not know, all others are untinted.
fn open_tints(dir: &std::path::Path) -> (Vfs, Document) {
    let colors = "[COLOR]\r\n{\r\n\tCOLOR_NAME \"Rot\"\r\n\tCOLOR_GUID 20\r\n\tCOLOR_DIFFUSE 255\r\n}\r\n\
[COLOR]\r\n{\r\n\tCOLOR_NAME \"Schatten\"\r\n\tCOLOR_GUID 21\r\n\tCOLOR_DIFFUSE 4210752\r\n}\r\n";
    let mut hlm = HlmFile::parse(&common::edit_hlm(), 4, 4).unwrap();
    hlm.record_mut(1, 1).color_guid = RED;
    hlm.record_mut(4, 4).color_guid = UNKNOWN;
    let hlm = hlm.to_bytes();
    let mut files: Vec<(String, Vec<u8>)> = common::edit_level_files()
        .into_iter()
        .map(|(name, bytes)| {
            let bytes = if name.ends_with(".hlm") {
                hlm.clone()
            } else {
                bytes
            };
            (format!("data/levels/edit/{name}"), bytes)
        })
        .collect();
    files.push((
        "data/projects/edit.prj".into(),
        [common::EDIT_PRJ, colors].concat().into_bytes(),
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

/// The `COLOR_GUID` of every grid point as the `.hlm` of the file set holds it, z outer, x inner; checks that the
/// document's terrain is the terrain the level loader builds from the file set.
fn tints(vfs: &Vfs, doc: &Document) -> Vec<u32> {
    let scene = doc.scene(vfs).unwrap();
    assert_eq!(
        doc.terrain().vertices,
        scene.terrain.vertices,
        "the document's terrain is the terrain of its files"
    );
    let bytes = doc
        .file_set()
        .into_iter()
        .find(|f| f.name.ends_with(".hlm"))
        .unwrap()
        .bytes;
    HlmFile::parse(&bytes, 4, 4)
        .unwrap()
        .records
        .iter()
        .map(|r| r.color_guid)
        .collect()
}

/// Tints of the level after `set`: `(x, z, color GUID)` changed, all others as at the start.
fn expected(set: &[(usize, usize, u32)]) -> Vec<u32> {
    let mut tints = vec![NONE; 25];
    tints[5 + 1] = RED;
    tints[24] = UNKNOWN;
    for &(x, z, guid) in set {
        tints[z * 5 + x] = guid;
    }
    tints
}

#[test]
fn setting_a_tint_in_a_rect_sets_its_grid_points_only() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_tints(dir.path());
    let original = files(&doc);
    doc.execute(Command::SetTintRect {
        rect: [2, 0, 3, 4],
        color: Some(SHADOW),
    })
    .unwrap();
    let set: Vec<(usize, usize, u32)> = (0..=4)
        .flat_map(|z| (2..=3).map(move |x| (x, z, SHADOW)))
        .collect();
    assert_eq!(tints(&vfs, &doc), expected(&set));
    // The tint of a grid point as the `.hlm` holds it (`None`: no tint).
    assert_eq!(doc.tint(2, 0), Some(SHADOW));
    assert_eq!(doc.tint(1, 1), Some(RED));
    assert_eq!(doc.tint(4, 4), Some(UNKNOWN));
    assert_eq!(doc.tint(0, 0), None);
    assert!(doc.is_modified());
    assert_eq!(
        doc.take_terrain_change(),
        TerrainChange {
            tints: Some(GridRect::new(2, 0, 3, 4)),
            ..TerrainChange::default()
        }
    );
    // Only the color GUIDs change: every other byte of the file set stays.
    let changed: Vec<String> = files(&doc)
        .into_iter()
        .zip(&original)
        .filter(|(after, before)| after != *before)
        .map(|(after, _)| after.0)
        .collect();
    assert_eq!(changed, vec!["edit.hlm".to_string()]);
    let hlm_before = HlmFile::parse(&original_hlm(&original), 4, 4).unwrap();
    let hlm_after = HlmFile::parse(&original_hlm(&files(&doc)), 4, 4).unwrap();
    for (before, after) in hlm_before.records.iter().zip(&hlm_after.records) {
        assert_eq!(before.position, after.position);
        assert_eq!(before.normal, after.normal);
    }
}

fn original_hlm(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    files
        .iter()
        .find(|(name, _)| name.ends_with(".hlm"))
        .unwrap()
        .1
        .clone()
}

#[test]
fn no_tint_removes_the_tints() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_tints(dir.path());
    doc.execute(Command::SetTintRect {
        rect: [0, 0, 4, 4],
        color: None,
    })
    .unwrap();
    assert_eq!(tints(&vfs, &doc), vec![NONE; 25]);
    // The unknown GUID at (4, 4) showed white already: only the red grid point looks different.
    assert_eq!(doc.take_terrain_change().tints, Some(GridRect::point(1, 1)));
}

#[test]
fn undo_of_a_tint_is_byte_identical_and_redo_repeats() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_tints(dir.path());
    let original = files(&doc);
    let original_tints = tints(&vfs, &doc);
    // The rect holds the grid point with the unknown GUID: undo brings its raw value back.
    let command = Command::SetTintRect {
        rect: [3, 3, 4, 4],
        color: Some(RED),
    };
    doc.execute(command.clone()).unwrap();
    let executed = files(&doc);
    doc.take_terrain_change();

    assert!(doc.undo());
    assert_eq!(files(&doc), original, "byte-identical after one undo");
    assert!(!doc.undo(), "one step of the history");
    assert_eq!(tints(&vfs, &doc), original_tints);
    assert_eq!(
        doc.take_terrain_change().tints,
        Some(GridRect::new(3, 3, 4, 4))
    );

    assert!(doc.redo());
    assert_eq!(files(&doc), executed, "redo gives the same files");
    assert_eq!(doc.next_undo(), Some(&command));
}

#[test]
fn wrong_rects_and_unknown_colors_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_tints(dir.path());
    let original = files(&doc);
    // Grid points are 0-4 in both directions.
    for rect in [[0, 0, 5, 4], [0, 0, 4, 5], [2, 0, 1, 3]] {
        assert_eq!(
            doc.execute(Command::SetTintRect {
                rect,
                color: Some(RED)
            }),
            Err(CommandError::InvalidRect {
                rect,
                max_x: 4,
                max_z: 4
            })
        );
    }
    assert_eq!(
        doc.execute(Command::SetTintRect {
            rect: [0, 0, 1, 1],
            color: Some(99),
        }),
        Err(CommandError::UnknownColor(99))
    );
    // The grid points are untinted already: no step of the history.
    assert_eq!(
        doc.execute(Command::SetTintRect {
            rect: [2, 2, 3, 3],
            color: None,
        }),
        Err(CommandError::NothingToChange)
    );
    assert_eq!(files(&doc), original);
    assert!(doc.next_undo().is_none());
    assert!(doc.take_terrain_change().is_empty());
}

#[test]
fn tint_commands_are_plain_data_with_a_stable_shape() {
    for (command, json) in [
        (
            Command::SetTintRect {
                rect: [1, 2, 3, 4],
                color: Some(17),
            },
            r#"{"op":"set_tint_rect","rect":[1,2,3,4],"color":17}"#,
        ),
        (
            Command::SetTintRect {
                rect: [1, 2, 3, 4],
                color: None,
            },
            r#"{"op":"set_tint_rect","rect":[1,2,3,4],"color":null}"#,
        ),
        (
            tint_stroke(Some(21), brush(2.0), &[[1.0, 2.0]]),
            r#"{"op":"brush_stroke","tool":{"kind":"tint","color":21},"brush":{"radius":2.0,"strength":0.5,"falloff":0.25},"points":[[1.0,2.0]]}"#,
        ),
        (
            tint_stroke(None, brush(2.0), &[[1.0, 2.0]]),
            r#"{"op":"brush_stroke","tool":{"kind":"tint","color":null},"brush":{"radius":2.0,"strength":0.5,"falloff":0.25},"points":[[1.0,2.0]]}"#,
        ),
    ] {
        assert_eq!(serde_json::to_string(&command).unwrap(), json);
        assert_eq!(serde_json::from_str::<Command>(json).unwrap(), command);
    }
}

/// A brush of `radius` tiles; strength and falloff do not matter for the tint brush.
fn brush(radius: f32) -> Brush {
    Brush {
        radius,
        strength: 0.5,
        falloff: 0.25,
    }
}

fn tint_stroke(color: Option<u32>, brush: Brush, points: &[[f32; 2]]) -> Command {
    Command::BrushStroke {
        tool: BrushTool::Tint { color },
        brush,
        points: points.to_vec(),
    }
}

#[test]
fn the_tint_brush_tints_the_grid_points_within_the_circle() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_tints(dir.path());
    // Around grid point (2, 2) with a radius just over a tile: itself and its four neighbours.
    doc.execute(tint_stroke(Some(SHADOW), brush(1.01), &[[256.0, 256.0]]))
        .unwrap();
    let set = [
        (2, 1, SHADOW),
        (1, 2, SHADOW),
        (2, 2, SHADOW),
        (3, 2, SHADOW),
        (2, 3, SHADOW),
    ];
    assert_eq!(tints(&vfs, &doc), expected(&set));
    let change = doc.take_terrain_change();
    assert_eq!(change.tints, Some(GridRect::new(1, 1, 3, 3)));
    assert_eq!(change.heights, None, "the heights stay");

    // "No tint" removes the tint of the red grid point (1, 1) and those just painted.
    doc.execute(tint_stroke(
        None,
        brush(1.5),
        &[[128.0, 128.0], [256.0, 256.0]],
    ))
    .unwrap();
    assert_eq!(
        tints(&vfs, &doc),
        expected(&[
            (1, 1, NONE),
            (2, 1, NONE),
            (1, 2, NONE),
            (2, 2, NONE),
            (3, 2, NONE),
            (2, 3, NONE)
        ])
    );
}

#[test]
fn the_preview_of_a_tint_stroke_point_by_point_equals_the_command() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_tints(dir.path());
    let points = [[40.0, 40.0], [200.0, 90.0], [300.0, 380.0]];
    let b = brush(1.2);
    let mut stroke = PaintStroke::new(PaintCells::GridPoints, b, doc.terrain()).unwrap();
    let mut shown = Vec::new();
    for point in points {
        shown.extend(stroke.push(point).unwrap());
    }
    shown.sort_by_key(|&(x, z)| (z, x));
    doc.execute(tint_stroke(Some(SHADOW), b, &points)).unwrap();
    for z in 0..5 {
        for x in 0..5 {
            let painted = doc.terrain().vertex(x, z).color == Some([0x40, 0x40, 0x40]);
            assert_eq!(painted, shown.contains(&(x, z)), "({x}, {z})");
        }
    }
}

#[test]
fn a_tint_stroke_is_one_step_and_its_undo_byte_identical() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_tints(dir.path());
    let original = files(&doc);
    let command = tint_stroke(Some(RED), brush(2.0), &[[100.0, 100.0], [512.0, 512.0]]);
    doc.execute(command.clone()).unwrap();
    let executed = files(&doc);
    assert!(doc.undo());
    assert_eq!(files(&doc), original, "byte-identical after one undo");
    assert!(!doc.undo());
    assert_eq!(tints(&vfs, &doc), expected(&[]));
    assert!(doc.redo());
    assert_eq!(files(&doc), executed);
    assert_eq!(doc.next_undo(), Some(&command));
}

#[test]
fn tint_strokes_that_hit_nothing_or_paint_an_unknown_color_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_tints(dir.path());
    let original = files(&doc);
    for (command, error) in [
        (
            tint_stroke(Some(RED), brush(1.0), &[[-500.0, -500.0], [-300.0, -500.0]]),
            CommandError::NothingToChange,
        ),
        (
            tint_stroke(None, brush(0.5), &[[256.0, 256.0]]),
            CommandError::NothingToChange,
        ),
        (
            tint_stroke(Some(RED), brush(1.0), &[]),
            CommandError::NothingToChange,
        ),
        (
            tint_stroke(Some(99), brush(1.0), &[[100.0, 100.0]]),
            CommandError::UnknownColor(99),
        ),
        (
            tint_stroke(Some(RED), brush(0.0), &[[100.0, 100.0]]),
            CommandError::InvalidBrush,
        ),
    ] {
        assert_eq!(doc.execute(command), Err(error));
    }
    assert_eq!(files(&doc), original);
    assert!(doc.next_undo().is_none());
}

/// The pipette's source: the tint of the grid point nearest to a world position (`Some(None)`: no tint, also for a
/// GUID the project file does not know, which the game draws white); `None` outside the map.
#[test]
fn the_tint_at_a_position_is_that_of_the_nearest_grid_point() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, doc) = open_tints(dir.path());
    assert_eq!(doc.tint_at(128.0, 128.0), Some(Some(RED)));
    assert_eq!(
        doc.tint_at(180.0, 100.0),
        Some(Some(RED)),
        "nearest is (1, 1)"
    );
    assert_eq!(doc.tint_at(200.0, 100.0), Some(None), "nearest is (2, 1)");
    assert_eq!(doc.tint_at(500.0, 500.0), Some(None), "unknown GUID");
    assert_eq!(doc.tint_at(0.0, 0.0), Some(None));
    assert_eq!(doc.tint_at(512.0, 512.0), Some(None), "corner of the map");
    assert_eq!(doc.tint_at(-1.0, 10.0), None);
    assert_eq!(doc.tint_at(10.0, 512.5), None);
}
