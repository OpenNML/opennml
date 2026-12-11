//! Brush strokes on the heights at the seam of the editor document: execute, load the file set through the memory
//! layer with the level loader of the game, check the heights inside and outside the brush and the objects; undo and
//! redo (synthetic installation, see `common`).

mod common;

use opennml_document::brush::{Brush, BrushTool, HeightStroke, MAX_STAMPS};
use opennml_document::{Command, CommandError, Document, Origin, START_POSITION_GUID};
use opennml_rda::Vfs;
use opennml_world::level::LevelScene;

/// The edit level (4 x 4 tiles of 128, grid point `(x, z)` at height `10 x + 100 z`, water level 40) with one more
/// object: a crate floating at `(192, 200, 192)`, where the terrain is at 165.
fn open_terrain(dir: &std::path::Path) -> (Vfs, Document) {
    let floating = "[OBJECT]\r\n{\r\n\tOBJ_GUID 10\r\n\tOBJ_NAME \"schwebt\"\r\n\tOBJ_POSITION 192 200 192\r\n}\r\n";
    let files: Vec<(String, Vec<u8>)> = common::edit_level_files()
        .into_iter()
        .map(|(name, bytes)| {
            let name = name.replace("edit", "brush");
            let bytes = if name.ends_with(".wld") {
                [bytes, floating.as_bytes().to_vec()].concat()
            } else {
                bytes
            };
            (format!("data/levels/brush/{name}"), bytes)
        })
        .chain([
            (
                "data/projects/edit.prj".to_string(),
                common::EDIT_PRJ.as_bytes().to_vec(),
            ),
            ("data/r3d/test/kiste.rdo".to_string(), b"model".to_vec()),
            ("data/r3d/test/schiff.rdo".to_string(), b"model".to_vec()),
        ])
        .collect();
    let extra: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, b)| (p.as_str(), b.clone())).collect();
    let vfs = common::install(dir, &extra);
    let doc = Document::open(
        &vfs,
        &Origin::Original("data/levels/brush/brush.lvl".into()),
    )
    .unwrap();
    (vfs, doc)
}

/// File set as (name, bytes) pairs.
fn files(doc: &Document) -> Vec<(String, Vec<u8>)> {
    doc.file_set()
        .into_iter()
        .map(|f| (f.name, f.bytes))
        .collect()
}

/// Height of grid point `(x, z)` before any command.
fn original(x: usize, z: usize) -> f32 {
    10.0 * x as f32 + 100.0 * z as f32
}

fn height(scene: &LevelScene, x: usize, z: usize) -> f32 {
    scene.terrain.vertex(x, z).position.y
}

fn position(scene: &LevelScene, name: &str) -> [f32; 3] {
    scene
        .objects
        .iter()
        .find(|o| o.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no placed object {name}"))
        .position
        .to_array()
}

fn guid_position(scene: &LevelScene, guid: u32) -> [f32; 3] {
    scene
        .objects
        .iter()
        .find(|o| o.guid == guid)
        .unwrap()
        .position
        .to_array()
}

fn start_position(doc: &Document) -> [f32; 3] {
    doc.objects()
        .into_iter()
        .find(|o| o.guid == START_POSITION_GUID)
        .unwrap()
        .position
}

fn brush(radius: f32, strength: f32, falloff: f32) -> Brush {
    Brush {
        radius,
        strength,
        falloff,
    }
}

fn stroke(tool: BrushTool, brush: Brush, points: &[[f32; 2]]) -> Command {
    Command::BrushStroke {
        tool,
        brush,
        points: points.to_vec(),
    }
}

/// Grid points within 1.5 tiles of grid point (2, 2): the 3 x 3 grid points around it.
fn around_2_2(x: usize, z: usize) -> bool {
    (1..=3).contains(&x) && (1..=3).contains(&z)
}

#[test]
fn raising_lifts_the_grid_points_the_brush_hits_and_lowering_sinks_them() {
    for (tool, step) in [(BrushTool::Raise, 64.0), (BrushTool::Lower, -64.0)] {
        let dir = tempfile::tempdir().unwrap();
        let (vfs, mut doc) = open_terrain(dir.path());
        // One point is one stamp: full strength without falloff moves the hit grid points by 64 units (half a tile).
        doc.execute(stroke(tool, brush(1.5, 1.0, 0.0), &[[256.0, 256.0]]))
            .unwrap();

        let scene = doc.scene(&vfs).unwrap();
        for z in 0..=4 {
            for x in 0..=4 {
                let expected = if around_2_2(x, z) {
                    original(x, z) + step
                } else {
                    original(x, z)
                };
                assert_eq!(height(&scene, x, z), expected, "{tool:?} ({x}, {z})");
            }
        }
        assert_eq!(doc.terrain().vertices, scene.terrain.vertices);
    }
}

#[test]
fn smoothing_evens_a_grid_point_out_with_its_neighbours() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_terrain(dir.path());
    doc.execute(Command::SetHeightRect {
        rect: [2, 2, 2, 2],
        height: 1000.0,
    })
    .unwrap();
    // A small brush hits the spike only: it takes the mean of itself and its eight neighbours.
    doc.execute(stroke(
        BrushTool::Smooth,
        brush(0.5, 1.0, 0.0),
        &[[256.0, 256.0]],
    ))
    .unwrap();

    let scene = doc.scene(&vfs).unwrap();
    let neighbours = [110.0, 120.0, 130.0, 210.0, 230.0, 310.0, 320.0, 330.0];
    let mean = (1000.0 + neighbours.iter().sum::<f32>()) / 9.0;
    assert!(
        (height(&scene, 2, 2) - mean).abs() < 1e-3,
        "{}",
        height(&scene, 2, 2)
    );
    for z in 0..=4 {
        for x in 0..=4 {
            if (x, z) != (2, 2) {
                assert_eq!(height(&scene, x, z), original(x, z), "({x}, {z})");
            }
        }
    }
}

