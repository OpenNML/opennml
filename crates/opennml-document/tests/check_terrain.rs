//! The warnings of the check about the terrain under players and objects, at the seam of the document: a start
//! position under the water level or on a steep tile, an object under the water level whose type neither stands on
//! the water nor swims, a building on a steep tile, an object more than 1000 units away from the terrain. Each with a
//! positive and a negative case (synthetic installation: the edit level of `common`, whose terrain height at world
//! `(x, z)` is `10 x / 128 + 100 z / 128`, water level 40). And how the findings group for the panel of the check: by
//! kind, then by object type. The counts on the original levels are in `corpus_check.rs`.

mod common;

use opennml_document::check::{Finding, FindingKind, KindGroup, Severity};
use opennml_document::{Command, Document, MoveObject, ObjectId, Origin};
use opennml_rda::{GameVersion, Vfs};

/// Types of the game: crate (no module), house (building), tree, rock (nature), swimmer (land and water, module 15),
/// shark (water only), canoe (water, stand flag `ONWATER`), soldier (land only).
const PROPERTY: &str = "[OBJECT]\r\nGUID 10\r\nNAME Kiste\r\n\
GUID 20\r\nNAME Haus\r\nPROPID 3\r\n\
GUID 21\r\nNAME Baum\r\nPROPID 4\r\n\
GUID 22\r\nNAME Fels\r\nPROPID 5\r\n\
GUID 23\r\nNAME Schwimmer\r\nPROPID 0\r\nVALUEID 10003 6 1 272640\r\nPROPID 2\r\nPROPID 15\r\n\
GUID 24\r\nNAME Hai\r\nPROPID 0\r\nVALUEID 10003 6 1 2122752\r\nPROPID 2\r\n\
GUID 25\r\nNAME Kanu\r\nPROPID 0\r\nVALUEID 10003 6 1 2048\r\nPROPID 2\r\nVALUEID 30003 6 1 256\r\n\
GUID 26\r\nNAME Soldat\r\nPROPID 0\r\nVALUEID 10003 6 1 2048\r\nPROPID 2\r\n";

/// The terrain of the edit level at world `(x, z)`.
fn ground(x: f32, z: f32) -> f32 {
    10.0 * x / 128.0 + 100.0 * z / 128.0
}

/// An object block of type `guid` at `(x, y, z)` owned by `color`.
fn object(guid: u32, [x, y, z]: [f32; 3], color: Option<i32>) -> String {
    let color = color.map_or(String::new(), |c| format!("\tOBJ_COLOR {c}\r\n"));
    format!("[OBJECT]\r\n{{\r\n\tOBJ_GUID {guid}\r\n\tOBJ_POSITION {x} {y} {z}\r\n{color}}}\r\n")
}

/// The edit level with `objects` (type, position, owner) in file order instead of its own; ids are 0, 1, ...
fn open_with(objects: &[(u32, [f32; 3], Option<i32>)]) -> (tempfile::TempDir, Vfs, Document) {
    let dir = tempfile::tempdir().unwrap();
    let mut vfs = common::install_edit(dir.path());
    vfs.insert_memory_file("data/gifcon/property.ini", PROPERTY.as_bytes().to_vec());
    let terrain_end = common::EDIT_WLD.find("[OBJECT]").unwrap();
    let mut wld = common::EDIT_WLD[..terrain_end].to_string();
    for &(guid, position, color) in objects {
        wld.push_str(&object(guid, position, color));
    }
    vfs.insert_memory_file("data/levels/edit/edit.wld", wld.into_bytes());
    let doc = Document::open(&vfs, &Origin::Original(common::EDIT_LVL_PATH.into())).unwrap();
    (dir, vfs, doc)
}

/// `(object, slot)` of the findings of `kind`; each is a warning.
fn subjects(findings: &[Finding], kind: FindingKind) -> Vec<(Option<ObjectId>, Option<i32>)> {
    findings
        .iter()
        .filter(|f| f.kind == kind)
        .inspect(|f| assert_eq!(f.severity, Severity::Warning, "{f:?}"))
        .map(|f| (f.object, f.slot))
        .collect()
}

/// The start positions of slot 0 (on land) and slot 1 (the terrain under it below the water level; it stands on
/// the water level, as start positions do).
fn start_positions() -> [(u32, [f32; 3], Option<i32>); 2] {
    [
        (4200, [100.0, ground(100.0, 100.0), 100.0], Some(0)),
        (4200, [300.0, 40.0, 16.0], Some(1)),
    ]
}

