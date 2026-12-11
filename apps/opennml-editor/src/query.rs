//! Queries of the control channel (`editor_query`): one JSON object with the field `kind` names what is asked for.
//! A new kind is one variant of [`Query`] and one arm in [`answer`]; the protocol and the MCP server pass every
//! kind through unchanged (`docs/viewer-control.md`, section "Editor (`editor_*`)").

use opennml_document::terrain_query::Walkability;
use opennml_document::{Document, ObjectId, ObjectInfo, Origin, Severity};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::editor::Editor;

/// What `editor_query` asks for (field `kind`, the other fields are the parameters of the kind).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Query {
    /// The surface: title, open dialog, status line, selection, camera (free camera on, target of the game camera),
    /// active owner and placing mode, editor mode, terrain tool, brush, the brush stroke being dragged and the size
    /// of the level.
    Editor,
    /// The open level: origin, name, unsaved changes, next undo and redo, counts, files.
    Document,
    /// Objects of the level in file order, filtered: `ids`, `guid` (object type), `area` `[x0, z0, x1, z1]` (world
    /// coordinates, inclusive); at most `limit`.
    Objects {
        #[serde(default)]
        ids: Option<Vec<ObjectId>>,
        #[serde(default)]
        guid: Option<u32>,
        #[serde(default)]
        area: Option<[f32; 4]>,
        #[serde(default)]
        limit: Option<usize>,
    },
    /// The players of the level (`[PLAYER]` in file order) with starting resources and start position.
    Players,
    /// The defaults of the level: default resources and season.
    LevelDefaults,
    /// Object types that can be placed (`place_object`), in the order of the palette (nation, category, name),
    /// filtered: `nation` (abbreviation, `none` = without nation), `category` (prefix), `name` (part, any case),
    /// `entry` (`object`, `start_position`, `ambient`); at most `limit`.
    Palette {
        #[serde(default)]
        nation: Option<String>,
        #[serde(default)]
        category: Option<String>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        entry: Option<opennml_document::EntryKind>,
        #[serde(default)]
        limit: Option<usize>,
    },
    /// The property catalog of object type `guid`: its property file, the properties with label, kind (slider with
    /// range or dropdown with options) and default.
    Catalog { guid: u32 },
    /// The properties of object `id`: catalog properties of its type with default and set value, then entries of its
    /// `[CONFIG]` the catalog does not know.
    Properties { id: ObjectId },
    /// The check of the working state: counts of errors and warnings, the findings (errors first) with severity,
    /// kind, text ID, arguments, object, slot and the text in the language of the editor. Runs the check anew.
    Check,
    /// The terrain at the world position `x`, `z`: height, the tile with its ground texture and walkability, the
    /// nearest grid point with its tint.
    TerrainAt { x: f32, z: f32 },
    /// Heights, ground textures and tints of the tiles `rect` `[x0, z0, x1, z1]` (inclusive, at most 4096 tiles):
    /// textures per tile, heights and tints of the grid points around them.
    TerrainRaster { rect: [u32; 4] },
    /// Walkability of the tiles `rect` `[x0, z0, x1, z1]` (inclusive, at most 16384 tiles): one letter per tile in
    /// rows, the legend and the count per class.
    Walkability { rect: [u32; 4] },
    /// Water values (the fields of `set_water`) and steepness limit of the level.
    Water,
    /// The ground textures of the project file (for `set_texture_rect` and the texture brush) in the order of the
    /// palette: by group (`TEX_GROUP_ID`), in a group by name; with `TEX_BITS`.
    GroundTextures,
    /// The colors of the project file (for `set_tint_rect` and the tint brush) in the order of the palette (by
    /// `COLOR_GUID`), with their `COLOR_DIFFUSE` as RGB.
    TintColors,
    /// What `editor_new_level` with `random_map` takes on this installation: the names of the map types, landscapes
    /// and times of day in index order, and the sizes with their highest player count. Needs no open level.
    RandomMapChoices,
}

/// An object as the queries give it: the document's view plus the name of its type.
#[derive(Debug, Serialize)]
pub struct ObjectRow<'a> {
    #[serde(flatten)]
    pub info: ObjectInfo,
    /// Name of the object type in the project file of the level.
    pub type_name: Option<&'a str>,
}

/// The objects `ids` of `doc` that exist, as rows.
pub fn object_rows(doc: &Document, ids: impl IntoIterator<Item = ObjectId>) -> Vec<ObjectRow<'_>> {
    ids.into_iter()
        .filter_map(|id| doc.object(id))
        .map(|info| row(doc, info))
        .collect()
}

fn row(doc: &Document, info: ObjectInfo) -> ObjectRow<'_> {
    let type_name = doc.type_name(info.guid);
    ObjectRow { info, type_name }
}

