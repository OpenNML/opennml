//! The document of one opened level: files in their file models, the file set, saving.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use opennml_formats::abl;
use opennml_formats::hlm::HlmFile;
use opennml_formats::lvl::{LevelFile as LvlRuntime, LvlFile, parse_lvl};
use opennml_formats::prj::{ObjectFolder, Project, parse_object_folders, parse_project};
use opennml_formats::text::decode_cp1252;
use opennml_formats::tlm::{TextureMap, parse_tlm};
use opennml_formats::wld::WldFile;
use opennml_rda::{Vfs, normalize_path, user_level_path};
use opennml_world::classes::{ObjectTypes, TypeClass};
use opennml_world::level::{LevelScene, load_level};
use opennml_world::terrain::{Terrain, TerrainChange};

use crate::catalog::PropertyCatalog;
use crate::command::{ObjectId, Resources};
use crate::name::{NameError, check_available};
use crate::new_level::LevelModels;
use crate::palette::Palette;

mod history;
mod paint;
mod placing;
mod players;
mod preview;
mod properties;
mod terrain;
mod terrain_query;
mod texture;
mod tint;
mod water;

use history::History;

/// Action of a level script that starts a dialog; its first parameter names the dialog script
/// (`<folder of the level script>/<name>.abl`, as the rules load it).
const START_DIALOG: i32 = 39;

/// Where a document was opened from, and where it loads from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// A level of the installation: path of its `.lvl` (any capitalization and separators).
    Original(String),
    /// An own level in the user levels folder: its base name as on disk.
    Own(String),
    /// A new level that was never saved ([`Document::new_level`]): it has no name yet and loads from the memory layer
    /// under the path of an own level named [`NEW_LEVEL_NAME`].
    New,
}

/// Base name a new level has until it is saved under a name of its own: its files in the memory layer, the path the
/// level loader and a test play load it from.
pub const NEW_LEVEL_NAME: &str = "new";

impl Origin {
    /// Normalized path of the `.lvl` in the VFS: the original path, or `userlevels:/<name>/<name>.lvl` (a new level
    /// under [`NEW_LEVEL_NAME`]).
    pub fn lvl_path(&self) -> String {
        match self {
            Self::Original(path) => normalize_path(path),
            Self::Own(name) => user_level_path(name),
            Self::New => user_level_path(NEW_LEVEL_NAME),
        }
    }
}

/// One file of the file set: name in the level folder (base name plus extension, or the name of a dialog script)
/// and its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// A player of the level (`[PLAYER]` of the `.lvl`), in file order. Serialized as the editor's control channel
/// gives it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PlayerInfo {
    /// Player slot 0-7 (`PLAYER_COLOR`).
    pub slot: i32,
    /// `PLAYER_NAME` as stored; a leading text ID is resolved by the caller.
    pub name: String,
    /// Nation abbreviation (`WID`, `PRI`, `SPA`, `SID`, `ENG`, `PAT`).
    pub nation: String,
    /// `PLAYER_TYPE`: 0 human, 1 AI opponent, 2 passive AI.
    pub kind: u32,
    /// Starting resources of the player's own `[RESOURCES]` block.
    pub resources: Resources,
    /// Position of the start position object of the slot (the last one counts), `None` without one.
    pub start_position: Option<[f32; 3]>,
}

/// Why a document could not be saved.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SaveError {
    /// An original level is saved only under a new name ([`Document::save_as`]).
    #[error("an original level needs a new name")]
    NameRequired,
    /// A new level is saved only under a first name ([`Document::save_as`]).
    #[error("a new level needs a name")]
    NewLevelNeedsName,
    #[error(transparent)]
    Name(#[from] NameError),
    /// The VFS has no user levels folder mounted.
    #[error("no folder for own levels")]
    NoUserFolder,
    #[error("writing {path}: {message}")]
    Io { path: PathBuf, message: String },
}

