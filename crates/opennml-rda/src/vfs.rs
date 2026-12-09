//! Virtual file system over all archives of an installation.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::{Archive, Entry, RdaError};

/// Normalizes a game path: surrounding whitespace removed, `\` -> `/`, empty and `.` segments
/// removed (including a leading `./` and `/`), lowercase. `..` is kept (see
/// [`Vfs::loose_file`]).
pub fn normalize_path(path: &str) -> String {
    path.trim()
        .replace('\\', "/")
        .split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .collect::<Vec<_>>()
        .join("/")
        .to_lowercase()
}

/// First segment of the virtual paths of the user levels folder ([`Vfs::mount_user_levels`]): the file
/// `<folder>/<level>/<file>` has the path `userlevels:/<level>/<file>`. A `:` never occurs in a path of the
/// installation, so the prefix covers no original file.
pub const USER_LEVELS_ROOT: &str = "userlevels:";

/// Normalized path of the `.lvl` of the own level with base name `base` in the user levels folder:
/// `userlevels:/<base>/<base>.lvl`. The other files of the level (`.wld`, `.hlm`, `.tlm`, scripts) lie next to it,
/// so the level loads like an original level.
pub fn user_level_path(base: &str) -> String {
    normalize_path(&format!("{USER_LEVELS_ROOT}/{base}/{base}.lvl"))
}

/// Is `c` allowed in the base name of an own level: an ASCII letter, a digit, `-` or `_`?
pub fn is_user_level_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

/// Is `name` a valid base name of an own level: not empty, only characters of [`is_user_level_name_char`]?
pub fn is_user_level_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(is_user_level_name_char)
}

/// All archives of an installation plus loose files in the game directory, the user levels folder and the
/// memory layer.
///
/// Rules as in the original (`docs/formats/rda.md`): archives `nml0.rda`, `nml1.rda`, ... are
/// loaded in ascending order up to the first missing number, a later archive overrides
/// earlier entries with the same path, and a loose file on disk takes precedence over all
/// archives. Additions of the reimplementation: the user levels folder lies under its own prefix
/// ([`USER_LEVELS_ROOT`]) beside them, and the memory layer lies above everything. Nothing is ever written.
#[derive(Debug, Clone)]
pub struct Vfs {
    archives: Vec<Archive>,
    index: BTreeMap<String, (usize, usize)>,
    /// Loose files in the game directory (normalized path -> file), read once when opening;
    /// empty for [`Vfs::from_archives`].
    loose: BTreeMap<String, PathBuf>,
    /// Folder mounted under [`USER_LEVELS_ROOT`] ([`Vfs::mount_user_levels`]); looked up on every access.
    user_levels: Option<PathBuf>,
    /// Memory layer: files held in memory (normalized path -> bytes), above all other layers. Each value of the
    /// VFS has its own; a clone copies the map and shares the bytes.
    memory: BTreeMap<String, Arc<[u8]>>,
    /// Set in clones made by [`Vfs::recording`]: every [`Vfs::read`] is noted in each of them (a recording of a
    /// recording notes in both logs).
    logs: Vec<ReadLog>,
}

/// One file read through a recording [`Vfs`] (see [`Vfs::recording`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadEntry {
    /// Normalized game path ([`normalize_path`]), as the lookup in [`Vfs::read`] uses it.
    pub path: String,
    /// FNV-1a 64 of the bytes read; `None` if reading failed (missing file, I/O error). If a path
    /// was read several times, the last result counts.
    pub hash: Option<u64>,
}

/// Shared record of the reads of a recording [`Vfs`] and its clones.
#[derive(Debug, Clone, Default)]
pub struct ReadLog {
    entries: Arc<Mutex<BTreeMap<String, Option<u64>>>>,
}

impl ReadLog {
    /// The files read so far, ascending by path, one entry per path.
    pub fn take(&self) -> Vec<ReadEntry> {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries
            .iter()
            .map(|(path, hash)| ReadEntry {
                path: path.clone(),
                hash: *hash,
            })
            .collect()
    }

    fn note(&self, path: String, hash: Option<u64>) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.insert(path, hash);
    }
}

/// FNV-1a 64 (offset `0xcbf29ce484222325`, prime `0x100000001b3`).
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

