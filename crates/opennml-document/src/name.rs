//! Base names of own levels: the rules a name must meet before a level is saved under it.
//!
//! A base name names the folder of the level in the user levels folder and every file of it, and it is how the game
//! lists the level. So it is kept to what every file system and every lookup handles alike: ASCII letters, digits,
//! `-` and `_`, at most [`MAX_NAME_LEN`] characters, no device name of Windows. It must not be taken by another own
//! level and must not cover an original level (same file stem as a `.lvl` of the installation), both regardless of
//! case.

use opennml_rda::{Vfs, is_user_level_name_char};
use opennml_world::level::level_paths;

use crate::user_levels::entry_names;

/// Longest base name: the level folder and the files in it keep the paths well below the 260 characters of Windows.
pub const MAX_NAME_LEN: usize = 64;

/// Device names of Windows: no file or folder can be called so (with or without extension).
const RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Why a base name cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    #[error("the name is empty")]
    Empty,
    #[error("the name is longer than {MAX_NAME_LEN} characters")]
    TooLong,
    /// The first character that is not an ASCII letter, a digit, `-` or `_`.
    #[error("the name contains the character {0:?} (allowed: A-Z, a-z, 0-9, - and _)")]
    InvalidCharacter(char),
    #[error("the name is a device name of Windows")]
    Reserved,
    #[error("an own level with this name already exists")]
    Taken,
    #[error("an original level has this name")]
    ShadowsOriginal,
    /// The level starts a dialog script of this name; the level script would replace it.
    #[error("a dialog script of the level has this name")]
    ClashesWithDialog,
}

/// The rules on the name alone: the base name rule of the game ([`opennml_rda::is_user_level_name`]: not empty, only
/// ASCII letters, digits, `-` and `_`), plus at most [`MAX_NAME_LEN`] characters and no device name of Windows.
pub fn check_syntax(name: &str) -> Result<(), NameError> {
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if let Some(c) = name.chars().find(|c| !is_user_level_name_char(*c)) {
        return Err(NameError::InvalidCharacter(c));
    }
    if name.len() > MAX_NAME_LEN {
        return Err(NameError::TooLong);
    }
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(name)) {
        return Err(NameError::Reserved);
    }
    Ok(())
}

/// [`check_syntax`], then: no entry of this name in the user levels folder of `vfs` (`own` excepted: the name the
/// level already has there) and no original level with this file stem.
pub fn check_available(vfs: &Vfs, name: &str, own: Option<&str>) -> Result<(), NameError> {
    check_syntax(name)?;
    let is_own = own.is_some_and(|own| own.eq_ignore_ascii_case(name));
    if !is_own
        && entry_names(vfs)
            .iter()
            .any(|e| e.eq_ignore_ascii_case(name))
    {
        return Err(NameError::Taken);
    }
    if level_paths(vfs).iter().any(|path| {
        let file = path.rsplit('/').next().unwrap_or(path);
        file.strip_suffix(".lvl")
            .is_some_and(|stem| stem.eq_ignore_ascii_case(name))
    }) {
        return Err(NameError::ShadowsOriginal);
    }
    Ok(())
}