/// An opened level.
#[derive(Debug, Clone)]
pub struct Document {
    origin: Origin,
    lvl: LvlFile,
    wld: WldFile,
    hlm: HlmFile,
    tlm: TextureMap,
    ldg: Option<Vec<u8>>,
    level_script: Option<Vec<u8>>,
    /// Dialog scripts started by the level script: (name, bytes) in the order of their first start.
    dialogs: Vec<(String, Vec<u8>)>,
    /// The project file of the level (object types); read, not part of the file set.
    project: Project,
    /// The terrain of `.wld`, `.hlm` and `.tlm`, in step with them ([`Document::terrain`]).
    terrain: Terrain,
    /// Changes of `terrain` not yet taken by [`Document::take_terrain_change`].
    terrain_change: TerrainChange,
    /// The types the level can place (project file and type data of the game).
    palette: Palette,
    /// Properties of the object types (game data; read, not part of the file set).
    catalog: Arc<PropertyCatalog>,
    /// Type data of the game (`property.ini`, `translate.ini`): which types the game creates.
    types: Arc<ObjectTypes>,
    /// Script names of the objects when the document was opened (the check finds deleted ones).
    opened_script_names: BTreeSet<String>,
    /// Id of every object of the `.wld`, in file order.
    ids: Vec<ObjectId>,
    /// Executed commands for undo and redo.
    history: History,
    /// State of the document: every executed command gives a new revision, undo and redo return to the revision of
    /// their state. Equal to `saved_revision` when nothing is unsaved.
    revision: u64,
    saved_revision: u64,
}

impl Document {
    /// Opens the level `origin` through `vfs`: an original level from the installation, an own level from the
    /// mounted user levels folder ([`Vfs::mount_user_levels`]). `.lvl`, `.wld`, `.hlm` and `.tlm` must exist and
    /// parse; loading screen, level script and dialog scripts are taken if present (a dialog script that is
    /// missing is skipped, as when loading the rules).
    pub fn open(vfs: &Vfs, origin: &Origin) -> Result<Self> {
        let lvl_path = origin.lvl_path();
        let base = lvl_path
            .strip_suffix(".lvl")
            .ok_or_else(|| anyhow!("{lvl_path}: not a .lvl file"))?;
        let read = |path: &str| vfs.read(path).with_context(|| format!("reading {path}"));
        let optional = |path: &str| vfs.exists(path).then(|| read(path)).transpose();

        let lvl = parse_lvl(&read(&lvl_path)?).with_context(|| format!("parsing {lvl_path}"))?;
        // The run-time view must exist too: the queries derive from it.
        let level = lvl
            .runtime()
            .with_context(|| format!("parsing {lvl_path}"))?;
        let project = load_project(vfs, &level.project_file)?;
        let wld_path = format!("{base}.wld");
        let wld = WldFile::parse(&read(&wld_path)?);
        let world = wld
            .runtime()
            .with_context(|| format!("parsing {wld_path}"))?;
        let (dim_x, dim_z) = (world.terrain.dim_x, world.terrain.dim_z);
        let hlm_path = format!("{base}.hlm");
        let hlm = HlmFile::parse(&read(&hlm_path)?, dim_x, dim_z)
            .with_context(|| format!("parsing {hlm_path}"))?;
        let tlm_path = format!("{base}.tlm");
        let tlm = parse_tlm(&read(&tlm_path)?, dim_x, dim_z)
            .with_context(|| format!("parsing {tlm_path}"))?;
        let ldg = optional(&format!("{base}.ldg"))?;
        let level_script = optional(&format!("{base}.abl"))?;

        let dir = base.rsplit_once('/').map_or("", |(dir, _)| dir);
        let mut dialogs = Vec::new();
        for name in dialog_names(level_script.as_deref()) {
            if let Some(bytes) = optional(&normalize_path(&format!("{dir}/{name}.abl")))? {
                dialogs.push((name, bytes));
            }
        }
        let models = LevelModels {
            lvl,
            wld,
            hlm,
            tlm,
            params: world.terrain,
        };
        let mut doc = Self::assemble(vfs, origin.clone(), models, project)?;
        doc.ldg = ldg;
        doc.level_script = level_script;
        doc.dialogs = dialogs;
        doc.opened_script_names = doc.script_names();
        Ok(doc)
    }