impl Vfs {
    /// Opens `nml0.rda`, `nml1.rda`, ... (case-insensitive) up to the first missing number
    /// and includes the loose files of the directory.
    pub fn open_game_dir(dir: impl AsRef<Path>) -> Result<Self, RdaError> {
        let dir = dir.as_ref();
        let io_err = |e: std::io::Error| RdaError::Io {
            path: dir.to_path_buf(),
            source: e,
        };
        let mut items = Vec::new();
        for item in std::fs::read_dir(dir).map_err(io_err)? {
            let item = item.map_err(io_err)?;
            items.push((
                item.file_name().to_string_lossy().to_lowercase(),
                item.path(),
            ));
        }
        // For names that differ only in case (possible only on case-sensitive file systems), the
        // smallest path wins.
        items.sort();
        let mut by_name = BTreeMap::new();
        for (name, path) in items {
            by_name.entry(name).or_insert(path);
        }
        let mut archives = Vec::new();
        while let Some(path) = by_name.remove(&format!("nml{}.rda", archives.len())) {
            archives.push(Archive::open(path)?);
        }
        if archives.is_empty() {
            return Err(RdaError::NoArchives(dir.to_path_buf()));
        }
        let mut vfs = Self::from_archives(archives);
        vfs.loose = index_loose_files(dir)?;
        Ok(vfs)
    }

    /// Builds the VFS from archives in load order (later ones override earlier ones), without loose
    /// files.
    pub fn from_archives(archives: Vec<Archive>) -> Self {
        let mut index = BTreeMap::new();
        for (ai, archive) in archives.iter().enumerate() {
            for (ei, entry) in archive.entries().iter().enumerate() {
                index.insert(normalize_path(&entry.path), (ai, ei));
            }
        }
        Self {
            archives,
            index,
            loose: BTreeMap::new(),
            user_levels: None,
            memory: BTreeMap::new(),
            logs: Vec::new(),
        }
    }

    pub fn archives(&self) -> &[Archive] {
        &self.archives
    }

    /// Number of effective archive files (without loose files).
    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// Looks up a file in the archives (for loose files see [`Vfs::loose_file`]); case,
    /// separators, and a leading `./` do not matter.
    pub fn get(&self, path: &str) -> Option<(&Archive, &Entry)> {
        let &(ai, ei) = self.index.get(&normalize_path(path))?;
        let archive = &self.archives[ai];
        Some((archive, &archive.entries()[ei]))
    }

    /// Loose file in the game directory for a game path (case-insensitive). The index is built
    /// when opening; the VFS does not see files created later. Paths with `..` never find
    /// anything.
    pub fn loose_file(&self, path: &str) -> Option<PathBuf> {
        self.loose.get(&normalize_path(path)).cloned()
    }

    /// Does the file exist in one of the layers (memory, user levels folder, loose or archive)?
    pub fn exists(&self, path: &str) -> bool {
        let key = normalize_path(path);
        if self.memory.contains_key(&key) {
            return true;
        }
        match user_levels_rest(&key) {
            Some(rest) => self.user_level_file(rest).is_some(),
            None => self.loose.contains_key(&key) || self.index.contains_key(&key),
        }
    }

    /// Mounts the folder `dir` (the user's own levels, one subfolder per level) under [`USER_LEVELS_ROOT`],
    /// replacing an earlier mount. The folder need not exist; it is looked up on every access (case-insensitive
    /// per path segment), so levels copied in or saved later are found. Paths that would leave the folder (`..`)
    /// find nothing.
    pub fn mount_user_levels(&mut self, dir: impl Into<PathBuf>) {
        self.user_levels = Some(dir.into());
    }

    /// The folder mounted with [`Vfs::mount_user_levels`].
    pub fn user_levels_dir(&self) -> Option<&Path> {
        self.user_levels.as_deref()
    }

    /// Base names of the own levels in the mounted user levels folder, as the folders are named on disk: every
    /// subfolder with a valid name ([`is_user_level_name`]) that holds a `<name>.lvl` (case-insensitive, so
    /// [`user_level_path`] finds it). Sorted by lowercase name; of folders whose names differ only in case only the
    /// one the VFS reads is listed. Empty without a mount or without the folder.
    pub fn user_level_names(&self) -> Vec<String> {
        let Some(entries) = self
            .user_levels
            .as_ref()
            .and_then(|dir| std::fs::read_dir(dir).ok())
        else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter(|item| item.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|item| item.file_name().to_str().map(str::to_string))
            .filter(|name| is_user_level_name(name))
            .collect();
        // The VFS takes the smallest path among case variants (`user_level_file`).
        names.sort();
        names.dedup_by(|later, earlier| later.eq_ignore_ascii_case(earlier));
        names.retain(|name| self.exists(&user_level_path(name)));
        names.sort_by_key(|name| name.to_ascii_lowercase());
        names
    }