/// Answer to `query` (a JSON object with the field `kind`).
pub fn answer(editor: &Editor, query: Value) -> Result<Value, String> {
    let query: Query =
        serde_json::from_value(query).map_err(|e| format!("query not readable: {e}"))?;
    let doc = || editor.doc.as_ref().ok_or_else(|| NO_LEVEL.to_string());
    let value = match query {
        Query::Editor => editor_state(editor),
        Query::Document => document_summary(editor, doc()?),
        Query::Objects {
            ids,
            guid,
            area,
            limit,
        } => {
            let doc = doc()?;
            let inside = |o: &ObjectInfo| {
                area.is_none_or(|[x0, z0, x1, z1]| {
                    let [x, _, z] = o.position;
                    (x0..=x1).contains(&x) && (z0..=z1).contains(&z)
                })
            };
            let found: Vec<ObjectInfo> = match ids {
                Some(ids) => ids.into_iter().filter_map(|id| doc.object(id)).collect(),
                None => doc.objects(),
            }
            .into_iter()
            .filter(|o| guid.is_none_or(|g| o.guid == g) && inside(o))
            .collect();
            let total = found.len();
            let rows: Vec<ObjectRow> = found
                .into_iter()
                .take(limit.unwrap_or(usize::MAX))
                .map(|o| row(doc, o))
                .collect();
            json!({"total": total, "objects": rows})
        }
        Query::Players => to_value(doc()?.players())?,
        Query::LevelDefaults => to_value(doc()?.level_defaults())?,
        Query::Palette {
            nation,
            category,
            name,
            entry,
            limit,
        } => {
            let name = name.map(|n| n.to_lowercase());
            let found: Vec<_> = doc()?
                .palette()
                .entries()
                .iter()
                .filter(|e| match nation.as_deref() {
                    None => true,
                    Some("none") => e.nation.is_none(),
                    Some(n) => e
                        .nation
                        .as_deref()
                        .is_some_and(|m| m.eq_ignore_ascii_case(n)),
                })
                .filter(|e| {
                    category
                        .as_deref()
                        .is_none_or(|c| e.category.starts_with(c))
                })
                .filter(|e| {
                    name.as_deref()
                        .is_none_or(|n| e.name.to_lowercase().contains(n))
                })
                .filter(|e| entry.is_none_or(|k| e.kind == k))
                .collect();
            let total = found.len();
            let entries: Vec<_> = found
                .into_iter()
                .take(limit.unwrap_or(usize::MAX))
                .collect();
            json!({"total": total, "entries": entries})
        }
        Query::Catalog { guid } => to_value(doc()?.catalog().type_properties(guid))?,
        Query::Properties { id } => {
            let properties = doc()?
                .object_properties(id)
                .ok_or_else(|| format!("no object {id}"))?;
            to_value(properties)?
        }
        Query::Check => check(editor, doc()?)?,
        Query::TerrainAt { x, z } => {
            let doc = doc()?;
            let at = doc.terrain_at(x, z).map_err(|e| e.to_string())?;
            let mut value = to_value(&at)?;
            value["texture_name"] = json!(
                doc.project_textures()
                    .get(&at.texture)
                    .map(|t| t.name.as_str())
            );
            value
        }
        Query::TerrainRaster { rect } => {
            to_value(doc()?.terrain_raster(rect).map_err(|e| e.to_string())?)?
        }
        Query::Walkability { rect } => {
            let rows = doc()?.walkability(rect).map_err(|e| e.to_string())?;
            walkability(rect, &rows)
        }
        Query::Water => {
            let doc = doc()?;
            let mut value = to_value(doc.water_values())?;
            value["steepness_limit"] = json!(doc.steepness_limit());
            value
        }
        Query::GroundTextures => {
            let textures = doc()?.project_textures();
            // The palette first, in its order, then the other textures by name.
            let mut order = crate::ground_texture::palette(textures);
            let mut others: Vec<(u32, String)> = textures
                .values()
                .filter(|t| !crate::ground_texture::in_palette(t))
                .map(|t| (t.guid, t.name.clone()))
                .collect();
            others.sort_by(|a, b| (&a.1, a.0).cmp(&(&b.1, b.0)));
            order.extend(others);
            let rows: Vec<Value> = order
                .into_iter()
                .filter_map(|(guid, _)| textures.get(&guid))
                .map(|t| {
                    let palette = crate::ground_texture::in_palette(t);
                    json!({"guid": t.guid, "name": t.name, "group": t.group, "bits": t.bits, "palette": palette})
                })
                .collect();
            json!({"textures": rows})
        }
        Query::TintColors => {
            let rows: Vec<Value> = doc()?
                .project_colors()
                .values()
                .map(|c| json!({"guid": c.guid, "name": c.name, "rgb": c.rgb()}))
                .collect();
            json!({"colors": rows})
        }
        Query::RandomMapChoices => {
            let choices = opennml_document::new_level::random_map_choices(&editor.vfs)
                .map_err(|e| e.to_string())?;
            let mut value = to_value(choices)?;
            value["sizes"] = opennml_document::new_level::SIZES
                .iter()
                .map(|&size| {
                    json!({"size": size, "max_players": opennml_document::new_level::max_players(size)})
                })
                .collect();
            value
        }
    };
    Ok(value)
}

