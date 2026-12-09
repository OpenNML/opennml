//! The user levels folder as the editor sees it: the folder mounted in the VFS ([`Vfs::mount_user_levels`]), one
//! subfolder per own level holding `<name>.lvl` and the other files of the level.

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

/// Base names of the own levels in the user levels folder of `vfs`: the levels the game lists
/// ([`Vfs::user_level_names`]), so the editor offers the same ones.
pub fn own_levels(vfs: &Vfs) -> Vec<String> {
    vfs.user_level_names()
}
