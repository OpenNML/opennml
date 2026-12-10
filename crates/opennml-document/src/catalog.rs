//! Property catalog: which properties (`CONFIG_GUID`) an object type has, with name, range and default, from the
//! game data.
//!
//! - The project file sorts the object types into folders ([`parse_object_folders`]). A folder with
//!   `OBJ_FOLDER_USECFGFILE TRUE` names the property file of its objects (`OBJ_FOLDER_FILENAME`); an object with
//!   `OBJ_USE_CONFIG 1` names its own (`OBJ_CONFIG_FILENAME`). Objects in a folder without a file take the file of
//!   the nearest enclosing folder that has one.
//! - The property files `data/config/*.cfg` describe the properties for the editor of the original:
//!   `PROPERTY { GUID n LABEL "..." CHECKBOX SLIDER { MIN a MAX b } | DROPDOWN { "..." ... } }`. The game itself does
//!   not read them; the label is what the original editor writes as `CONFIG_LABEL`.
//! - Defaults are the values of the type in `data/projects/default.dat` (enabled values, read like the game), the
//!   numbers of dropdown texts from `data/projects/dropdown.ini`.
//!
//! The catalog is read leniently: a missing or broken file leaves its part empty (logged), the level still opens.

use std::collections::BTreeMap;

use opennml_formats::config::{
    ConfigSets, DEFAULT_DAT_PATH, DROPDOWN_PATH, Dropdowns, lower_german, parse_default_dat,
    parse_dropdowns,
};
use opennml_formats::prj::parse_object_folders;
use opennml_formats::text::{Node, decode_cp1252, parse_blocks};
use opennml_rda::{Vfs, normalize_path};
use serde::Serialize;

/// A property of an object type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PropertyDef {
    /// `CONFIG_GUID`.
    pub guid: u32,
    /// `LABEL` of the property file (German, the data of the original); written as `CONFIG_LABEL`.
    pub label: String,
    /// Kind and range of the values.
    pub kind: PropertyKind,
}

/// Values a property takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PropertyKind {
    /// Whole numbers from `min` to `max` (`SLIDER`).
    Slider { min: i32, max: i32 },
    /// One of the texts (`DROPDOWN`).
    Dropdown { options: Vec<DropdownOption> },
}

/// An entry of a dropdown property.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DropdownOption {
    /// Text as the property file writes it; this text is the stored value.
    pub text: String,
    /// Number the game reads for the text (`dropdown.ini`), if it has one.
    pub value: Option<i32>,
}

impl PropertyDef {
    /// The value `text` as stored for this property: a slider value as a whole number within the range, a dropdown
    /// value as the text of its option (capitalization ignored). `None` if the property does not take it.
    pub fn normalize(&self, text: &str) -> Option<String> {
        let text = text.trim();
        match &self.kind {
            PropertyKind::Slider { min, max } => text
                .parse::<i64>()
                .ok()
                .filter(|v| (i64::from(*min)..=i64::from(*max)).contains(v))
                .map(|v| v.to_string()),
            PropertyKind::Dropdown { options } => {
                let wanted = lower_german(text);
                options
                    .iter()
                    .find(|o| lower_german(&o.text) == wanted)
                    .map(|o| o.text.clone())
            }
        }
    }
}

/// The properties of a type with their defaults, as the queries give them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TypeProperties {
    /// Object type (`OBJ_GUID`).
    pub guid: u32,
    /// Normalized path of its property file.
    pub config_file: Option<String>,
    pub properties: Vec<CatalogProperty>,
}

/// A property of [`TypeProperties`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CatalogProperty {
    #[serde(flatten)]
    pub def: PropertyDef,
    /// Default of the type (`default.dat`), as text like a stored value.
    pub default: Option<String>,
}

/// The property catalog of a project.
#[derive(Debug, Clone, Default)]
pub struct PropertyCatalog {
    /// Property file (normalized path) -> its properties in file order (each GUID once, the first counts).
    files: BTreeMap<String, Vec<PropertyDef>>,
    /// Object type -> its property file.
    type_files: BTreeMap<u32, String>,
    /// Defaults per object type (`default.dat`).
    defaults: ConfigSets,
}

