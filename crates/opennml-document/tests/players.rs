//! Commands on players, start positions and level defaults at the seam of the document: execute, load the file set
//! through the memory layer with the level loader of the game and read the `.lvl` with the reader of the rules
//! (`parse_level_setup`); undo restores the bytes. The level has the layout of the shipped files.

mod common;

use opennml_document::{Command, CommandError, Document, ObjectId, Origin, Resource, Season};
use opennml_formats::config::{LevelSetup, parse_dropdowns, parse_level_setup};
use opennml_formats::text::decode_cp1252;
use opennml_rda::Vfs;

const LVL_PATH: &str = "data/levels/players/players.lvl";

/// Two players in the layout of the shipped files: Red (slot 0, SPA, human) and Blue (slot 1, ENG, AI), each with
/// starting resources, `[CONFIGDATA]` and `[UPGRADES]`; level defaults 1000 each, summer day.
const LVL: &str = "LEVELFILE V1.08e\r\n\r\nPROJECT_FILE \"Data\\Projects\\edit.prj\"\r\n\r\n[RESOURCES]\r\n{\r\n\tCONFIG_GUID 0\r\n\t{\r\n\t\tCONFIG_LABEL\t\"Holz\"\r\n\t\tCONFIG_ENABLE\tTRUE\r\n\t\tCONFIG_VALUE\t\"1000\"\r\n\t}\r\n\tCONFIG_GUID 1\r\n\t{\r\n\t\tCONFIG_LABEL\t\"Nahrung\"\r\n\t\tCONFIG_ENABLE\tTRUE\r\n\t\tCONFIG_VALUE\t\"1000\"\r\n\t}\r\n\tCONFIG_GUID 2\r\n\t{\r\n\t\tCONFIG_LABEL\t\"Gold\"\r\n\t\tCONFIG_ENABLE\tTRUE\r\n\t\tCONFIG_VALUE\t\"1000\"\r\n\t}\r\n\tCONFIG_GUID 40\r\n\t{\r\n\t\tCONFIG_LABEL\t\"Jahres-/ Tageszeit\"\r\n\t\tCONFIG_ENABLE\tTRUE\r\n\t\tCONFIG_VALUE\t\"Sommer Tag\"\r\n\t}\r\n}\r\n\r\n[NEUTRAL]\r\n{\r\n[CONFIGDATA]\r\n{\r\n}\r\n}\r\n\
[PLAYER]\r\n{\r\n\tPLAYER_NAME \"Red\"\r\n\tPLAYER_PLAYER \"SPA\"\r\n\tPLAYER_TYPE 0\r\n\tPLAYER_COLOR 0\r\n\tPLAYER_LINETOOL 0 128 128 0\r\n[RESOURCES]\r\n{\r\n\tCONFIG_GUID 0\r\n\t{\r\n\t\tCONFIG_LABEL\t\"Holz\"\r\n\t\tCONFIG_ENABLE\tTRUE\r\n\t\tCONFIG_VALUE\t\"500\"\r\n\t}\r\n\tCONFIG_GUID 1\r\n\t{\r\n\t\tCONFIG_LABEL\t\"Nahrung\"\r\n\t\tCONFIG_ENABLE\tTRUE\r\n\t\tCONFIG_VALUE\t\"600\"\r\n\t}\r\n\tCONFIG_GUID 2\r\n\t{\r\n\t\tCONFIG_LABEL\t\"Gold\"\r\n\t\tCONFIG_ENABLE\tTRUE\r\n\t\tCONFIG_VALUE\t\"700\"\r\n\t}\r\n}\r\n[CONFIGDATA]\r\n{\r\n\tOBJECT_GUID 10\r\n\t{\r\n\t\tCONFIG_GUID 14\r\n\t\t{\r\n\t\t\tCONFIG_LABEL\t\"Trefferpunkte\"\r\n\t\t\tCONFIG_ENABLE\tTRUE\r\n\t\t\tCONFIG_VALUE\t\"200\"\r\n\t\t}\r\n\t}\r\n}\r\n[UPGRADES]\r\n{\r\n\tUPGRADE_GUID 456\r\n\t{\r\n\t}\r\n}\r\n[PATTERNS]\r\n{\r\n}\r\n}\r\n\
[PLAYER]\r\n{\r\n\tPLAYER_NAME \"Blue\"\r\n\tPLAYER_PLAYER \"ENG\"\r\n\tPLAYER_TYPE 1\r\n\tPLAYER_COLOR 1\r\n\tPLAYER_LINETOOL 0 128 128 0\r\n[RESOURCES]\r\n{\r\n\tCONFIG_GUID 0\r\n\t{\r\n\t\tCONFIG_LABEL\t\"Holz\"\r\n\t\tCONFIG_ENABLE\tTRUE\r\n\t\tCONFIG_VALUE\t\"800\"\r\n\t}\r\n\tCONFIG_GUID 2\r\n\t{\r\n\t\tCONFIG_LABEL\t\"Gold\"\r\n\t\tCONFIG_ENABLE\tTRUE\r\n\t\tCONFIG_VALUE\t\"900\"\r\n\t}\r\n}\r\n[CONFIGDATA]\r\n{\r\n\tOBJECT_GUID 10\r\n\t{\r\n\t\tCONFIG_GUID 14\r\n\t\t{\r\n\t\t\tCONFIG_LABEL\t\"Trefferpunkte\"\r\n\t\t\tCONFIG_ENABLE\tTRUE\r\n\t\t\tCONFIG_VALUE\t\"350\"\r\n\t\t}\r\n\t}\r\n}\r\n[UPGRADES]\r\n{\r\n\tUPGRADE_GUID 789\r\n\t{\r\n\t}\r\n}\r\n[PATTERNS]\r\n{\r\n}\r\n}\r\n";