#[test]
fn a_start_position_under_the_water_level_is_a_warning() {
    let (_dir, vfs, mut doc) = open_with(&start_positions());
    assert!(ground(300.0, 16.0) < 40.0);
    let findings = doc.check(&vfs);
    let under = subjects(&findings, FindingKind::StartPositionUnderWater);
    assert_eq!(under, [(Some(ObjectId(1)), Some(1))], "{findings:#?}");
    let finding = findings
        .iter()
        .find(|f| f.kind == FindingKind::StartPositionUnderWater)
        .unwrap();
    assert_eq!(finding.args, ["1", "5"]);
    assert_eq!(
        finding.message(GameVersion::English),
        "The start position of slot 1 lies under the water level (depth 5)."
    );

    // On land, the warning is gone.
    doc.execute(Command::SetStartPosition {
        slot: 1,
        x: 300.0,
        z: 300.0,
    })
    .unwrap();
    assert!(subjects(&doc.check(&vfs), FindingKind::StartPositionUnderWater).is_empty());
}

#[test]
fn a_start_position_on_a_steep_tile_is_a_warning() {
    let (_dir, vfs, mut doc) = open_with(&start_positions());
    // The plane of the edit level rises by 100 per tile along z: its tiles point up by about 0.79.
    assert!(subjects(&doc.check(&vfs), FindingKind::StartPositionSteep).is_empty());

    doc.execute(Command::SetSteepnessLimit { limit: 0.9 })
        .unwrap();
    let findings = doc.check(&vfs);
    assert_eq!(
        subjects(&findings, FindingKind::StartPositionSteep),
        [(Some(ObjectId(0)), Some(0)), (Some(ObjectId(1)), Some(1))],
        "{findings:#?}"
    );
    let steep = findings
        .iter()
        .find(|f| f.kind == FindingKind::StartPositionSteep)
        .unwrap();
    assert_eq!(
        steep.message(GameVersion::German),
        "Die Startposition von Platz 0 liegt auf einer steilen Kachel."
    );
}

#[test]
fn an_object_under_the_water_level_whose_type_neither_stands_on_the_water_nor_swims_is_a_warning() {
    let under = |x: f32, z: f32| [x, ground(x, z), z];
    let (_dir, vfs, mut doc) = open_with(&[
        // Under the water level: tree, soldier, rock (nature), swimmer, shark, canoe (stand flag ONWATER), ship
        // (OBJ_ONWATER of the project, at the water level).
        (21, under(64.0, 16.0), None),
        (26, under(192.0, 16.0), Some(0)),
        (22, under(256.0, 16.0), None),
        (23, under(320.0, 16.0), Some(0)),
        (24, under(400.0, 8.0), None),
        (25, [100.0, 40.0, 8.0], Some(0)),
        (12, [128.0, 40.0, 16.0], Some(0)),
        // On land: tree, soldier; a tree floating over the water (the game sets it on the terrain).
        (21, under(64.0, 300.0), None),
        (26, under(192.0, 300.0), Some(0)),
        (21, [224.0, 45.0, 16.0], None),
    ]);
    let findings = doc.check(&vfs);
    assert_eq!(
        subjects(&findings, FindingKind::ObjectUnderWater),
        [
            (Some(ObjectId(0)), None),
            (Some(ObjectId(1)), None),
            (Some(ObjectId(9)), None)
        ],
        "{findings:#?}"
    );
    let tree = findings
        .iter()
        .find(|f| f.kind == FindingKind::ObjectUnderWater)
        .unwrap();
    assert_eq!(tree.args, ["0", "21", "23"]);
    assert_eq!(
        tree.message(GameVersion::English),
        "Object 0 (21) stands under the water level (depth 23), but its type neither stands on the water nor swims."
    );

    // Moved onto land, the tree and the soldier are no longer under water.
    doc.execute(Command::MoveObjects {
        objects: vec![
            MoveObject {
                id: ObjectId(0),
                x: 64.0,
                z: 200.0,
            },
            MoveObject {
                id: ObjectId(1),
                x: 192.0,
                z: 200.0,
            },
        ],
    })
    .unwrap();
    assert_eq!(
        subjects(&doc.check(&vfs), FindingKind::ObjectUnderWater),
        [(Some(ObjectId(9)), None)]
    );
}