#[test]
fn flattening_brings_the_fully_hit_grid_points_to_the_target_height() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_terrain(dir.path());
    // Without falloff every hit grid point is hit fully: at full strength it lands on the target.
    doc.execute(stroke(
        BrushTool::Flatten { height: 500.0 },
        brush(1.5, 1.0, 0.0),
        &[[256.0, 256.0]],
    ))
    .unwrap();
    let scene = doc.scene(&vfs).unwrap();
    for z in 0..=4 {
        for x in 0..=4 {
            let expected = if around_2_2(x, z) {
                500.0
            } else {
                original(x, z)
            };
            assert_eq!(height(&scene, x, z), expected, "({x}, {z})");
        }
    }

    // With falloff the center is hit fully, the grid points in the falloff move towards the target.
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_terrain(dir.path());
    doc.execute(stroke(
        BrushTool::Flatten { height: 500.0 },
        brush(1.5, 1.0, 0.5),
        &[[256.0, 256.0]],
    ))
    .unwrap();
    let scene = doc.scene(&vfs).unwrap();
    assert_eq!(height(&scene, 2, 2), 500.0);
    for (x, z) in [(1, 2), (3, 2), (2, 1), (2, 3), (1, 1), (3, 3)] {
        let h = height(&scene, x, z);
        assert!(original(x, z) < h && h < 500.0, "({x}, {z}): {h}");
    }
    assert_eq!(height(&scene, 0, 2), original(0, 2));
}

#[test]
fn flattening_pulls_towards_the_target_by_the_strength() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_terrain(dir.path());
    // One stamp at a quarter strength without falloff: a quarter of the way to the target.
    doc.execute(stroke(
        BrushTool::Flatten { height: 500.0 },
        brush(1.5, 0.25, 0.0),
        &[[256.0, 256.0]],
    ))
    .unwrap();
    let scene = doc.scene(&vfs).unwrap();
    // (2, 2) is at 220, (1, 1) at 110, (3, 3) at 330.
    assert_eq!(height(&scene, 2, 2), 290.0);
    assert_eq!(height(&scene, 1, 1), 207.5);
    assert_eq!(height(&scene, 3, 3), 372.5);
    assert_eq!(height(&scene, 0, 2), original(0, 2));
}

#[test]
fn the_same_line_with_another_density_of_points_gives_the_same_result() {
    let line = |points: &[[f32; 2]]| {
        let dir = tempfile::tempdir().unwrap();
        let (_vfs, mut doc) = open_terrain(dir.path());
        doc.execute(stroke(BrushTool::Raise, brush(1.0, 0.5, 0.5), points))
            .unwrap();
        files(&doc)
    };
    let two = line(&[[64.0, 256.0], [448.0, 256.0]]);
    let dense: Vec<[f32; 2]> = (0..=12).map(|i| [64.0 + 32.0 * i as f32, 256.0]).collect();
    assert_eq!(line(&dense), two, "twelve segments");
    let uneven = [
        [64.0, 256.0],
        [72.0, 256.0],
        [80.0, 256.0],
        [300.0, 256.0],
        [300.0, 256.0],
        [448.0, 256.0],
    ];
    assert_eq!(line(&uneven), two, "uneven segments and a repeated point");
    // A diagonal whose points are no binary fractions: extra points on the line change nothing either.
    let (start, end) = ([37.3f32, 51.7f32], [455.9f32, 389.1f32]);
    let on_line = |t: f32| {
        [
            start[0] + (end[0] - start[0]) * t,
            start[1] + (end[1] - start[1]) * t,
        ]
    };
    let diagonal = |points: &[[f32; 2]]| {
        let dir = tempfile::tempdir().unwrap();
        let (_vfs, mut doc) = open_terrain(dir.path());
        doc.execute(stroke(BrushTool::Raise, brush(1.3, 0.7, 0.6), points))
            .unwrap();
        files(&doc)
    };
    let two = diagonal(&[start, end]);
    for count in [3, 7, 13, 29] {
        let dense: Vec<[f32; 2]> = (0..=count)
            .map(|i| on_line(i as f32 / count as f32))
            .collect();
        assert_eq!(diagonal(&dense), two, "{count} segments on the diagonal");
    }
    // Stamps follow the line, not only its points.
    assert_ne!(
        line(&[[64.0, 256.0], [448.0, 256.0]]),
        line(&[[64.0, 256.0]])
    );
}

