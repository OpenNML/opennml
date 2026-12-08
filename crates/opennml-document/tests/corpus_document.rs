//! Opens every shipped level as a document and writes its file set unchanged: every file must be byte-identical to
//! the file of the installation, level script and dialog scripts included. Checks the first installation and, if
//! set, the second one (`NML_GAME_DIR_SECOND`).

use std::path::PathBuf;

use opennml_document::{Document, Origin};
use opennml_rda::Vfs;
use opennml_rda::testutil::corpus_game_dir;
use opennml_world::level::level_paths;

/// Second installation (other edition): `NML_GAME_DIR_SECOND`.
fn second_game_dir() -> Option<PathBuf> {
    std::env::var_os("NML_GAME_DIR_SECOND")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir())
}

/// Counts of one installation: levels, loading screens, level scripts, dialog scripts.
#[derive(Debug, Default, PartialEq)]
struct Counts {
    levels: usize,
    ldg: usize,
    scripts: usize,
    dialogs: usize,
}

fn check_installation(vfs: &Vfs) -> Counts {
    let mut counts = Counts::default();
    for lvl in level_paths(vfs) {
        let doc = Document::open(vfs, &Origin::Original(lvl.clone()))
            .unwrap_or_else(|e| panic!("{lvl}: {e:#}"));
        let dir = lvl.rsplit_once('/').unwrap().0;
        let files = doc.file_set();
        let base = doc.base_name();
        for (i, ext) in ["lvl", "wld", "hlm", "tlm"].iter().enumerate() {
            assert_eq!(files[i].name, format!("{base}.{ext}"), "{lvl}");
        }
        for file in &files {
            let path = format!("{dir}/{}", file.name);
            let original = vfs.read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
            assert!(file.bytes == original, "{path}: not byte-identical");
            assert!(
                !file.name.contains(['/', '\\', ':']),
                "{path}: file name with a separator"
            );
        }
        counts.levels += 1;
        counts.ldg += files.iter().filter(|f| f.name.ends_with(".ldg")).count();
        let scripts = files.iter().filter(|f| f.name.ends_with(".abl")).count();
        let script = files.iter().any(|f| f.name == format!("{base}.abl"));
        counts.scripts += usize::from(script);
        counts.dialogs += scripts - usize::from(script);
    }
    counts
}

#[test]
fn every_original_level_yields_its_files_byte_identical() {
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
        // Measured in both editions: 32 loading screens (as in the format notes), 37 level scripts, 76 dialog
        // scripts started by them.
        let expected = Counts {
            levels: 55,
            ldg: 32,
            scripts: 37,
            dialogs: 76,
        };
        assert_eq!(check_installation(&vfs), expected, "{}", dir.display());
    }
}
