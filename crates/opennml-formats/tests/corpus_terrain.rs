//! Reads the height map (`.hlm`) and texture map (`.tlm`) of every shipped level and writes them back unchanged:
//! the result must be byte-identical. Checks the first installation and, if set, the second one
//! (`NML_GAME_DIR_SECOND`).

use std::path::PathBuf;

use opennml_formats::hlm::HlmFile;
use opennml_formats::text::decode_cp1252;
use opennml_formats::tlm::parse_tlm;
use opennml_formats::wld::parse_world;
use opennml_rda::testutil::corpus_game_dir;
use opennml_rda::{Vfs, normalize_path};

/// Second installation (other edition): `NML_GAME_DIR_SECOND`.
fn second_game_dir() -> Option<PathBuf> {
    std::env::var_os("NML_GAME_DIR_SECOND")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir())
}

/// Round trip of all levels of one installation; returns the number of grid points with a non-zero unknown
/// field (`0x18` or `0x1C`).
fn check_installation(vfs: &Vfs) -> usize {
    let levels: Vec<String> = vfs
        .files()
        .map(|(_, e)| normalize_path(&e.path))
        .filter(|p| p.ends_with(".lvl"))
        .collect();
    assert_eq!(levels.len(), 55);
    let read = |path: &str| vfs.read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut unknown_set = 0;
    for lvl in &levels {
        let base = lvl.strip_suffix(".lvl").unwrap();
        let world = parse_world(&decode_cp1252(&read(&format!("{base}.wld"))))
            .unwrap_or_else(|e| panic!("{base}.wld: {e}"));
        let (dim_x, dim_z) = (world.terrain.dim_x, world.terrain.dim_z);

        let hlm_path = format!("{base}.hlm");
        let bytes = read(&hlm_path);
        let hlm =
            HlmFile::parse(&bytes, dim_x, dim_z).unwrap_or_else(|e| panic!("{hlm_path}: {e}"));
        assert!(
            hlm.to_bytes() == bytes,
            "{hlm_path}: round trip not byte-identical"
        );
        unknown_set += hlm
            .records
            .iter()
            .filter(|r| r.unknown_18 != 0 || r.unknown_1c != 0)
            .count();

        let tlm_path = format!("{base}.tlm");
        let bytes = read(&tlm_path);
        let tlm = parse_tlm(&bytes, dim_x, dim_z).unwrap_or_else(|e| panic!("{tlm_path}: {e}"));
        assert!(
            tlm.to_bytes() == bytes,
            "{tlm_path}: round trip not byte-identical"
        );
    }
    unknown_set
}

#[test]
fn hlm_and_tlm_of_all_levels_round_trip_byte_identical() {
    let dirs: Vec<PathBuf> = corpus_game_dir()
        .into_iter()
        .chain(second_game_dir())
        .collect();
    if dirs.is_empty() {
        eprintln!("Original installation not found - corpus test skipped");
        return;
    }
    for dir in dirs {
        let vfs = Vfs::open_game_dir(&dir).unwrap();
        // The 4 points with memory garbage in `0x18`/`0x1C` (both editions) survive the round trip.
        assert_eq!(check_installation(&vfs), 4, "{}", dir.display());
    }
}