#[test]
fn the_preview_of_a_stroke_point_by_point_equals_the_command() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_terrain(dir.path());
    let points = [[40.0, 300.0], [170.0, 260.0], [190.0, 250.0], [400.0, 90.0]];
    for tool in [
        BrushTool::Raise,
        BrushTool::Smooth,
        BrushTool::Flatten { height: 150.0 },
    ] {
        let brush = brush(1.25, 0.7, 0.6);
        // As a view does while dragging: stamp each new point on its own terrain.
        let mut preview = doc.terrain().clone();
        let mut drag = HeightStroke::new(tool, brush, &preview).unwrap();
        for point in points {
            let heights = drag.push(point).unwrap();
            preview.set_heights(heights);
        }
        doc.execute(stroke(tool, brush, &points)).unwrap();
        assert_eq!(preview.vertices, doc.terrain().vertices, "{tool:?}");
    }
}

#[test]
fn objects_on_the_terrain_follow_a_stroke_and_the_others_stay() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open_terrain(dir.path());
    let before = doc.scene(&vfs).unwrap();
    // Hits the corners of tile (0, 0) and grid point (1, 1), a corner of the tile under the floating crate; a quarter
    // of the full strength raises them by 16 units.
    doc.execute(stroke(
        BrushTool::Raise,
        brush(1.5, 0.25, 0.0),
        &[[64.0, 64.0]],
    ))
    .unwrap();

    let scene = doc.scene(&vfs).unwrap();
    assert_eq!(position(&scene, "kiste_a"), [64.0, 71.0, 64.0]);
    // The start position on tile (0, 0) goes along as well.
    assert_eq!(start_position(&doc), [100.0, 101.9375, 100.0]);
    // A type standing on the water stays at the water level (40): the terrain below rose, but not above it.
    assert_eq!(guid_position(&scene, 12), [128.0, 40.0, 16.0]);
    assert_eq!(position(&scene, "schwebt"), [192.0, 200.0, 192.0]);
    assert_eq!(position(&scene, "kiste_b"), position(&before, "kiste_b"));

    assert!(doc.undo());
    let scene = doc.scene(&vfs).unwrap();
    assert_eq!(position(&scene, "kiste_a"), [64.0, 55.0, 64.0]);
    assert_eq!(start_position(&doc), [100.0, 85.9375, 100.0]);
}

/// While a stroke is dragged a view shows the objects on the terrain at the heights the command will give them.
#[test]
fn the_preview_of_the_objects_on_the_terrain_equals_the_command() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_terrain(dir.path());
    let points = [[64.0, 64.0], [200.0, 180.0]];
    let tool = BrushTool::Raise;
    let brush = brush(1.5, 1.0, 0.3);
    let mut preview = doc.terrain().clone();
    assert_eq!(doc.objects_following(&preview), []);
    let mut drag = HeightStroke::new(tool, brush, &preview).unwrap();
    for point in points {
        preview.set_heights(drag.push(point).unwrap());
    }
    let following = doc.objects_following(&preview);

    let before = doc.objects();
    doc.execute(stroke(tool, brush, &points)).unwrap();
    let moved: Vec<_> = doc
        .objects()
        .into_iter()
        .zip(&before)
        .filter(|(after, before)| after.position != before.position)
        .map(|(after, _)| (after.id, after.position))
        .collect();
    assert!(moved.len() >= 2, "{moved:?}");
    assert_eq!(following, moved);
}

