//! Access to the RDA archives of No Man's Land ("Resource File V1.0").

mod archive;
mod error;
mod gamedir;
#[doc(hidden)]
pub mod testutil;
mod version;
mod vfs;

pub use archive::{Archive, Entry};
pub use error::RdaError;
pub use gamedir::{
    Candidate, Found, REMEMBERED_FILE, Rejection, SearchInput, Source, Strictness, Tried, USER_DIR,
    USER_LEVELS_DIR, candidates, check_candidate, check_choice, find_game_dir, read_remembered,
    remembered_file, remembered_file_from, search, user_dir, user_dir_from, user_levels_dir,
    write_remembered,
};
pub use version::{GameVersion, detect_version};
pub use vfs::{
    ReadEntry, ReadLog, USER_LEVELS_ROOT, Vfs, is_user_level_name, is_user_level_name_char,
    normalize_path, user_level_path,
};