/// The warnings under the water level name the depth: the water level minus the terrain height there, rounded up to
/// whole units, at least 1.
#[test]
fn the_warnings_under_the_water_level_name_the_depth() {
    // Terrain 4.2 and 0.3 units below the water level (40) at x = 64.
    let z_at = |depth: f32| (40.0 - depth - 5.0) * 128.0 / 100.0;
    let (deep, shallow) = (z_at(4.2), z_at(0.3));
    assert!((40.0 - ground(64.0, deep) - 4.2).abs() < 1e-3);
    let (_dir, vfs, mut doc) = open_with(&[
        (4200, [100.0, ground(100.0, 100.0), 100.0], Some(0)),
        (4200, [64.0, 40.0, deep], Some(1)),
        (21, [64.0, ground(64.0, deep), deep], None),
        (21, [64.0, ground(64.0, shallow), shallow], None),
    ]);
    let findings = doc.check(&vfs);
    let args = |kind| -> Vec<Vec<String>> {
        findings
            .iter()
            .filter(|f| f.kind == kind)
            .map(|f| f.args.clone())
            .collect()
    };
    assert_eq!(args(FindingKind::StartPositionUnderWater), [["1", "5"]]);
    assert_eq!(
        args(FindingKind::ObjectUnderWater),
        [["2", "21", "5"], ["3", "21", "1"]]
    );
    let start = findings
        .iter()
        .find(|f| f.kind == FindingKind::StartPositionUnderWater)
        .unwrap();
    assert_eq!(
        start.message(GameVersion::English),
        "The start position of slot 1 lies under the water level (depth 5)."
    );
    assert_eq!(
        start.message(GameVersion::German),
        "Die Startposition von Platz 1 liegt unter dem Wasserspiegel (Tiefe 5)."
    );
    let tree = findings
        .iter()
        .find(|f| f.kind == FindingKind::ObjectUnderWater)
        .unwrap();
    assert_eq!(
        tree.message(GameVersion::German),
        "Objekt 2 (21) steht unter dem Wasserspiegel (Tiefe 5), sein Typ steht aber weder auf dem Wasser noch schwimmt er."
    );

    // Moved to 0.3 units below the water level, the start position is 1 deep.
    doc.execute(Command::SetStartPosition {
        slot: 1,
        x: 64.0,
        z: shallow,
    })
    .unwrap();
    let findings = doc.check(&vfs);
    let start = findings
        .iter()
        .find(|f| f.kind == FindingKind::StartPositionUnderWater)
        .unwrap();
    assert_eq!(start.args, ["1", "1"]);
}

/// The editor keeps a type at the water level like the game does: the canoe has only the stand flag `ONWATER` of
/// the game (not `OBJ_ONWATER` of the project), and still stays on the water when moved over it.
#[test]
fn types_with_the_stand_flag_onwater_stay_at_the_water_level() {
    let (_dir, vfs, mut doc) = open_with(&[(25, [100.0, 40.0, 8.0], Some(0))]);
    assert!(ground(300.0, 16.0) < 40.0);
    assert_eq!(doc.ground_height(25, 300.0, 16.0), 40.0);
    assert_eq!(doc.ground_height(26, 300.0, 16.0), ground(300.0, 16.0));
    doc.execute(Command::MoveObjects {
        objects: vec![MoveObject {
            id: ObjectId(0),
            x: 300.0,
            z: 16.0,
        }],
    })
    .unwrap();
    assert_eq!(doc.objects()[0].position, [300.0, 40.0, 16.0]);
    assert!(subjects(&doc.check(&vfs), FindingKind::ObjectUnderWater).is_empty());
}

#[test]
fn a_building_on_a_steep_tile_is_a_warning() {
    let on_land = |x: f32, z: f32| [x, ground(x, z), z];
    let (_dir, vfs, mut doc) = open_with(&[
        (20, on_land(200.0, 200.0), Some(0)),
        (21, on_land(300.0, 200.0), None),
        (26, on_land(400.0, 200.0), Some(0)),
    ]);
    assert!(subjects(&doc.check(&vfs), FindingKind::BuildingOnSteepTile).is_empty());

    doc.execute(Command::SetSteepnessLimit { limit: 0.9 })
        .unwrap();
    let findings = doc.check(&vfs);
    assert_eq!(
        subjects(&findings, FindingKind::BuildingOnSteepTile),
        [(Some(ObjectId(0)), None)],
        "only the house, not the tree and the soldier: {findings:#?}"
    );
    let house = findings
        .iter()
        .find(|f| f.kind == FindingKind::BuildingOnSteepTile)
        .unwrap();
    assert_eq!(
        house.message(GameVersion::German),
        "Gebäude 0 (20) steht auf einer steilen Kachel."
    );
}