    /// Puts a file into the memory layer (added or replaced). It covers a file of the same path in every other
    /// layer and is read like one; nothing is written to disk.
    pub fn insert_memory_file(&mut self, path: &str, bytes: impl Into<Arc<[u8]>>) {
        self.memory.insert(normalize_path(path), bytes.into());
    }

    /// Removes a file from the memory layer; `false` if there was none. A covered file is visible again.
    pub fn remove_memory_file(&mut self, path: &str) -> bool {
        self.memory.remove(&normalize_path(path)).is_some()
    }

    /// Empties the memory layer.
    pub fn clear_memory_files(&mut self) {
        self.memory.clear();
    }

    /// Reads a file: first from the memory layer, then a path under [`USER_LEVELS_ROOT`] only from the user levels
    /// folder, any other path loose from disk, otherwise from the effective archive.
    pub fn read(&self, path: &str) -> Result<Vec<u8>, RdaError> {
        let result = self.read_unrecorded(path);
        if !self.logs.is_empty() {
            let (path, hash) = (
                normalize_path(path),
                result.as_ref().ok().map(|bytes| fnv1a64(bytes)),
            );
            for log in &self.logs {
                log.note(path.clone(), hash);
            }
        }
        result
    }

    /// A clone that notes every [`Vfs::read`] in the returned [`ReadLog`]; the original stays
    /// unchanged and notes nothing. Clones of the clone share the log. If `self` is itself recording, its
    /// logs keep noting the reads of the clone as well.
    pub fn recording(&self) -> (Vfs, ReadLog) {
        let log = ReadLog::default();
        let mut vfs = self.clone();
        vfs.logs.push(log.clone());
        (vfs, log)
    }

    /// Normalized paths of the loose files that shadow an archive entry of the same name,
    /// ascending.
    pub fn overriding_loose_files(&self) -> Vec<String> {
        self.loose
            .keys()
            .filter(|key| self.index.contains_key(*key))
            .cloned()
            .collect()
    }

    /// Clone with the loose file `game_path` pointing to `disk` (added or replaced); for tests
    /// that need a second installation without copying one.
    pub(crate) fn with_loose(&self, game_path: &str, disk: &Path) -> Vfs {
        let mut vfs = self.clone();
        vfs.loose
            .insert(normalize_path(game_path), disk.to_path_buf());
        vfs
    }

    /// File on disk for the part `rest` of a path under [`USER_LEVELS_ROOT`]: per segment the entry of the folder
    /// whose lowercase name equals the segment (the smallest path if several differ only in case), the last one a
    /// file. `..` and `.` never match an entry.
    fn user_level_file(&self, rest: &str) -> Option<PathBuf> {
        let mut current = self.user_levels.clone()?;
        let segments: Vec<&str> = rest.split('/').collect();
        for (i, segment) in segments.iter().enumerate() {
            let last = i + 1 == segments.len();
            current = std::fs::read_dir(&current)
                .ok()?
                .flatten()
                .filter(|item| item.file_name().to_string_lossy().to_lowercase() == *segment)
                .map(|item| item.path())
                .filter(|path| {
                    std::fs::metadata(path)
                        .is_ok_and(|m| if last { m.is_file() } else { m.is_dir() })
                })
                .min()?;
        }
        Some(current)
    }

    fn read_unrecorded(&self, path: &str) -> Result<Vec<u8>, RdaError> {
        let key = normalize_path(path);
        if let Some(bytes) = self.memory.get(&key) {
            return Ok(bytes.to_vec());
        }
        if let Some(rest) = user_levels_rest(&key) {
            let file = self
                .user_level_file(rest)
                .ok_or_else(|| RdaError::NotFound(path.to_string()))?;
            return std::fs::read(&file).map_err(|source| RdaError::Io { path: file, source });
        }
        if let Some(file) = self.loose_file(path) {
            return std::fs::read(&file).map_err(|source| RdaError::Io { path: file, source });
        }
        let (archive, entry) = self
            .get(path)
            .ok_or_else(|| RdaError::NotFound(path.to_string()))?;
        archive.read(entry)
    }