#[test]
fn every_tool_undoes_byte_identical_in_one_step_and_redo_repeats() {
    for tool in [
        BrushTool::Raise,
        BrushTool::Lower,
        BrushTool::Smooth,
        BrushTool::Flatten { height: 120.0 },
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (vfs, mut doc) = open_terrain(dir.path());
        let original = files(&doc);
        let command = stroke(
            tool,
            brush(2.0, 0.8, 0.5),
            &[[30.0, 40.0], [250.0, 300.0], [500.0, 260.0]],
        );
        doc.execute(command.clone()).unwrap();
        let executed = files(&doc);
        assert_ne!(executed, original, "{tool:?} changes the files");
        assert_eq!(doc.next_undo(), Some(&command));

        assert!(doc.undo());
        assert_eq!(
            files(&doc),
            original,
            "{tool:?}: byte-identical after one undo"
        );
        assert!(!doc.undo(), "{tool:?}: one step of the history");
        assert!(doc.redo());
        assert_eq!(files(&doc), executed, "{tool:?}: redo gives the same files");
        assert_eq!(
            doc.terrain().vertices,
            doc.scene(&vfs).unwrap().terrain.vertices
        );
    }
}

#[test]
fn a_stroke_that_hits_no_grid_point_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_terrain(dir.path());
    let original = files(&doc);
    for points in [
        // Outside the map.
        vec![[-1000.0, -1000.0], [-1000.0, 3000.0]],
        // Tile center, the corners are 0.71 tiles away.
        vec![[320.0, 320.0]],
        vec![],
    ] {
        assert_eq!(
            doc.execute(stroke(BrushTool::Raise, brush(0.5, 1.0, 0.0), &points)),
            Err(CommandError::NothingToChange),
            "{points:?}"
        );
    }
    // Flattening ground that has the height already.
    assert_eq!(
        doc.execute(stroke(
            BrushTool::Flatten { height: 0.0 },
            brush(0.5, 1.0, 0.0),
            &[[0.0, 0.0]]
        )),
        Err(CommandError::NothingToChange)
    );
    assert_eq!(files(&doc), original);
    assert!(doc.next_undo().is_none());
    assert!(doc.take_terrain_change().is_empty());
}

#[test]
fn wrong_brushes_and_points_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open_terrain(dir.path());
    let original = files(&doc);
    let point = [[256.0, 256.0]];
    for wrong in [
        brush(0.0, 1.0, 0.5),
        brush(32.5, 1.0, 0.5),
        brush(f32::NAN, 1.0, 0.5),
        brush(1.0, 0.0, 0.5),
        brush(1.0, 1.5, 0.5),
        brush(1.0, 1.0, -0.1),
        brush(1.0, 1.0, 1.1),
    ] {
        assert_eq!(
            doc.execute(stroke(BrushTool::Raise, wrong, &point)),
            Err(CommandError::InvalidBrush),
            "{wrong:?}"
        );
    }
    let good = brush(1.0, 1.0, 0.5);
    assert_eq!(
        doc.execute(stroke(
            BrushTool::Flatten { height: f32::NAN },
            good,
            &point
        )),
        Err(CommandError::NotFinite)
    );
    assert_eq!(
        doc.execute(stroke(
            BrushTool::Raise,
            good,
            &[[256.0, 256.0], [f32::INFINITY, 0.0]]
        )),
        Err(CommandError::NotFinite)
    );
    // Radius 1: a stamp every quarter tile (32 units).
    let far = 32.0 * MAX_STAMPS as f32 + 64.0;
    assert_eq!(
        doc.execute(stroke(
            BrushTool::Raise,
            good,
            &[[256.0, 256.0], [256.0 + far, 256.0]]
        )),
        Err(CommandError::TooManyStamps {
            max: MAX_STAMPS as u32
        })
    );
    assert_eq!(files(&doc), original);
    assert!(doc.next_undo().is_none());
}

#[test]
fn brush_strokes_are_plain_data_with_a_stable_shape() {
    for (tool, json_tool) in [
        (BrushTool::Raise, r#"{"kind":"raise"}"#),
        (BrushTool::Lower, r#"{"kind":"lower"}"#),
        (BrushTool::Smooth, r#"{"kind":"smooth"}"#),
        (
            BrushTool::Flatten { height: 120.5 },
            r#"{"kind":"flatten","height":120.5}"#,
        ),
    ] {
        let command = stroke(tool, brush(2.5, 0.5, 0.25), &[[1.5, 2.0], [300.0, 4.25]]);
        let json = format!(
            r#"{{"op":"brush_stroke","tool":{json_tool},"brush":{{"radius":2.5,"strength":0.5,"falloff":0.25}},"points":[[1.5,2.0],[300.0,4.25]]}}"#
        );
        assert_eq!(serde_json::to_string(&command).unwrap(), json);
        assert_eq!(serde_json::from_str::<Command>(&json).unwrap(), command);
    }
}
