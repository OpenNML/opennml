//! A new level from a random map on the installation: its file set holds the heights and ground textures of the
//! generator, one player and one start position per player slot, every generated object on the ground; it goes through
//! the level loader, the rules and the start of a match as a test play starts it, and the same inputs give the same
//! bytes. Checks the first installation and, if set, the second one (`NML_GAME_DIR_SECOND`).

use std::path::PathBuf;

use opennml_document::new_level::{NewLevel, NewLevelError, RandomMapLevel, random_map_choices};
use opennml_document::{
    CommandError, Document, NamedFile, Origin, START_POSITION_GUID, Season, Severity, TestPlayKind,
};
use opennml_formats::hlm::HlmFile;
use opennml_formats::tlm::parse_tlm;
use opennml_randommap::{RandomMapSpec, generate, load_types};
use opennml_rda::Vfs;
use opennml_rda::testutil::corpus_game_dir;
use opennml_sim::rules::Rules;
use opennml_sim::setup::new_match;
use opennml_sim::tick::step;
use opennml_world::level::load_level;

/// Steps of the test run (five game seconds).
const STEPS: usize = 100;

fn installations() -> Vec<PathBuf> {
    let second = std::env::var_os("NML_GAME_DIR_SECOND")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir());
    corpus_game_dir().into_iter().chain(second).collect()
}

/// Every map type once, every size, landscape and time of day at least once, player counts up to the size's highest.
fn levels() -> Vec<RandomMapLevel> {
    let level = |seed: &str, size, terrain, landscape, daytime, players| RandomMapLevel {
        seed: seed.into(),
        size,
        terrain,
        landscape,
        daytime,
        players,
    };
    vec![
        level("Islands", 128, 3, 0, 0, 4),
        level("OpenNML", 64, 0, 4, 1, 2),
        level("flach", 64, 1, 2, 1, 2),
        level("Hochland 7", 128, 2, 1, 0, 3),
        level("Seen", 64, 4, 3, 1, 2),
        level("rivers", 256, 5, 3, 0, 8),
    ]
}

fn spec(level: &RandomMapLevel) -> RandomMapSpec {
    RandomMapSpec {
        seed_text: level.seed.clone(),
        size: match level.size {
            64 => 0,
            128 => 1,
            _ => 2,
        },
        players: level.players as i32,
        terrain: level.terrain,
        landscape: level.landscape,
        daytime: level.daytime,
        game_type: 0,
    }
}

fn file<'a>(files: &'a [NamedFile], extension: &str) -> &'a [u8] {
    &files
        .iter()
        .find(|f| f.name.ends_with(extension))
        .unwrap_or_else(|| panic!("no {extension}"))
        .bytes
}

