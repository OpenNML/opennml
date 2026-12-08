//! Queries of the control channel (`editor_query`): one JSON object with the field `kind` names what is asked for.
//! A new kind is one variant of [`Query`] and one arm in [`answer`]; the protocol and the MCP server pass every
//! kind through unchanged (`docs/viewer-control.md`, section "Editor (`editor_*`)").

use opennml_document::{Document, ObjectId, ObjectInfo, Origin};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::editor::Editor;

/// What `editor_query` asks for (field `kind`, the other fields are the parameters of the kind).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Query {
    /// The surface: title, open dialog, status line, selection, camera (free camera on, target of the game camera).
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
    /// The players of the level (`[PLAYER]` in file order).
    Players,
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
    };
    Ok(value)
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
    })
}

/// Result of `editor_query` `document` (also the answer to opening, saving, commands, undo and redo).
pub fn document_summary(editor: &Editor, doc: &Document) -> Value {
    let origin = match doc.origin() {
        Origin::Original(path) => json!({"original": path}),
        Origin::Own(name) => json!({"own": name}),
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
