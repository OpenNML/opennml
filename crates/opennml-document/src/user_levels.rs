//! The user levels folder as the editor sees it: the folder mounted in the VFS ([`Vfs::mount_user_levels`]), one
//! subfolder per own level holding `<name>.lvl` and the other files of the level.

use std::path::Path;

use opennml_rda::Vfs;

/// Names of all entries (folders and files) directly in the user levels folder of `vfs`; empty without a mounted or
/// existing folder.
pub(crate) fn entry_names(vfs: &Vfs) -> Vec<String> {
    let Some(dir) = vfs.user_levels_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect()
}

/// Base names of the own levels in the user levels folder of `vfs`, as the folders are named on disk, sorted
/// without regard to case: every folder that holds `<folder>.lvl` (any capitalization).
pub fn own_levels(vfs: &Vfs) -> Vec<String> {
    let Some(dir) = vfs.user_levels_dir() else {
        return Vec::new();
    };
    let mut levels: Vec<String> = entry_names(vfs)
        .into_iter()
        .filter(|name| has_lvl(&dir.join(name), name))
        .collect();
    levels.sort_by_key(|name| name.to_lowercase());
    levels
}

/// Does the folder `folder` hold `<name>.lvl` (any capitalization)?
fn has_lvl(folder: &Path, name: &str) -> bool {
    let wanted = format!("{name}.lvl");
    std::fs::read_dir(folder).is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|e| {
            e.file_type().is_ok_and(|t| t.is_file())
                && e.file_name()
                    .to_str()
                    .is_some_and(|f| f.eq_ignore_ascii_case(&wanted))
        })
    })
}