/// The edit level of `common` (objects of slots 0 and 1, start position of slot 0 only) with [`LVL`] as its `.lvl`,
/// opened as an original level.
fn open(dir: &std::path::Path) -> (Vfs, Document) {
    let mut vfs = common::install_edit(dir);
    for (name, bytes) in common::edit_level_files() {
        let name = name.replace("edit.", "players.");
        let bytes = if name.ends_with(".lvl") {
            LVL.as_bytes().to_vec()
        } else {
            bytes
        };
        vfs.insert_memory_file(&format!("data/levels/players/{name}"), bytes);
    }
    let doc = Document::open(&vfs, &Origin::Original(LVL_PATH.into())).unwrap();
    (vfs, doc)
}

fn files(doc: &Document) -> Vec<(String, Vec<u8>)> {
    doc.file_set()
        .into_iter()
        .map(|f| (f.name, f.bytes))
        .collect()
}

fn lvl_text(doc: &Document) -> String {
    decode_cp1252(&doc.file_set()[0].bytes)
}

/// The `.lvl` of the file set as the rules read it (dropdown lists of nations and seasons as in `dropdown.ini`).
fn setup(doc: &Document) -> LevelSetup {
    let dropdowns = parse_dropdowns(
        "VALUEGUID 0\nDROPDOWN 0 WID\nDROPDOWN 1 PRI\nDROPDOWN 2 SPA\nDROPDOWN 3 SID\nDROPDOWN 4 ENG\nDROPDOWN 5 PAT\n\n\
         VALUEGUID 40\nDROPDOWN 0 sommer tag\nDROPDOWN 1 sommer nacht\nDROPDOWN 2 winter tag\nDROPDOWN 3 winter nacht\n",
    );
    parse_level_setup(&lvl_text(doc), &Default::default(), &dropdowns).unwrap()
}

/// `(slot, nation index, kind)` of the players the rules read.
fn rule_players(doc: &Document) -> Vec<(u8, i32, i32)> {
    setup(doc)
        .players
        .iter()
        .map(|p| (p.slot, p.nation, p.kind))
        .collect()
}

/// Starting resources of slot `slot` as the rules apply them, last value per resource index (0 gold, 1 wood,
/// 2 food).
fn rule_resources(doc: &Document, slot: u8) -> [i32; 3] {
    let setup = setup(doc);
    let player = setup.players.iter().find(|p| p.slot == slot).unwrap();
    let mut out = [-1; 3];
    for &(index, value) in &player.resources {
        out[index] = value;
    }
    out
}