#[test]
fn a_level_from_a_random_map_holds_the_generated_map_and_plays() {
    let dirs = installations();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let types = load_types(&vfs).unwrap();
        for level in levels() {
            let what = format!("{}: {level:?}", dir.display());
            let map = generate(&vfs, &types, &spec(&level)).unwrap();
            let doc = Document::new_level(&vfs, &NewLevel::RandomMap(level.clone())).unwrap();
            assert_eq!(doc.origin(), &Origin::New, "{what}");
            assert!(!doc.is_modified(), "{what}");

            // Heights and ground textures of the file set are those of the generator.
            let files = doc.file_set();
            let dim = level.size;
            let hlm = HlmFile::parse(file(&files, ".hlm"), dim, dim).unwrap();
            let heights: Vec<f32> = hlm.records.iter().map(|r| r.position[1]).collect();
            assert_eq!(heights, map.heights, "{what}");
            let tlm = parse_tlm(file(&files, ".tlm"), dim, dim).unwrap();
            assert_eq!(tlm.guids, map.tiles, "{what}");

            // Always "Sommer Tag", as the game's random maps (they have no `.lvl`), whatever the landscape and the
            // time of day.
            assert_eq!(
                doc.level_defaults().season,
                Some(Season::SummerDay),
                "{what}"
            );

            // One player per slot up to the player count, with the defaults of "add player".
            let players = doc.players();
            let slots: Vec<i32> = players.iter().map(|p| p.slot).collect();
            assert_eq!(
                slots,
                (0..level.players as i32).collect::<Vec<_>>(),
                "{what}"
            );
            for p in &players {
                assert_eq!(
                    (p.nation.as_str(), p.kind),
                    ("WID", 0),
                    "{what}: slot {}",
                    p.slot
                );
                assert!(
                    p.name.ends_with(&(p.slot + 1).to_string()),
                    "{what}: {}",
                    p.name
                );
            }

            // One start position per slot, in the area the generator gives the slot.
            let objects = doc.objects();
            for slot in 0..level.players as i32 {
                let starts: Vec<_> = objects
                    .iter()
                    .filter(|o| o.guid == START_POSITION_GUID && o.owner == Some(slot))
                    .collect();
                assert_eq!(starts.len(), 1, "{what}: slot {slot}");
                let area = map.player_areas[slot as usize];
                let [x, _, z] = starts[0].position;
                let (dx, dz) = (x - area.cx as f32 * 128.0, z - area.cz as f32 * 128.0);
                let reach = area.min_size.max(1) as f32 * 128.0;
                assert!(
                    (dx * dx + dz * dz).sqrt() <= reach,
                    "{what}: slot {slot} starts at {x} {z}, area {area:?}"
                );
            }
            assert!(
                !objects
                    .iter()
                    .any(|o| o.guid == START_POSITION_GUID && o.owner >= Some(level.players as i32)),
                "{what}"
            );

            // Every generated object, on the ground as placing puts it.
            let generated = map
                .objects
                .iter()
                .filter(|o| o.guid != START_POSITION_GUID)
                .count();
            let placed = objects
                .iter()
                .filter(|o| o.guid != START_POSITION_GUID)
                .count();
            assert_eq!(placed, generated, "{what}");
            for o in &objects {
                let [x, y, z] = o.position;
                let ground = doc.ground_height(o.guid, x, z);
                assert!((y - ground).abs() < 1e-3, "{what}: {o:?} ground {ground}");
            }

            // The check finds no error; the test play loads, the rules take it and a match runs.
            let errors: Vec<_> = doc
                .check(&vfs)
                .into_iter()
                .filter(|f| f.severity == Severity::Error)
                .collect();
            assert!(errors.is_empty(), "{what}: {errors:?}");
            let play = doc.test_play(&vfs, None).unwrap();
            assert_eq!(play.kind, TestPlayKind::Map, "{what}");
            let scene = load_level(&play.vfs, &play.level_path).unwrap();
            assert_eq!(scene.world.terrain.dim_x, level.size, "{what}");
            let rules = Rules::load(&play.vfs, &scene, "DEU").unwrap();
            let mut state = new_match(&rules, &play.setup(&rules)).unwrap();
            for _ in 0..STEPS {
                step(&mut state, &rules, &[]);
            }
            assert_eq!(state.steps, STEPS as u64, "{what}");
            for slot in 0..level.players as usize {
                assert!(state.players[slot].slot_active, "{what}: slot {slot}");
            }

            // The same inputs give the same bytes.
            let again = Document::new_level(&vfs, &NewLevel::RandomMap(level.clone())).unwrap();
            let names = |files: &[NamedFile]| -> Vec<(String, Vec<u8>)> {
                files
                    .iter()
                    .map(|f| (f.name.clone(), f.bytes.clone()))
                    .collect()
            };
            assert_eq!(names(&again.file_set()), names(&files), "{what}");
        }
    }
}

#[test]
fn a_map_type_landscape_or_time_of_day_the_installation_lacks_makes_no_level() {
    let dirs = installations();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    let vfs = Vfs::open_game_dir(&dirs[0]).unwrap();
    let base = levels().remove(0);
    for (field, level, allowed) in [
        (
            "terrain",
            RandomMapLevel {
                terrain: 6,
                ..base.clone()
            },
            "0-5",
        ),
        (
            "landscape",
            RandomMapLevel {
                landscape: 5,
                ..base.clone()
            },
            "0-4",
        ),
        (
            "daytime",
            RandomMapLevel {
                daytime: 2,
                ..base.clone()
            },
            "0-1",
        ),
    ] {
        match Document::new_level(&vfs, &NewLevel::RandomMap(level)) {
            Err(NewLevelError::Invalid(CommandError::InvalidTerrainValue {
                field: f,
                allowed: a,
                ..
            })) => assert_eq!((f.as_str(), a.as_str()), (field, allowed)),
            other => panic!("{field}: {:?}", other.map(|_| ())),
        }
    }
}

#[test]
fn the_choices_of_a_random_map_name_its_map_types_landscapes_and_times_of_day() {
    let dirs = installations();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        let choices = random_map_choices(&vfs).unwrap();
        assert_eq!(
            choices.terrains,
            [
                "continental",
                "flatland",
                "Highland",
                "Islands",
                "Lakes",
                "Rivers"
            ]
        );
        assert_eq!(
            choices.landscapes,
            ["CARIBBEAN", "PRAIRIE", "DESERT", "WINTER", "MEADOW"]
        );
        assert_eq!(choices.daytimes, ["DAY", "NIGHT"]);
    }
}