    /// A document of the file models of a level and its project file, without loading screen and scripts: the
    /// terrain, the palette and the properties of the project, the type data of the game from `vfs`.
    pub(crate) fn assemble(
        vfs: &Vfs,
        origin: Origin,
        models: LevelModels,
        project: ProjectFile,
    ) -> Result<Self> {
        let LevelModels {
            lvl,
            wld,
            hlm,
            tlm,
            params,
        } = models;
        let terrain = Terrain::new(&params, &hlm.runtime(), &tlm, &project.project)
            .with_context(|| format!("terrain of {}", origin.lvl_path()))?;
        let types = Arc::new(ObjectTypes::load(vfs));
        let palette = Palette::new(&project.project, &project.folders, &types);
        let mut doc = Self {
            origin,
            lvl,
            hlm,
            tlm,
            ldg: None,
            level_script: None,
            dialogs: Vec::new(),
            project: project.project,
            terrain,
            terrain_change: TerrainChange::default(),
            palette,
            catalog: Arc::new(PropertyCatalog::load(vfs, &project.path)),
            types,
            opened_script_names: BTreeSet::new(),
            ids: (0..wld.object_count() as u32).map(ObjectId).collect(),
            history: History::new(wld.object_count() as u32),
            wld,
            revision: 0,
            saved_revision: 0,
        };
        doc.opened_script_names = doc.script_names();
        Ok(doc)
    }

    /// Where the document was opened from (after saving: the own level it was saved as).
    pub fn origin(&self) -> &Origin {
        &self.origin
    }

    /// Base name of the level: the file stem of the original `.lvl`, or the name of the own level.
    pub fn base_name(&self) -> &str {
        match &self.origin {
            Origin::Original(path) => {
                let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
                file.get(..file.len().saturating_sub(4)).unwrap_or(file)
            }
            Origin::Own(name) => name,
            Origin::New => NEW_LEVEL_NAME,
        }
    }

    /// The property catalog of the project of the level.
    pub fn catalog(&self) -> &PropertyCatalog {
        &self.catalog
    }

    /// Normalized VFS path of the `.lvl` the document stands for ([`Origin::lvl_path`]).
    pub fn lvl_path(&self) -> String {
        self.origin.lvl_path()
    }

    /// The scene of the level as the game would load it: the file set goes into the memory layer of a copy of
    /// `vfs` at the folder of [`Document::lvl_path`], then the level loader of the game reads it from there.
    pub fn scene(&self, vfs: &Vfs) -> Result<LevelScene> {
        load_level(&self.memory_vfs(vfs), &self.lvl_path())
    }

    /// A copy of `vfs` with the file set in its memory layer, at the folder of [`Document::lvl_path`].
    pub(crate) fn memory_vfs(&self, vfs: &Vfs) -> Vfs {
        let lvl_path = self.lvl_path();
        let dir = lvl_path.rsplit_once('/').map_or("", |(dir, _)| dir);
        let mut vfs = vfs.clone();
        for file in self.file_set() {
            vfs.insert_memory_file(&format!("{dir}/{}", file.name), file.bytes);
        }
        vfs
    }

    /// Bytes of the level script, if the level has one.
    pub(crate) fn level_script(&self) -> Option<&[u8]> {
        self.level_script.as_deref()
    }

    /// Bytes of the level script and of the dialog scripts.
    pub(crate) fn scripts(&self) -> impl Iterator<Item = &[u8]> {
        self.level_script
            .as_deref()
            .into_iter()
            .chain(self.dialogs.iter().map(|(_, bytes)| bytes.as_slice()))
    }

    /// Script names of the objects when the document was opened.
    pub(crate) fn opened_script_names(&self) -> &BTreeSet<String> {
        &self.opened_script_names
    }

    /// Does the game create objects of type `guid`: has it (or has every part a rider translates to) an entry in
    /// `property.ini`? `GameWorld_CreateObject` creates nothing otherwise.
    pub(crate) fn creates(&self, guid: u32) -> bool {
        !self.types.parts(guid).is_empty()
    }