impl PropertyCatalog {
    /// Reads the catalog of the project file `project_path` (normalized VFS path) through `vfs`.
    pub fn load(vfs: &Vfs, project_path: &str) -> Self {
        let text = |path: &str| -> Option<String> {
            match vfs.read(path) {
                Ok(bytes) => Some(decode_cp1252(&bytes)),
                Err(error) => {
                    log::warn!("property catalog: {path}: {error:#}");
                    None
                }
            }
        };
        let type_files = text(project_path)
            .map(|t| type_files(&t, project_path))
            .unwrap_or_default();
        let dropdowns = vfs
            .exists(DROPDOWN_PATH)
            .then(|| text(DROPDOWN_PATH))
            .flatten()
            .map(|t| parse_dropdowns(&t))
            .unwrap_or_default();
        let mut files = BTreeMap::new();
        for file in type_files.values() {
            if files.contains_key(file) {
                continue;
            }
            let properties = text(file)
                .map(|t| parse_properties(&t, file, &dropdowns))
                .unwrap_or_default();
            files.insert(file.clone(), properties);
        }
        let defaults = vfs
            .exists(DEFAULT_DAT_PATH)
            .then(|| text(DEFAULT_DAT_PATH))
            .flatten()
            .and_then(|t| match parse_default_dat(&t, &dropdowns) {
                Ok(sets) => Some(sets),
                Err(error) => {
                    log::warn!("property catalog: {DEFAULT_DAT_PATH}: {error}");
                    None
                }
            })
            .unwrap_or_default();
        Self {
            files,
            type_files,
            defaults,
        }
    }

    /// The properties of object type `guid` in the order of its property file (none for a type without one).
    pub fn properties(&self, guid: u32) -> &[PropertyDef] {
        self.config_file(guid)
            .and_then(|file| self.files.get(file))
            .map_or(&[], Vec::as_slice)
    }

    /// Property `property` of object type `guid`.
    pub fn property(&self, guid: u32, property: u32) -> Option<&PropertyDef> {
        self.properties(guid).iter().find(|p| p.guid == property)
    }

    /// Normalized path of the property file of object type `guid`.
    pub fn config_file(&self, guid: u32) -> Option<&str> {
        self.type_files.get(&guid).map(String::as_str)
    }

    /// Default of property `property` for object type `guid` (`default.dat`), as text like a stored value: a
    /// number, for a dropdown property the text of the option with that number.
    pub fn default_value(&self, guid: u32, property: u32) -> Option<String> {
        let value = *self.defaults.get(&guid)?.get(&property)?;
        let option = match self.property(guid, property).map(|p| &p.kind) {
            Some(PropertyKind::Dropdown { options }) => options
                .iter()
                .find(|o| o.value == Some(value))
                .map(|o| o.text.clone()),
            _ => None,
        };
        Some(option.unwrap_or_else(|| value.to_string()))
    }

    /// The object types that have a property file.
    pub fn types(&self) -> impl Iterator<Item = u32> + '_ {
        self.type_files.keys().copied()
    }

    /// Properties and defaults of object type `guid`.
    pub fn type_properties(&self, guid: u32) -> TypeProperties {
        TypeProperties {
            guid,
            config_file: self.config_file(guid).map(str::to_string),
            properties: self
                .properties(guid)
                .iter()
                .map(|def| CatalogProperty {
                    def: def.clone(),
                    default: self.default_value(guid, def.guid),
                })
                .collect(),
        }
    }
}

/// Object type -> property file: the own file of the object, else the file of its innermost folder that has one
/// ([`parse_object_folders`]).
fn type_files(text: &str, path: &str) -> BTreeMap<u32, String> {
    let (nodes, folders) =
        match parse_blocks(text).and_then(|nodes| Ok((nodes, parse_object_folders(text)?))) {
            Ok(parsed) => parsed,
            Err(error) => {
                log::warn!("property catalog: {path}: {error}");
                return BTreeMap::new();
            }
        };
    let own_files: BTreeMap<u32, String> = nodes
        .iter()
        .filter(|node| node.name().eq_ignore_ascii_case("[OBJECT]"))
        .filter_map(|node| {
            let guid = text_of(node, "OBJ_GUID")?.parse::<u32>().ok()?;
            let file = text_of(node, "OBJ_USE_CONFIG")
                .and_then(|v| v.parse::<i32>().ok())
                .is_some_and(|v| v != 0)
                .then(|| text_of(node, "OBJ_CONFIG_FILENAME"))
                .flatten()
                .filter(|f| !f.is_empty())?;
            Some((guid, normalize_path(file)))
        })
        .collect();
    folders
        .into_iter()
        .filter_map(|(guid, path)| {
            let file = own_files.get(&guid).cloned().or_else(|| {
                path.iter()
                    .rev()
                    .filter_map(|folder| folder.config_file.as_deref())
                    .find(|f| !f.is_empty())
                    .map(normalize_path)
            })?;
            Some((guid, file))
        })
        .collect()
}