/// The block of the player in the `.lvl` text from its `[CONFIGDATA]` on to its end.
fn config_and_upgrades(text: &str, name: &str) -> String {
    let start = text.find(&format!("PLAYER_NAME \"{name}\"")).unwrap();
    let config = start + text[start..].find("[CONFIGDATA]").unwrap();
    let end = config + text[config..].find("[PATTERNS]").unwrap();
    text[config..end].to_string()
}

fn add(slot: i32, name: &str, nation: &str, kind: u32) -> Command {
    Command::AddPlayer {
        slot,
        name: name.into(),
        nation: nation.into(),
        kind,
    }
}

#[test]
fn an_added_player_is_a_player_of_the_rules() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open(dir.path());
    let original = files(&doc);
    doc.execute(add(4, "Green", "ENG", 2)).unwrap();

    assert_eq!(rule_players(&doc), [(0, 2, 0), (1, 4, 1), (4, 4, 2)]);
    let scene = doc.scene(&vfs).unwrap();
    let added = &scene.level.players[2];
    assert_eq!((added.name.as_str(), added.color), ("Green", 4));
    // The block of Blue (same nation) with its resources, configuration and upgrades.
    assert_eq!(rule_resources(&doc, 4), rule_resources(&doc, 1));
    let text = lvl_text(&doc);
    assert_eq!(
        config_and_upgrades(&text, "Green"),
        config_and_upgrades(&text, "Blue")
    );
    let players = doc.players();
    assert_eq!(players.len(), 3);
    assert_eq!(players[2].slot, 4);
    assert!(doc.is_modified());

    assert!(doc.undo());
    assert_eq!(files(&doc), original);
    assert!(doc.redo());
    assert_eq!(rule_players(&doc).len(), 3);
}

#[test]
fn removing_a_slot_removes_its_objects_in_the_same_step() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open(dir.path());
    let original = files(&doc);
    let ids: Vec<ObjectId> = doc.objects().iter().map(|o| o.id).collect();
    doc.execute(Command::RemovePlayer { slot: 0 }).unwrap();

    assert_eq!(rule_players(&doc), [(1, 4, 1)]);
    // Crate Kiste_A, the ship and the start position belonged to slot 0.
    let owners: Vec<Option<i32>> = doc.objects().iter().map(|o| o.owner).collect();
    assert_eq!(owners, [Some(1), Some(1)]);
    let scene = doc.scene(&vfs).unwrap();
    assert!(scene.start_points.is_empty());
    assert!(scene.objects.iter().all(|o| o.player == Some(1)));
    // Blue's configuration stays as it was.
    assert_eq!(
        config_and_upgrades(&lvl_text(&doc), "Blue"),
        config_and_upgrades(LVL, "Blue")
    );

    assert!(doc.undo(), "one step");
    assert_eq!(files(&doc), original);
    assert_eq!(
        doc.objects().iter().map(|o| o.id).collect::<Vec<_>>(),
        ids,
        "the objects come back under their ids"
    );
    assert!(doc.redo());
    assert_eq!(doc.objects().len(), 2);
}

#[test]
fn name_nation_and_kind_change_only_their_lines() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open(dir.path());
    let original = files(&doc);
    doc.execute(Command::SetPlayer {
        slot: 1,
        name: Some("Grasvogel".into()),
        nation: Some("SID".into()),
        kind: Some(2),
    })
    .unwrap();
    doc.execute(Command::SetPlayer {
        slot: 0,
        name: None,
        nation: None,
        kind: Some(1),
    })
    .unwrap();

    let expected = LVL
        .replace("\"Blue\"", "\"Grasvogel\"")
        .replace("PLAYER_PLAYER \"ENG\"", "PLAYER_PLAYER \"SID\"")
        .replace("PLAYER_TYPE 1", "PLAYER_TYPE 2")
        .replace("PLAYER_TYPE 0", "PLAYER_TYPE 1");
    // [CONFIGDATA] and [UPGRADES] are byte-identical, also after a change of the nation.
    assert_eq!(lvl_text(&doc), expected);
    assert_eq!(rule_players(&doc), [(0, 2, 1), (1, 3, 2)]);
    let scene = doc.scene(&vfs).unwrap();
    assert_eq!(scene.level.players[1].name, "Grasvogel");

    assert!(doc.undo() && doc.undo());
    assert_eq!(files(&doc), original);
}