    /// Class of the object the game creates for type `guid`: of the type itself, or of the first part a rider
    /// translates to (the rider); `None` if the game does not create the type.
    pub(crate) fn type_class(&self, guid: u32) -> Option<TypeClass> {
        let first = *self.types.parts(guid).first()?;
        self.types.class(first)
    }

    /// Does type `guid` stand on the water, at least at the water level? Either the project file says so
    /// (`OBJ_ONWATER`: the original editor saved such objects at the water level) or the game keeps it there (stand
    /// flag `ONWATER` of its class, which `SnapHeightToTerrain` uses: also PAT_Patriot and Samuel Sanders, whose
    /// project types lack `OBJ_ONWATER`). Placing, terrain and water changes and the check all use this.
    pub fn stands_on_water(&self, guid: u32) -> bool {
        self.project
            .objects
            .get(&guid)
            .is_some_and(|kind| kind.on_water)
            || self
                .type_class(guid)
                .is_some_and(|class| class.stands_on_water())
    }

    /// Width and depth of the map in world units.
    pub(crate) fn map_size(&self) -> (f32, f32) {
        let params = &self.terrain.params;
        (params.width(), params.depth())
    }

    /// The players of the level in file order.
    pub fn players(&self) -> Vec<PlayerInfo> {
        // Checked when opening; the file model only changes through its own setters.
        let level = self.lvl.runtime().unwrap_or_else(|_| LvlRuntime {
            project_file: String::new(),
            players: Vec::new(),
        });
        let resources = self.player_resources();
        level
            .players
            .into_iter()
            .enumerate()
            .map(|(index, p)| PlayerInfo {
                resources: resources.get(index).copied().unwrap_or_default(),
                start_position: self.start_position(p.color),
                slot: p.color,
                name: p.name,
                nation: p.nation,
                kind: p.kind,
            })
            .collect()
    }

    /// Are there changes that have not been saved?
    pub fn is_modified(&self) -> bool {
        self.revision != self.saved_revision
    }

    /// Revision of the state: every executed command gives a new one, undo and redo return to the revision of their
    /// state (for results that belong to one state, like the findings of the check).
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Name of the own level the document is (`None` for an original level).
    fn own_name(&self) -> Option<&str> {
        match &self.origin {
            Origin::Own(name) => Some(name),
            Origin::Original(_) | Origin::New => None,
        }
    }

    /// Can the document be saved as own level `name`? The rules of [`crate::name`] (its own name counts as free),
    /// and no dialog script of the level may have that name: the level script `<name>.abl` would replace it.
    pub fn check_name(&self, vfs: &Vfs, name: &str) -> Result<(), NameError> {
        let own = self.own_name();
        check_available(vfs, name, own)?;
        let is_own = own.is_some_and(|own| own.eq_ignore_ascii_case(name));
        if !is_own
            && self
                .dialogs
                .iter()
                .any(|(d, _)| d.eq_ignore_ascii_case(name))
        {
            return Err(NameError::ClashesWithDialog);
        }
        Ok(())
    }

    /// Saves an own level under its name into the user levels folder of `vfs`; an original or a new level needs
    /// [`Document::save_as`]. Returns the folder of the level.
    pub fn save(&mut self, vfs: &Vfs) -> Result<PathBuf, SaveError> {
        let name = match &self.origin {
            Origin::Own(name) => name.clone(),
            Origin::Original(_) => return Err(SaveError::NameRequired),
            Origin::New => return Err(SaveError::NewLevelNeedsName),
        };
        self.write(vfs, &name)
    }

    /// Saves the document as own level `name` into the user levels folder of `vfs` ([`Document::check_name`]) and
    /// continues as that level. Returns the folder of the level.
    pub fn save_as(&mut self, vfs: &Vfs, name: &str) -> Result<PathBuf, SaveError> {
        self.check_name(vfs, name)?;
        // The own name in another capitalization: keep the folder as it is.
        let name = match self.own_name() {
            Some(own) if own.eq_ignore_ascii_case(name) => own.to_string(),
            _ => name.to_string(),
        };
        self.write(vfs, &name)
    }