    /// All effective archive files (without loose files), sorted by normalized path.
    pub fn files(&self) -> impl Iterator<Item = (&Archive, &Entry)> + '_ {
        self.index.values().map(|&(ai, ei)| {
            let archive = &self.archives[ai];
            (archive, &archive.entries()[ei])
        })
    }
}

/// The part after `userlevels:/` of a normalized path, `None` for a path outside the user levels folder (or the
/// bare root).
fn user_levels_rest(key: &str) -> Option<&str> {
    key.strip_prefix(USER_LEVELS_ROOT)?.strip_prefix('/')
}

/// Reads all files under `dir` recursively (key: normalized path relative to `dir`).
/// For paths that differ only in case (possible only on case-sensitive file systems), the
/// smallest path wins.
fn index_loose_files(dir: &Path) -> Result<BTreeMap<String, PathBuf>, RdaError> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(current) = pending.pop() {
        let entries = std::fs::read_dir(&current).map_err(|source| RdaError::Io {
            path: current.clone(),
            source,
        })?;
        for item in entries.flatten() {
            let path = item.path();
            match item.file_type() {
                Ok(t) if t.is_dir() => pending.push(path),
                Ok(t) if t.is_file() => {
                    if let Ok(relative) = path.strip_prefix(dir) {
                        let key = normalize_path(&relative.to_string_lossy());
                        found.push((key, path));
                    }
                }
                _ => {}
            }
        }
    }
    found.sort();
    let mut index = BTreeMap::new();
    for (key, path) in found {
        index.entry(key).or_insert(path);
    }
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{TestFile, build_rda};

    fn game_dir(archives: &[(&str, &[TestFile<'_>])]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, files) in archives {
            std::fs::write(dir.path().join(name), build_rda(files)).unwrap();
        }
        dir
    }

    #[test]
    fn normalize_path_unifies_game_spellings() {
        assert_eq!(
            normalize_path(r".\Data\R3D\Wid\x.RDO"),
            "data/r3d/wid/x.rdo"
        );
        assert_eq!(normalize_path("/data/Menü/A.dlg"), "data/menü/a.dlg");
        assert_eq!(
            normalize_path("data/config/gebäude.cfg"),
            "data/config/gebäude.cfg"
        );
    }

    #[test]
    fn normalize_path_collapses_and_trims() {
        assert_eq!(normalize_path(" data//r3d/./x.rdo "), "data/r3d/x.rdo");
        assert_eq!(normalize_path(r".\.\Data\\Levels\"), "data/levels");
        assert_eq!(normalize_path("a/../b"), "a/../b");
        assert_eq!(normalize_path(""), "");
    }

    #[test]
    fn exists_sees_loose_and_archive_files() {
        let dir = game_dir(&[(
            "NML0.RDA",
            &[TestFile {
                path: "data/a.txt",
                data: b"x",
                compress: false,
            }],
        )]);
        std::fs::create_dir(dir.path().join("Data")).unwrap();
        std::fs::write(dir.path().join("Data").join("Loose.TXT"), b"l").unwrap();
        let vfs = Vfs::open_game_dir(dir.path()).unwrap();
        assert!(vfs.exists(r".\DATA\A.txt"));
        assert!(vfs.exists("data/loose.txt"));
        assert!(!vfs.exists("data/missing.txt"));
        assert!(!vfs.exists("data"));
    }

    /// Empty archives `NML<n>.RDA` for all numbers in `numbers`.
    fn add_empty_archives(dir: &Path, numbers: impl IntoIterator<Item = u32>) {
        for n in numbers {
            std::fs::write(dir.join(format!("NML{n}.RDA")), build_rda(&[])).unwrap();
        }
    }

    #[test]
    fn later_archive_number_overrides_earlier() {
        // As in the original (RdaVfs_LoadArchives @ 0x0057E830): nml0, nml1, ... in ascending
        // order, a later archive overrides the map entry of an earlier one.
        let dir = game_dir(&[
            (
                "nml10.rda",
                &[TestFile {
                    path: "data/a.txt",
                    data: b"ten",
                    compress: true,
                }],
            ),
            (
                "NML2.RDA",
                &[
                    TestFile {
                        path: "data/a.txt",
                        data: b"two",
                        compress: false,
                    },
                    TestFile {
                        path: "data/b.txt",
                        data: b"only two",
                        compress: false,
                    },
                ],
            ),
        ]);
        add_empty_archives(dir.path(), (0..10).filter(|&n| n != 2));
        std::fs::write(dir.path().join("NML.exe"), b"no archive").unwrap();
        let vfs = Vfs::open_game_dir(dir.path()).unwrap();
        assert_eq!(vfs.archives().len(), 11);
        assert_eq!(vfs.read("data/a.txt").unwrap(), b"ten");
        assert_eq!(vfs.read("data/b.txt").unwrap(), b"only two");
        assert_eq!(vfs.len(), 2);
    }

    #[test]
    fn archive_numbers_stop_at_first_gap() {
        // The original stops at the first missing `nml<n>.rda`; later numbers are not
        // loaded, nor are spellings with a leading zero.
        let dir = game_dir(&[
            (
                "NML3.RDA",
                &[TestFile {
                    path: "data/three.txt",
                    data: b"3",
                    compress: false,
                }],
            ),
            (
                "nml01.rda",
                &[TestFile {
                    path: "data/zero-one.txt",
                    data: b"01",
                    compress: false,
                }],
            ),
        ]);
        add_empty_archives(dir.path(), [0, 1]);
        let vfs = Vfs::open_game_dir(dir.path()).unwrap();
        assert_eq!(vfs.archives().len(), 2);
        assert!(vfs.get("data/three.txt").is_none());
        assert!(vfs.get("data/zero-one.txt").is_none());

        let without_zero = game_dir(&[("NML1.RDA", &[])]);
        assert!(matches!(
            Vfs::open_game_dir(without_zero.path()),
            Err(RdaError::NoArchives(_))
        ));
    }

    #[test]
    fn loose_file_overrides_archive() {
        // RdaVfs_OpenFile @ 0x0057EBC0 first tries CFile::Open on disk.
        let dir = game_dir(&[(
            "NML0.RDA",
            &[TestFile {
                path: "data/a.txt",
                data: b"archive",
                compress: true,
            }],
        )]);
        std::fs::create_dir(dir.path().join("DATA")).unwrap();
        std::fs::write(dir.path().join("DATA").join("a.txt"), b"loose").unwrap();
        let vfs = Vfs::open_game_dir(dir.path()).unwrap();
        assert_eq!(vfs.read("data/a.txt").unwrap(), b"loose");
        assert_eq!(vfs.read(r".\Data\A.TXT").unwrap(), b"loose");
    }

    #[test]
    fn loose_files_without_archive_entry_are_readable() {
        let dir = game_dir(&[("NML0.RDA", &[])]);
        let music = dir.path().join("DATA").join("MUSIC");
        std::fs::create_dir_all(&music).unwrap();
        std::fs::write(music.join("TITLE.OGG"), b"ogg").unwrap();
        let vfs = Vfs::open_game_dir(dir.path()).unwrap();
        assert_eq!(vfs.read("data/music/title.ogg").unwrap(), b"ogg");
        assert_eq!(
            vfs.loose_file("Data/Music/Title.ogg").unwrap(),
            music.join("TITLE.OGG")
        );
        // Directories and paths outside the game directory do not count.
        assert!(vfs.loose_file("data/music").is_none());
        assert!(vfs.loose_file("../x").is_none());
        assert!(matches!(vfs.read("data/music"), Err(RdaError::NotFound(_))));
    }

    #[test]
    fn from_archives_has_no_loose_files() {
        let dir = game_dir(&[("NML0.RDA", &[])]);
        std::fs::write(dir.path().join("a.txt"), b"loose").unwrap();
        let archive = Archive::open(dir.path().join("NML0.RDA")).unwrap();
        let vfs = Vfs::from_archives(vec![archive]);
        assert!(vfs.loose_file("a.txt").is_none());
        assert!(matches!(vfs.read("a.txt"), Err(RdaError::NotFound(_))));
    }

    #[test]
    fn lookup_ignores_case_separators_and_dot_prefix() {
        let dir = game_dir(&[(
            "NML0.RDA",
            &[TestFile {
                path: "data/config/gebäude.cfg",
                data: b"x",
                compress: true,
            }],
        )]);
        let vfs = Vfs::open_game_dir(dir.path()).unwrap();
        assert_eq!(vfs.read(r".\DATA\Config\GEBÄUDE.cfg").unwrap(), b"x");
        let (_, entry) = vfs.get("data/config/gebäude.cfg").unwrap();
        assert_eq!(entry.path, "data/config/gebäude.cfg");
    }

    #[test]
    fn files_are_sorted_and_deduplicated() {
        let dir = game_dir(&[
            (
                "NML0.RDA",
                &[
                    TestFile {
                        path: "b.txt",
                        data: b"1",
                        compress: false,
                    },
                    TestFile {
                        path: "a.txt",
                        data: b"1",
                        compress: false,
                    },
                ],
            ),
            (
                "NML1.RDA",
                &[TestFile {
                    path: "B.TXT",
                    data: b"2",
                    compress: false,
                }],
            ),
        ]);
        let vfs = Vfs::open_game_dir(dir.path()).unwrap();
        let paths: Vec<_> = vfs.files().map(|(_, e)| e.path.clone()).collect();
        assert_eq!(paths, ["a.txt", "B.TXT"]);
    }

    #[test]
    fn missing_file_and_empty_dir_are_errors() {
        let dir = game_dir(&[("NML0.RDA", &[])]);
        let vfs = Vfs::open_game_dir(dir.path()).unwrap();
        assert!(matches!(vfs.read("absent.txt"), Err(RdaError::NotFound(p)) if p == "absent.txt"));

        let empty = tempfile::tempdir().unwrap();
        assert!(matches!(
            Vfs::open_game_dir(empty.path()),
            Err(RdaError::NoArchives(_))
        ));
    }

    /// Installation with `data/a.txt` and `data/b.txt` in the archive.
    fn two_files() -> (tempfile::TempDir, Vfs) {
        let dir = game_dir(&[(
            "NML0.RDA",
            &[
                TestFile {
                    path: "data/a.txt",
                    data: b"alpha",
                    compress: true,
                },
                TestFile {
                    path: "data/b.txt",
                    data: b"beta",
                    compress: false,
                },
            ],
        )]);
        let vfs = Vfs::open_game_dir(dir.path()).unwrap();
        (dir, vfs)
    }

    #[test]
    fn fnv1a64_matches_reference_values() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn recording_lists_every_read_once() {
        let (_dir, vfs) = two_files();
        let (rec, log) = vfs.recording();
        assert_eq!(rec.read("data/a.txt").unwrap(), b"alpha");
        assert_eq!(rec.read(r".\DATA\A.TXT").unwrap(), b"alpha");
        assert!(rec.read("data/missing.txt").is_err());
        assert_eq!(
            log.take(),
            [
                ReadEntry {
                    path: "data/a.txt".into(),
                    hash: Some(fnv1a64(b"alpha")),
                },
                ReadEntry {
                    path: "data/missing.txt".into(),
                    hash: None,
                },
            ]
        );
    }

    #[test]
    fn recording_does_not_touch_the_original() {
        let (_dir, vfs) = two_files();
        let (rec, log) = vfs.recording();
        vfs.read("data/b.txt").unwrap();
        assert!(log.take().is_empty());
        rec.clone().read("data/b.txt").unwrap();
        assert_eq!(log.take().len(), 1, "clones of the recorder share the log");
        let (_other, other_log) = vfs.recording();
        assert!(other_log.take().is_empty());
    }

    #[test]
    fn recording_of_a_recording_notes_in_both_logs() {
        let (_dir, vfs) = two_files();
        let (outer, outer_log) = vfs.recording();
        outer.read("data/a.txt").unwrap();
        let (inner, inner_log) = outer.recording();
        inner.read("data/b.txt").unwrap();
        let paths = |log: &ReadLog| log.take().into_iter().map(|e| e.path).collect::<Vec<_>>();
        assert_eq!(paths(&inner_log), ["data/b.txt"]);
        assert_eq!(paths(&outer_log), ["data/a.txt", "data/b.txt"]);
    }

    #[test]
    fn overriding_loose_files_lists_only_shadowed_entries() {
        let (dir, _) = two_files();
        std::fs::create_dir(dir.path().join("Data")).unwrap();
        std::fs::write(dir.path().join("Data").join("B.TXT"), b"loose b").unwrap();
        std::fs::write(dir.path().join("Data").join("A.TXT"), b"loose a").unwrap();
        std::fs::write(dir.path().join("Data").join("new.txt"), b"new").unwrap();
        let vfs = Vfs::open_game_dir(dir.path()).unwrap();
        assert_eq!(vfs.overriding_loose_files(), ["data/a.txt", "data/b.txt"]);
        assert_eq!(vfs.read("data/b.txt").unwrap(), b"loose b");
    }

    #[test]
    fn clone_reads_the_same_bytes() {
        let (_dir, vfs) = two_files();
        let copy = vfs.clone();
        for path in ["data/a.txt", "data/b.txt"] {
            assert_eq!(copy.read(path).unwrap(), vfs.read(path).unwrap());
        }
        assert_eq!(copy.len(), vfs.len());
    }

    #[test]
    fn memory_file_covers_archive_and_loose_file() {
        let (dir, _) = two_files();
        std::fs::create_dir(dir.path().join("Data")).unwrap();
        std::fs::write(dir.path().join("Data").join("A.TXT"), b"loose a").unwrap();
        let mut vfs = Vfs::open_game_dir(dir.path()).unwrap();
        vfs.insert_memory_file(r".\Data\A.txt", b"memory a".to_vec());
        vfs.insert_memory_file("data/b.txt", b"memory b".to_vec());
        vfs.insert_memory_file("Test/New.LVL", b"new".to_vec());
        assert_eq!(vfs.read("data/a.txt").unwrap(), b"memory a");
        assert_eq!(vfs.read("DATA/B.TXT").unwrap(), b"memory b");
        assert_eq!(vfs.read("test/new.lvl").unwrap(), b"new");
        assert!(vfs.exists("test/new.lvl"));

        assert!(vfs.remove_memory_file("data/a.txt"));
        assert!(!vfs.remove_memory_file("data/a.txt"));
        assert_eq!(vfs.read("data/a.txt").unwrap(), b"loose a");
        vfs.clear_memory_files();
        assert_eq!(vfs.read("data/b.txt").unwrap(), b"beta");
        assert!(!vfs.exists("test/new.lvl"));
    }

    #[test]
    fn memory_files_belong_to_their_vfs_value() {
        let (_dir, vfs) = two_files();
        let mut changed = vfs.clone();
        changed.insert_memory_file("data/a.txt", b"memory".to_vec());
        let copy = changed.clone();
        changed.insert_memory_file("data/a.txt", b"later".to_vec());
        assert_eq!(vfs.read("data/a.txt").unwrap(), b"alpha");
        assert_eq!(copy.read("data/a.txt").unwrap(), b"memory");
        assert_eq!(changed.read("data/a.txt").unwrap(), b"later");
    }

    /// Installation with `data/a.txt` and `data/b.txt` plus a user folder whose `levels` holds the level `Mine`
    /// (`.lvl` and a dialog script), mounted.
    struct UserLevels {
        game: tempfile::TempDir,
        user: tempfile::TempDir,
        vfs: Vfs,
    }

    impl UserLevels {
        fn levels(&self) -> PathBuf {
            self.user.path().join("levels")
        }
    }

    fn with_user_levels() -> UserLevels {
        let (game, mut vfs) = two_files();
        let user = tempfile::tempdir().unwrap();
        let mine = user.path().join("levels").join("Mine");
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::write(mine.join("Mine.LVL"), b"own level").unwrap();
        std::fs::write(mine.join("dialog1.abl"), b"own dialog").unwrap();
        vfs.mount_user_levels(user.path().join("levels"));
        UserLevels { game, user, vfs }
    }

    #[test]
    fn user_levels_prefix_reads_files_of_the_user_folder() {
        let u = with_user_levels();
        let (levels, vfs) = (u.levels(), &u.vfs);
        assert_eq!(user_level_path("Mine"), "userlevels:/mine/mine.lvl");
        assert_eq!(vfs.read(&user_level_path("Mine")).unwrap(), b"own level");
        assert_eq!(
            vfs.read(r"USERLEVELS:\mine\Dialog1.ABL").unwrap(),
            b"own dialog"
        );
        assert!(vfs.exists("userlevels:/mine/mine.lvl"));
        assert!(!vfs.exists("userlevels:/mine"));
        assert!(!vfs.exists("userlevels:/mine/absent.abl"));
        assert!(matches!(
            vfs.read("userlevels:/mine/absent.abl"),
            Err(RdaError::NotFound(_))
        ));
        assert_eq!(vfs.user_levels_dir(), Some(levels.as_path()));

        // A level copied in later is found without mounting again.
        let later = levels.join("later");
        std::fs::create_dir(&later).unwrap();
        std::fs::write(later.join("later.lvl"), b"later").unwrap();
        assert_eq!(vfs.read(&user_level_path("later")).unwrap(), b"later");
    }

    #[test]
    fn user_levels_prefix_leaves_original_paths_alone() {
        let u = with_user_levels();
        let vfs = &u.vfs;
        let data = u.levels().join("data");
        std::fs::create_dir(&data).unwrap();
        std::fs::write(data.join("a.txt"), b"user a").unwrap();
        assert_eq!(vfs.read("data/a.txt").unwrap(), b"alpha");
        assert_eq!(vfs.read("userlevels:/data/a.txt").unwrap(), b"user a");
        assert_eq!(vfs.len(), 2, "the archive index is unchanged");
        assert!(vfs.files().all(|(_, e)| !e.path.contains("userlevels")));
        assert!(vfs.overriding_loose_files().is_empty());
    }

    #[test]
    fn user_levels_prefix_stays_inside_the_user_folder() {
        let u = with_user_levels();
        let vfs = &u.vfs;
        std::fs::write(u.user.path().join("outside.txt"), b"x").unwrap();
        assert!(vfs.read("userlevels:/../outside.txt").is_err());
        assert!(vfs.read("userlevels:/mine/../mine/mine.lvl").is_err());
        assert!(!vfs.exists("userlevels:/../outside.txt"));
        // Without a mount the prefix finds nothing.
        let unmounted = Vfs::open_game_dir(u.game.path()).unwrap();
        assert!(unmounted.user_levels_dir().is_none());
        assert!(!unmounted.exists(&user_level_path("mine")));
        assert!(unmounted.read(&user_level_path("mine")).is_err());
    }

    #[test]
    fn memory_file_covers_user_level_file() {
        let mut u = with_user_levels();
        let vfs = &mut u.vfs;
        vfs.insert_memory_file("userlevels:/mine/mine.lvl", b"in memory".to_vec());
        assert_eq!(vfs.read(&user_level_path("mine")).unwrap(), b"in memory");
    }

    #[test]
    fn user_level_names_lists_the_level_folders() {
        let u = with_user_levels();
        let levels = u.levels();
        let level = |folder: &str, file: &str| {
            std::fs::create_dir_all(levels.join(folder)).unwrap();
            std::fs::write(levels.join(folder).join(file), b"x").unwrap();
        };
        level("alpha", "alpha.lvl");
        level("Zeta-2_x", "zeta-2_X.Lvl");
        // Not a level: no `<name>.lvl` in the folder, a name outside ASCII letters, digits, `-` and `_`, a loose file.
        level("NoLevel", "NoLevel.wld");
        level("Other", "else.lvl");
        level("with space", "with space.lvl");
        level("Grün", "Grün.lvl");
        std::fs::write(levels.join("loose.lvl"), b"x").unwrap();
        assert_eq!(u.vfs.user_level_names(), ["alpha", "Mine", "Zeta-2_x"]);
        for name in u.vfs.user_level_names() {
            assert!(u.vfs.exists(&user_level_path(&name)), "{name}");
        }
        // Without a mount or without the folder: none.
        let unmounted = Vfs::open_game_dir(u.game.path()).unwrap();
        assert!(unmounted.user_level_names().is_empty());
        let mut missing = unmounted.clone();
        missing.mount_user_levels(u.user.path().join("absent"));
        assert!(missing.user_level_names().is_empty());
    }

    #[test]
    fn recording_notes_reads_from_memory_and_user_folder() {
        let mut u = with_user_levels();
        let vfs = &mut u.vfs;
        vfs.insert_memory_file("data/a.txt", b"memory".to_vec());
        let (rec, log) = vfs.recording();
        rec.read("data/a.txt").unwrap();
        rec.read(&user_level_path("mine")).unwrap();
        assert_eq!(
            log.take(),
            [
                ReadEntry {
                    path: "data/a.txt".into(),
                    hash: Some(fnv1a64(b"memory")),
                },
                ReadEntry {
                    path: "userlevels:/mine/mine.lvl".into(),
                    hash: Some(fnv1a64(b"own level")),
                },
            ]
        );
    }

    #[test]
    fn with_loose_file_adds_and_replaces() {
        let (dir, vfs) = two_files();
        let disk = dir.path().join("x.bin");
        std::fs::write(&disk, b"changed").unwrap();
        let other = crate::testutil::with_loose_file(&vfs, r"Data\A.txt", &disk);
        assert_eq!(other.read("data/a.txt").unwrap(), b"changed");
        assert_eq!(vfs.read("data/a.txt").unwrap(), b"alpha");
        assert_eq!(other.overriding_loose_files(), ["data/a.txt"]);
    }
}