/// The check lists its findings in the order of the kinds, whatever the file order of the objects: a tree under the
/// water level first in the file still comes after the building on a steep tile and the crate far from the terrain,
/// and the level without start position comes before all of them.
#[test]
fn the_findings_follow_the_order_of_the_kinds() {
    let on_land = |x: f32, z: f32| [x, ground(x, z), z];
    let (_dir, vfs, mut doc) = open_with(&[
        (21, on_land(64.0, 16.0), None),
        (20, on_land(200.0, 200.0), Some(0)),
        (10, [320.0, ground(320.0, 320.0) + 2000.0, 320.0], None),
    ]);
    doc.execute(Command::SetSteepnessLimit { limit: 0.9 })
        .unwrap();
    let findings = doc.check(&vfs);
    let kinds: Vec<FindingKind> = findings
        .iter()
        .map(|f| f.kind)
        .filter(|k| k.severity() == Severity::Warning)
        .collect();
    assert_eq!(
        kinds,
        [
            FindingKind::MapWithoutStartPositions,
            FindingKind::BuildingOnSteepTile,
            FindingKind::FarFromTerrain,
            FindingKind::ObjectUnderWater,
        ],
        "{findings:#?}"
    );
}

#[test]
fn an_object_more_than_1000_units_away_from_the_terrain_is_a_warning() {
    let h = ground(320.0, 320.0);
    let (_dir, vfs, mut doc) = open_with(&[
        (10, [320.0, h + 1000.5, 320.0], None),
        (10, [320.0, h - 1001.0, 320.0], None),
        // Exactly 1000 above and below: the game still finds the terrain.
        (10, [320.0, h + 1000.0, 320.0], None),
        (10, [320.0, h - 1000.0, 320.0], None),
        (26, [320.0, h, 320.0], Some(0)),
    ]);
    let findings = doc.check(&vfs);
    assert_eq!(
        subjects(&findings, FindingKind::FarFromTerrain),
        [(Some(ObjectId(0)), None), (Some(ObjectId(1)), None)],
        "{findings:#?}"
    );
    let far = findings
        .iter()
        .find(|f| f.kind == FindingKind::FarFromTerrain)
        .unwrap();
    assert_eq!(
        far.message(GameVersion::English),
        "Object 0 (Kiste) lies more than 1000 units above or below the terrain; the game puts it at the water level when it loads the level."
    );

    // Moved, the crate stands on the terrain.
    doc.execute(Command::MoveObjects {
        objects: vec![MoveObject {
            id: ObjectId(0),
            x: 320.0,
            z: 320.0,
        }],
    })
    .unwrap();
    assert_eq!(
        subjects(&doc.check(&vfs), FindingKind::FarFromTerrain),
        [(Some(ObjectId(1)), None)]
    );
}

/// `(kind, objects of the findings directly under the kind, (type name, objects) per type group)`.
type Outline = Vec<(
    FindingKind,
    Vec<Option<ObjectId>>,
    Vec<(String, Vec<ObjectId>)>,
)>;

fn outline(findings: &[Finding], groups: &[KindGroup]) -> Outline {
    groups
        .iter()
        .map(|group| {
            let direct = group.findings.iter().map(|&i| findings[i].object).collect();
            let types = group
                .types
                .iter()
                .map(|t| {
                    let objects = t.findings.iter().map(|&i| findings[i].object.unwrap());
                    (t.name.clone(), objects.collect())
                })
                .collect();
            (group.kind, direct, types)
        })
        .collect()
}

/// The findings group by kind in the order of the kinds, then by object type: types sorted by base module
/// (buildings, units, trains and multi-part objects, resources, trees, nature, unknown last), within one by name;
/// in a group the file order. Findings without object type (an error of the level, a start position) stand directly
/// under their kind.
#[test]
fn the_findings_group_by_kind_and_object_type() {
    let under = |x: f32| [x, ground(x, 16.0), 16.0];
    let (_dir, vfs, doc) = open_with(&[
        (4200, [100.0, ground(100.0, 100.0), 100.0], Some(0)),
        (4200, [300.0, 40.0, 16.0], Some(1)),
        (10, under(32.0), None),
        (21, under(64.0), None),
        (26, under(128.0), Some(0)),
        (20, under(192.0), Some(0)),
        (21, under(256.0), None),
    ]);
    let findings = doc.check(&vfs);
    let groups = doc.group_findings(&findings);
    let id = ObjectId;
    assert_eq!(
        outline(&findings, &groups),
        [
            (FindingKind::LevelRejected, vec![None], vec![]),
            (
                FindingKind::StartPositionUnderWater,
                vec![Some(id(1))],
                vec![]
            ),
            (
                FindingKind::ObjectUnderWater,
                vec![],
                vec![
                    ("20".to_string(), vec![id(5)]),
                    ("26".to_string(), vec![id(4)]),
                    ("21".to_string(), vec![id(3), id(6)]),
                    ("Kiste".to_string(), vec![id(2)]),
                ]
            ),
        ],
        "{findings:#?}"
    );
    let counts: Vec<usize> = groups.iter().map(KindGroup::count).collect();
    assert_eq!(counts, [1, 1, 5]);
}