#[test]
fn starting_resources_and_level_defaults_reach_the_rules() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open(dir.path());
    let original = files(&doc);
    // Rule order: gold, wood, food.
    assert_eq!(rule_resources(&doc, 0), [700, 500, 600]);
    // Blue has no food of its own: the level default.
    assert_eq!(rule_resources(&doc, 1), [900, 800, 1000]);

    doc.execute(Command::SetStartResource {
        slot: 0,
        resource: Resource::Gold,
        amount: 2500,
    })
    .unwrap();
    doc.execute(Command::SetStartResource {
        slot: 1,
        resource: Resource::Food,
        amount: 50,
    })
    .unwrap();
    doc.execute(Command::SetLevelResource {
        resource: Resource::Wood,
        amount: 3000,
    })
    .unwrap();
    doc.execute(Command::SetLevelResource {
        resource: Resource::Gold,
        amount: 4000,
    })
    .unwrap();
    doc.execute(Command::SetSeason {
        season: Season::WinterNight,
    })
    .unwrap();

    assert_eq!(rule_resources(&doc, 0), [2500, 500, 600]);
    assert_eq!(rule_resources(&doc, 1), [900, 800, 50]);
    let level = setup(&doc).level_resources;
    // The game reads the level defaults through the dropdown list numbered like the resource: wood (list 0,
    // nations) never gives a number, gold (no list) does.
    assert_eq!(level[&0], None);
    assert_eq!(level[&2], Some(4000));
    assert_eq!(level[&40], Some(3), "winter night");
    let text = lvl_text(&doc);
    assert!(text.contains("CONFIG_VALUE\t\"3000\""));
    assert!(text.contains("CONFIG_VALUE\t\"Winter Nacht\""));
    let players = doc.players();
    assert_eq!(players[0].resources.gold, Some(2500));
    assert_eq!(players[1].resources.food, Some(50));
    let defaults = doc.level_defaults();
    assert_eq!(defaults.resources.wood, Some(3000));
    assert_eq!(defaults.resources.gold, Some(4000));
    assert_eq!(defaults.season, Some(Season::WinterNight));
    // Configuration and upgrades stay.
    for name in ["Red", "Blue"] {
        assert_eq!(
            config_and_upgrades(&text, name),
            config_and_upgrades(LVL, name)
        );
    }

    for _ in 0..5 {
        assert!(doc.undo());
    }
    assert_eq!(files(&doc), original);
}

#[test]
fn a_start_position_is_set_once_per_slot() {
    let dir = tempfile::tempdir().unwrap();
    let (vfs, mut doc) = open(dir.path());
    let original = files(&doc);
    let start_objects = |doc: &Document| doc.objects().iter().filter(|o| o.guid == 4200).count();

    // Slot 1 has none: a new start position object on the terrain (10 * 2 + 100 * 3).
    doc.execute(Command::SetStartPosition {
        slot: 1,
        x: 256.0,
        z: 384.0,
    })
    .unwrap();
    assert_eq!(start_objects(&doc), 2);
    let added = doc.players()[1].start_position;
    assert_eq!(added, Some([256.0, 320.0, 384.0]));
    let id = doc.objects().last().unwrap().id;
    // Slot 0 has one: it moves.
    doc.execute(Command::SetStartPosition {
        slot: 0,
        x: 128.0,
        z: 128.0,
    })
    .unwrap();
    assert_eq!(start_objects(&doc), 2);

    let scene = doc.scene(&vfs).unwrap();
    assert_eq!(scene.start_points[&0].to_array(), [128.0, 110.0, 128.0]);
    assert_eq!(scene.start_points[&1].to_array(), [256.0, 320.0, 384.0]);

    assert!(doc.undo() && doc.undo());
    assert_eq!(files(&doc), original);
    // Redo gives the start position its id again.
    assert!(doc.redo());
    assert_eq!(doc.objects().last().unwrap().id, id);
}

