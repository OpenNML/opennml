//! What the panels show of the open document, prepared once per state of the document: the objects (with the start
//! positions, their type names and properties), the player slots with the level defaults and the files of the file
//! set. Preparing it parses the objects
//! and writes the file set, so it does not run every frame but only when the document changes: on opening, after a
//! command, undo and redo, and after saving (a new name renames the files). [`crate::editor::Editor`] keeps it in
//! [`crate::editor::Editor::level`].

use std::collections::BTreeMap;

use opennml_document::catalog::ObjectProperty;
use opennml_document::{Document, ObjectId, ObjectInfo, START_POSITION_GUID};

use crate::players::PlayersView;

/// The prepared view of one state of a document.
pub struct LevelView {
    /// The objects in file order (including the start positions).
    objects: Vec<ObjectInfo>,
    /// Index into `objects` per object.
    index: BTreeMap<ObjectId, usize>,
    /// Type name and properties per object, in the order of `objects`.
    details: Vec<ObjectDetails>,
    /// The player slots and the level defaults.
    pub players: PlayersView,
    /// The files of the file set.
    files: Vec<FileEntry>,
}

/// What the details show of one object besides its [`ObjectInfo`].
struct ObjectDetails {
    /// Name of its type in the project file (`None` for a type the project does not know).
    type_name: Option<String>,
    /// Its properties ([`Document::object_properties`]).
    properties: Vec<ObjectProperty>,
}

/// One file of the file set as the level panel lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// Name in the level folder.
    pub name: String,
    /// Size in bytes.
    pub size: usize,
}

impl LevelView {
    /// The view of the current state of `doc`; `display_name` resolves a stored player name for display.
    pub fn new(doc: &Document, display_name: impl Fn(&str) -> String) -> Self {
        let objects = doc.objects();
        let index = objects.iter().enumerate().map(|(i, o)| (o.id, i)).collect();
        let details = objects
            .iter()
            .map(|o| ObjectDetails {
                type_name: doc.type_name(o.guid).map(str::to_string),
                properties: doc.object_properties(o.id).unwrap_or_default(),
            })
            .collect();
        let players = PlayersView::new(doc, &objects, display_name);
        let files = doc
            .file_set()
            .into_iter()
            .map(|file| FileEntry {
                size: file.bytes.len(),
                name: file.name,
            })
            .collect();
        Self {
            objects,
            index,
            details,
            players,
            files,
        }
    }

    /// The objects in file order (including the start positions).
    pub fn objects(&self) -> &[ObjectInfo] {
        &self.objects
    }

    /// The object `id`, if it exists.
    pub fn object(&self, id: ObjectId) -> Option<&ObjectInfo> {
        self.index.get(&id).map(|&i| &self.objects[i])
    }

    /// Name of the type of object `id` in the project file.
    pub fn type_name(&self, id: ObjectId) -> Option<&str> {
        let i = *self.index.get(&id)?;
        self.details[i].type_name.as_deref()
    }

    /// The properties of object `id` (none for an unknown object).
    pub fn properties(&self, id: ObjectId) -> &[ObjectProperty] {
        self.index
            .get(&id)
            .map_or(&[], |&i| self.details[i].properties.as_slice())
    }

    /// The start position objects (every one, also of a slot without a player).
    pub fn start_positions(&self) -> impl DoubleEndedIterator<Item = &ObjectInfo> {
        self.objects()
            .iter()
            .filter(|o| o.guid == START_POSITION_GUID)
    }

    /// The files of the file set.
    pub fn files(&self) -> &[FileEntry] {
        &self.files
    }
}

#[cfg(test)]
mod tests {
    use opennml_document::{Command, NATIONS, Origin};
    use opennml_rda::{GameVersion, Vfs};

    use crate::editor::Editor;
    use crate::texts::Texts;

    const RIVER: &str = "data/levels/multiplayer/[2players]-tintebariver.lvl";

    /// An editor on the original installation with a user levels folder in `dir`; `None` without the corpus.
    fn editor(dir: &std::path::Path) -> Option<Editor> {
        let game = opennml_rda::testutil::corpus_game_dir()?;
        let mut vfs = Vfs::open_game_dir(&game).unwrap();
        vfs.mount_user_levels(dir.join("levels"));
        let texts = Texts {
            version: GameVersion::English,
        };
        Some(Editor::new(
            vfs,
            texts,
            &crate::view::view_options(0).language_tag,
        ))
    }

    /// The prepared view shows the state of the open document: its objects, players, level defaults and files.
    fn assert_current(editor: &Editor) {
        let doc = editor.doc.as_ref().unwrap();
        let level = editor.level.as_ref().unwrap();
        assert_eq!(level.objects(), doc.objects());
        for object in level.objects() {
            assert_eq!(level.type_name(object.id), doc.type_name(object.guid));
            let properties = doc.object_properties(object.id).unwrap();
            assert_eq!(level.properties(object.id), properties.as_slice());
        }
        let players: Vec<_> = level.players.infos().cloned().collect();
        assert_eq!(players, doc.players());
        assert_eq!(level.players.defaults(), doc.level_defaults());
        let files: Vec<(String, usize)> = doc
            .file_set()
            .into_iter()
            .map(|f| (f.name, f.bytes.len()))
            .collect();
        let shown: Vec<(String, usize)> = level
            .files()
            .iter()
            .map(|f| (f.name.clone(), f.size))
            .collect();
        assert_eq!(shown, files);
    }

    #[test]
    fn the_prepared_view_follows_open_commands_undo_redo_and_save() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = editor(dir.path()) else {
            return;
        };
        assert!(editor.level.is_none());
        editor.open(&Origin::Original(RIVER.into())).unwrap();
        assert_current(&editor);

        // Moving an object: the view shows it at its new place, undo and redo take it back and forth.
        let first = editor.doc.as_ref().unwrap().objects()[0].clone();
        let [x, _, z] = first.position;
        editor.execute(Command::move_objects([(first.id, x + 64.0, z + 64.0)]));
        assert_current(&editor);
        let moved = editor.level.as_ref().unwrap().object(first.id).unwrap();
        assert_ne!(moved.position, first.position);
        editor.undo();
        assert_current(&editor);
        let back = editor.level.as_ref().unwrap().object(first.id).unwrap();
        assert_eq!(back.position, first.position);
        editor.redo();
        assert_current(&editor);

        // A new player shows in the player slots; undo removes it again.
        let before = editor.level.as_ref().unwrap().players.infos().count();
        editor.execute(Command::AddPlayer {
            slot: 5,
            name: "Player 6".into(),
            nation: NATIONS[0].into(),
            kind: 1,
        });
        assert_current(&editor);
        assert_eq!(
            editor.level.as_ref().unwrap().players.infos().count(),
            before + 1
        );
        editor.undo();
        assert_current(&editor);

        // Saved under a new name, the files carry the new base name.
        editor.save_named(Some("Prepared_View"), None).unwrap();
        assert_current(&editor);
        assert_eq!(
            editor.level.as_ref().unwrap().files()[0].name,
            "Prepared_View.lvl"
        );
    }
}
