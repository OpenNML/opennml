//! Own levels in the user levels folder: an original level copied there by hand under a new name loads through its
//! virtual path like the original (dialog scripts from the same folder included) and starts as a match; the rules
//! checksum covers the files of the user levels folder and of the memory layer.

use std::path::{Path, PathBuf};

use opennml_rda::testutil::corpus_game_dir;
use opennml_rda::{Vfs, normalize_path, user_level_path};
use opennml_sim::rules::Rules;
use opennml_sim::save::checksum;
use opennml_sim::setup::{MatchSetup, new_match};
use opennml_sim::tick::step;
use opennml_world::level::load_level;

/// Campaign map with a level script and dialog scripts in its folder.
const SCENARIO: &str = "data/levels/kampagne1/kamp1-1/kamp1-1.lvl";
/// Multiplayer map without a script; its folder holds all multiplayer maps.
const MAP: &str = "data/levels/multiplayer/[2players]-tintebariver.lvl";

/// The installations to check: `NML_GAME_DIR` and, if set, `NML_GAME_DIR_SECOND`.
fn game_dirs() -> Vec<PathBuf> {
    let second = std::env::var_os("NML_GAME_DIR_SECOND")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir());
    corpus_game_dir().into_iter().chain(second).collect()
}

/// Copies the level `lvl` of the installation by hand into `levels/<base>/`: the files of the level renamed to
/// `<base>.*` (spelled as given), the other scripts of its folder (dialogs) unchanged.
fn copy_level(vfs: &Vfs, lvl: &str, levels: &Path, base: &str) {
    let (dir, file) = lvl.rsplit_once('/').unwrap();
    let stem = file.strip_suffix(".lvl").unwrap();
    let target = levels.join(base);
    std::fs::create_dir_all(&target).unwrap();
    for (_, entry) in vfs.files() {
        let path = normalize_path(&entry.path);
        let Some(name) = path
            .strip_prefix(dir)
            .and_then(|rest| rest.strip_prefix('/'))
            .filter(|name| !name.contains('/'))
        else {
            continue;
        };
        let (name_stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
        let copied = if name_stem == stem {
            format!("{base}.{ext}")
        } else if ext == "abl" {
            name.to_string()
        } else {
            continue;
        };
        std::fs::write(target.join(copied), vfs.read(&path).unwrap()).unwrap();
    }
}

/// Rules of the level `lvl`.
fn load_rules(vfs: &Vfs, lvl: &str) -> Rules {
    let scene = load_level(vfs, lvl).unwrap_or_else(|e| panic!("{lvl}: {e:#}"));
    Rules::load(vfs, &scene, "DEU").unwrap_or_else(|e| panic!("{lvl}: {e:#}"))
}

/// Starts a match on the level `lvl` with `setup` and runs it for 200 steps; checksum at the end.
fn run_match(vfs: &Vfs, lvl: &str, setup: &MatchSetup) -> (Rules, u64) {
    let rules = load_rules(vfs, lvl);
    let mut state = new_match(&rules, setup).unwrap_or_else(|e| panic!("{lvl}: {e}"));
    for _ in 0..200 {
        step(&mut state, &rules, &[]);
    }
    assert_eq!(state.tick, 100, "{lvl}");
    (rules, checksum(&state))
}

#[test]
fn copied_original_level_loads_from_the_user_folder_and_starts_a_match() {
    let dirs = game_dirs();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let user = tempfile::tempdir().unwrap();
        let levels = user.path().join("levels");
        let mut vfs = Vfs::open_game_dir(&dir).unwrap();
        vfs.mount_user_levels(&levels);
        for (original, base) in [(SCENARIO, "My_Mission"), (MAP, "river-2")] {
            copy_level(&vfs, original, &levels, base);
            let own = user_level_path(base);

            let original_scene = load_level(&vfs, original).unwrap();
            let own_scene = load_level(&vfs, &own).unwrap();
            assert_eq!(own_scene.lvl_path, own);
            assert_eq!(own_scene.objects, original_scene.objects, "{own}");
            assert_eq!(own_scene.start_points, original_scene.start_points, "{own}");

            // The setup comes from the menu, not from the path (the default derives the mode from
            // `/multiplayer/` in the path): both matches start with the setup of the original.
            let setup = MatchSetup::default_for(&load_rules(&vfs, original));
            let (original_rules, original_checksum) = run_match(&vfs, original, &setup);
            let (own_rules, own_checksum) = run_match(&vfs, &own, &setup);
            assert_eq!(own_checksum, original_checksum, "{own}: same match");

            let script = |rules: &Rules| {
                (
                    rules.scripts.level.as_ref().map(|s| s.checksum),
                    rules
                        .scripts
                        .dialogs
                        .iter()
                        .map(|(name, s)| (name.clone(), s.checksum))
                        .collect::<Vec<_>>(),
                )
            };
            assert_eq!(script(&own_rules), script(&original_rules), "{own}");
            if original == SCENARIO {
                assert!(own_rules.scripts.level.is_some());
                assert!(!own_rules.scripts.dialogs.is_empty());
                let folder = format!("userlevels:/{}/", base.to_lowercase());
                for dialog in own_rules.scripts.dialogs.values() {
                    assert!(dialog.path.starts_with(&folder), "{}", dialog.path);
                }
            }
        }
    }
}

#[test]
fn rules_checksum_covers_user_folder_and_memory_layer() {
    let Some(dir) = corpus_game_dir() else {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    };
    let user = tempfile::tempdir().unwrap();
    let levels = user.path().join("levels");
    let mut vfs = Vfs::open_game_dir(&dir).unwrap();
    vfs.mount_user_levels(&levels);
    copy_level(&vfs, SCENARIO, &levels, "mission");
    let own = user_level_path("mission");
    let logic = |vfs: &Vfs| {
        let scene = load_level(vfs, &own).unwrap();
        Rules::load(vfs, &scene, "DEU").unwrap().checksums.logic
    };
    let base = logic(&vfs);

    // A dialog script of the user folder, changed on disk.
    let rules = Rules::load(&vfs, &load_level(&vfs, &own).unwrap(), "DEU").unwrap();
    let dialog = rules.scripts.dialogs.values().next().unwrap().path.clone();
    let file = levels
        .join("mission")
        .join(dialog.rsplit_once('/').unwrap().1);
    let bytes = std::fs::read(&file).unwrap();
    let mut changed = bytes.clone();
    changed.extend_from_slice(b"\r\n");
    std::fs::write(&file, &changed).unwrap();
    let on_disk = logic(&vfs);
    assert_ne!(on_disk, base, "changed dialog in the user folder");
    std::fs::write(&file, &bytes).unwrap();
    assert_eq!(logic(&vfs), base);

    // The same change in the memory layer, then the same bytes as on disk.
    vfs.insert_memory_file(&dialog, changed);
    assert_eq!(
        logic(&vfs),
        on_disk,
        "memory file counts like the disk file"
    );
    vfs.insert_memory_file(&dialog, bytes);
    assert_eq!(logic(&vfs), base);

    // A memory file over an archive file counts as well.
    let project = "data/projects/nml-wiese.prj";
    let mut prj = vfs.read(project).unwrap();
    prj.extend_from_slice(b"\r\n");
    vfs.insert_memory_file(project, prj);
    assert_ne!(logic(&vfs), base, "memory file over the archive");
}