/// Property file of the level defaults (`[RESOURCES]` of the `.lvl`: starting resources, season).
const LEVEL_RESOURCES_PATH: &str = "data/config/levelresources.cfg";

/// Labels of the level defaults by `CONFIG_GUID`, as the original editor writes them as `CONFIG_LABEL` (empty if the
/// property file is missing or broken).
pub(crate) fn level_resource_labels(vfs: &Vfs) -> BTreeMap<i32, String> {
    let Ok(bytes) = vfs.read(LEVEL_RESOURCES_PATH) else {
        log::warn!("property catalog: {LEVEL_RESOURCES_PATH} missing");
        return BTreeMap::new();
    };
    let text = decode_cp1252(&bytes);
    parse_properties(&text, LEVEL_RESOURCES_PATH, &Dropdowns::default())
        .into_iter()
        .map(|p| (p.guid as i32, p.label))
        .collect()
}

/// First argument of child `key` as text.
fn text_of<'a>(node: &'a Node, key: &str) -> Option<&'a str> {
    node.child(key).and_then(|c| c.arg(0)).map(|v| v.as_str())
}

/// The `PROPERTY` blocks of a property file; a block without `GUID` or without `SLIDER`/`DROPDOWN` is skipped.
fn parse_properties(text: &str, path: &str, dropdowns: &Dropdowns) -> Vec<PropertyDef> {
    let nodes = match parse_blocks(text) {
        Ok(nodes) => nodes,
        Err(error) => {
            log::warn!("property catalog: {path}: {error}");
            return Vec::new();
        }
    };
    let mut out: Vec<PropertyDef> = Vec::new();
    for node in nodes
        .iter()
        .filter(|n| n.name().eq_ignore_ascii_case("PROPERTY"))
    {
        let Some(guid) = text_of(node, "GUID").and_then(|g| g.parse::<u32>().ok()) else {
            continue;
        };
        let label = text_of(node, "LABEL").unwrap_or_default().to_string();
        let kind = if let Some(slider) = node.child("SLIDER") {
            let bound = |key| text_of(slider, key).and_then(|v| v.parse::<i32>().ok());
            match (bound("MIN"), bound("MAX")) {
                (Some(min), Some(max)) => PropertyKind::Slider { min, max },
                _ => continue,
            }
        } else if let Some(list) = node.child("DROPDOWN") {
            let options = list
                .children()
                .iter()
                .map(|entry| {
                    let text = entry.name().to_string();
                    let value = dropdowns.lists.get(&(guid as i32)).and_then(|list| {
                        let wanted = lower_german(&text);
                        list.iter().find(|(_, t)| *t == wanted).map(|(v, _)| *v)
                    });
                    DropdownOption { text, value }
                })
                .collect();
            PropertyKind::Dropdown { options }
        } else {
            continue;
        };
        if out.iter().any(|p| p.guid == guid) {
            continue;
        }
        out.push(PropertyDef { guid, label, kind });
    }
    out
}

/// A property of a placed object ([`crate::Document::object_properties`]): the properties of its type in catalog
/// order, then the properties its `[CONFIG]` block has that the catalog does not know (kept as they are).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ObjectProperty {
    /// `CONFIG_GUID`.
    pub guid: u32,
    /// Label of the catalog, for an unknown property its `CONFIG_LABEL` in the level (else empty).
    pub label: String,
    /// Kind and range; `None` for a property the catalog does not know for the type.
    pub kind: Option<PropertyKind>,
    /// Default of the type ([`PropertyCatalog::default_value`]).
    pub default: Option<String>,
    /// Value set in the object (an enabled entry); `None` = the default applies.
    pub value: Option<String>,
}