/// Result of `editor_query` `check`.
fn check(editor: &Editor, doc: &Document) -> Result<Value, String> {
    let findings = doc.check(&editor.vfs);
    let errors = findings
        .iter()
        .filter(|f| f.severity == Severity::Error)
        .count();
    let rows = findings
        .iter()
        .map(|finding| {
            let mut row = to_value(finding)?;
            row["message"] = json!(finding.message(editor.texts.version));
            Ok(row)
        })
        .collect::<Result<Vec<Value>, String>>()?;
    Ok(json!({
        "errors": errors,
        "warnings": findings.len() - errors,
        "findings": rows,
    }))
}

/// Result of `editor_query` `walkability`: the rows as letters, the legend and the count per class.
fn walkability(rect: [u32; 4], rows: &[Vec<Walkability>]) -> Value {
    let legend: serde_json::Map<String, Value> = Walkability::ALL
        .iter()
        .map(|w| (w.letter().to_string(), json!(w.name())))
        .collect();
    let counts: serde_json::Map<String, Value> = Walkability::ALL
        .iter()
        .map(|w| {
            let n = rows.iter().flatten().filter(|&t| t == w).count();
            (w.name().to_string(), json!(n))
        })
        .collect();
    let rows: Vec<String> = rows
        .iter()
        .map(|row| row.iter().map(|w| w.letter()).collect())
        .collect();
    json!({"rect": rect, "legend": legend, "counts": counts, "rows": rows})
}

/// Error of every query and command that needs an open level.
pub const NO_LEVEL: &str = "no level open (editor_open first)";

fn to_value(value: impl Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| format!("result not serializable: {e}"))
}

/// Result of `editor_query` `editor` (also the answer to `state`).
pub fn editor_state(editor: &Editor) -> Value {
    let dialog = if editor.unsaved.is_some() {
        Some("unsaved")
    } else if editor.save_as.is_some() {
        Some("save_as")
    } else if editor.open_dialog.is_some() {
        Some("open")
    } else if editor.new_level_dialog.is_some() {
        Some("new_level")
    } else {
        None
    };
    json!({
        "title": editor.title(),
        "level": editor.doc.as_ref().map(Document::base_name),
        "dialog": dialog,
        "status": editor.status,
        "selection": editor.selection,
        "free_camera": editor.free_camera,
        "camera_target": editor.camera_target,
        "camera": editor.camera,
        "test_play": editor.test.as_ref().map(|t| json!({
            "slot": t.slot,
            "steps": t.steps,
            "paused": t.paused,
        })),
        "active_owner": editor.doc.as_ref().map(|_| editor.active_owner),
        "placing": editor.placing.map(|p| json!({
            "guid": p.guid,
            "name": editor
                .doc
                .as_ref()
                .and_then(|doc| doc.palette().get(p.guid))
                .map(|e| e.name.as_str()),
            "rotation": p.rotation_deg,
        })),
        "mode": editor.mode,
        "tool": editor.terrain_tools.tool,
        "brush": editor.terrain_tools.brush,
        "texture": editor.terrain_tools.texture,
        "tint": editor.terrain_tools.tint,
        "pipette": editor.terrain_tools.pipette,
        "stroke": editor.stroke.as_ref().map(|s| json!({
            "tool": s.tool(),
            "points": s.points().len(),
        })),
        "walkability_overlay": editor.walkability.shown,
        "level_size": editor.doc.as_ref().map(|doc| {
            let terrain = doc.terrain();
            json!({
                "tiles": [terrain.dim_x(), terrain.dim_z()],
                "world": [terrain.params.width(), terrain.params.depth()],
            })
        }),
    })
}

/// Result of `editor_query` `document` (also the answer to opening, saving, commands, undo and redo).
pub fn document_summary(editor: &Editor, doc: &Document) -> Value {
    let origin = match doc.origin() {
        Origin::Original(path) => json!({"original": path}),
        Origin::Own(name) => json!({"own": name}),
        Origin::New => json!({"new": true}),
    };
    let files: Vec<Value> = doc
        .file_set()
        .into_iter()
        .map(|f| json!({"name": f.name, "size": f.bytes.len()}))
        .collect();
    json!({
        "name": doc.base_name(),
        "origin": origin,
        "lvl_path": doc.lvl_path(),
        "modified": doc.is_modified(),
        "undo": doc.next_undo(),
        "redo": doc.next_redo(),
        "objects": doc.objects().len(),
        "players": doc.players().len(),
        "files": files,
        "user_levels_dir": editor.vfs.user_levels_dir().map(|d| d.display().to_string()),
    })
}