#[test]
fn invalid_player_commands_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (_vfs, mut doc) = open(dir.path());
    let original = files(&doc);
    let set_name = |name: &str| Command::SetPlayer {
        slot: 0,
        name: Some(name.into()),
        nation: None,
        kind: None,
    };
    let cases = [
        (add(1, "x", "ENG", 1), CommandError::SlotTaken(1)),
        (add(8, "x", "ENG", 1), CommandError::InvalidSlot(8)),
        (add(-1, "x", "ENG", 1), CommandError::InvalidSlot(-1)),
        (
            add(2, "x", "XYZ", 1),
            CommandError::UnknownNation("XYZ".into()),
        ),
        (add(2, "x", "ENG", 3), CommandError::UnknownKind(3)),
        (
            add(2, "say \"hi\"", "ENG", 1),
            CommandError::InvalidText("say \"hi\"".into()),
        ),
        (Command::RemovePlayer { slot: 5 }, CommandError::NoPlayer(5)),
        (
            set_name("two\r\nlines"),
            CommandError::InvalidText("two\r\nlines".into()),
        ),
        (
            Command::SetPlayer {
                slot: 0,
                name: None,
                nation: None,
                kind: None,
            },
            CommandError::NothingToChange,
        ),
        (
            Command::SetStartResource {
                slot: 3,
                resource: Resource::Gold,
                amount: 1,
            },
            CommandError::NoPlayer(3),
        ),
        // A slot without a player may get a start position (the validation warns); only slots outside 0-7 are
        // refused.
        (
            Command::SetStartPosition {
                slot: 8,
                x: 1.0,
                z: 1.0,
            },
            CommandError::InvalidSlot(8),
        ),
        (
            Command::SetStartPosition {
                slot: 0,
                x: f32::NAN,
                z: 1.0,
            },
            CommandError::NotFinite,
        ),
    ];
    for (command, error) in cases {
        assert_eq!(doc.execute(command.clone()), Err(error), "{command:?}");
        assert_eq!(files(&doc), original);
    }
    // The last player cannot go.
    doc.execute(Command::RemovePlayer { slot: 1 }).unwrap();
    assert_eq!(
        doc.execute(Command::RemovePlayer { slot: 0 }),
        Err(CommandError::LastPlayer)
    );
    // At most eight players: every slot is taken then.
    for slot in 1..8 {
        doc.execute(add(slot, "x", "WID", 1)).unwrap();
    }
    assert_eq!(doc.players().len(), 8);
    assert_eq!(
        doc.execute(add(3, "x", "WID", 1)),
        Err(CommandError::SlotTaken(3))
    );
}

#[test]
fn player_commands_are_plain_data_with_a_stable_shape() {
    let cases = [
        (
            add(3, "Green", "SID", 1),
            r#"{"op":"add_player","slot":3,"name":"Green","nation":"SID","kind":1}"#,
        ),
        (
            Command::RemovePlayer { slot: 2 },
            r#"{"op":"remove_player","slot":2}"#,
        ),
        (
            Command::SetPlayer {
                slot: 1,
                name: None,
                nation: Some("PAT".into()),
                kind: Some(2),
            },
            r#"{"op":"set_player","slot":1,"nation":"PAT","kind":2}"#,
        ),
        (
            Command::SetStartResource {
                slot: 0,
                resource: Resource::Food,
                amount: 1500,
            },
            r#"{"op":"set_start_resource","slot":0,"resource":"food","amount":1500}"#,
        ),
        (
            Command::SetLevelResource {
                resource: Resource::Wood,
                amount: 0,
            },
            r#"{"op":"set_level_resource","resource":"wood","amount":0}"#,
        ),
        (
            Command::SetSeason {
                season: Season::SummerNight,
            },
            r#"{"op":"set_season","season":"summer_night"}"#,
        ),
        (
            Command::SetStartPosition {
                slot: 4,
                x: 100.5,
                z: 20.0,
            },
            r#"{"op":"set_start_position","slot":4,"x":100.5,"z":20.0}"#,
        ),
    ];
    for (command, json) in cases {
        assert_eq!(serde_json::to_string(&command).unwrap(), json);
        assert_eq!(serde_json::from_str::<Command>(json).unwrap(), command);
    }
}