    /// Writes the file set under `name` into `<user levels folder>/<name>/`; every file first under a temporary
    /// name, then renamed over the old one.
    fn write(&mut self, vfs: &Vfs, name: &str) -> Result<PathBuf, SaveError> {
        let folder = vfs
            .user_levels_dir()
            .ok_or(SaveError::NoUserFolder)?
            .join(name);
        let io = |path: &Path, e: std::io::Error| SaveError::Io {
            path: path.to_path_buf(),
            message: e.to_string(),
        };
        std::fs::create_dir_all(&folder).map_err(|e| io(&folder, e))?;
        for file in self.file_set_named(name) {
            let path = folder.join(&file.name);
            if file.name.contains(['/', '\\', ':']) || file.name.starts_with('.') {
                return Err(SaveError::Io {
                    path,
                    message: "file name with a folder".into(),
                });
            }
            let temporary = folder.join(format!("{}.tmp", file.name));
            std::fs::write(&temporary, &file.bytes).map_err(|e| io(&temporary, e))?;
            std::fs::rename(&temporary, &path).map_err(|e| io(&path, e))?;
        }
        self.origin = Origin::Own(name.to_string());
        self.saved_revision = self.revision;
        Ok(folder)
    }

    /// The files of the level with the current base name, written by the writers of the file models: `.lvl`,
    /// `.wld`, `.hlm`, `.tlm`, then `.ldg` and the level script `.abl` if present, then the dialog scripts.
    pub fn file_set(&self) -> Vec<NamedFile> {
        self.file_set_named(self.base_name())
    }

    /// [`Document::file_set`] under the base name `base`. A dialog script with the name `base` is the level script
    /// itself and is not repeated.
    fn file_set_named(&self, base: &str) -> Vec<NamedFile> {
        let file = |ext: &str, bytes: Vec<u8>| NamedFile {
            name: format!("{base}.{ext}"),
            bytes,
        };
        let mut files = vec![
            file("lvl", self.lvl.to_bytes()),
            file("wld", self.wld.to_bytes()),
            file("hlm", self.hlm.to_bytes()),
            file("tlm", self.tlm.to_bytes()),
        ];
        files.extend(self.ldg.clone().map(|bytes| file("ldg", bytes)));
        files.extend(self.level_script.clone().map(|bytes| file("abl", bytes)));
        files.extend(
            self.dialogs
                .iter()
                .filter(|(name, _)| !name.eq_ignore_ascii_case(base))
                .map(|(name, bytes)| NamedFile {
                    name: format!("{name}.abl"),
                    bytes: bytes.clone(),
                }),
        );
        files
    }
}

/// The project file of a level, read and parsed.
pub(crate) struct ProjectFile {
    pub project: Project,
    /// Folders of the object types (for the palette).
    pub folders: BTreeMap<u32, Vec<ObjectFolder>>,
    /// Normalized VFS path.
    pub path: String,
}

/// Reads the project file `project_file` (as `PROJECT_FILE` names it) through `vfs`.
pub(crate) fn load_project(vfs: &Vfs, project_file: &str) -> Result<ProjectFile> {
    let path = normalize_path(project_file);
    let bytes = vfs.read(&path).with_context(|| format!("reading {path}"))?;
    let text = decode_cp1252(&bytes);
    let project = parse_project(&text).with_context(|| format!("parsing {path}"))?;
    let folders = parse_object_folders(&text).with_context(|| format!("parsing {path}"))?;
    Ok(ProjectFile {
        project,
        folders,
        path,
    })
}

/// Names of the dialog scripts that the level script starts (first parameter of every action 39), each once, in
/// file order. A level script that does not parse starts none (the rules reject it as a whole).
fn dialog_names(level_script: Option<&[u8]>) -> Vec<String> {
    let Some(script) = level_script.and_then(|bytes| abl::parse(bytes).runtime().ok()) else {
        return Vec::new();
    };
    let mut names: Vec<String> = Vec::new();
    for action in script.blocks.iter().flat_map(|b| &b.actions) {
        if action.number != START_DIALOG {
            continue;
        }
        if let Some(name) = action.params.first()
            && !names.contains(name)
        {
            names.push(name.clone());
        }
    }
    names
}
