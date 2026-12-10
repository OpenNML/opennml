//! The outliner in the upper part of the right bar: every object of the level (also the start positions) as a row
//! with type, owner and script name, grouped by owner, by category of the palette or not at all, found by a search
//! for type and script name. [`outline`] builds the rows from the prepared view of the level without egui; [`show`]
//! draws only the rows in sight. A click in the outliner selects like a click on the map (Ctrl and Shift extend the
//! selection), a double click moves the camera to the object; a selection made on the map scrolls the outliner to it.
//! The eye of a row or group hides its objects in the map view ([`crate::hiding`]), a right-click opens a menu
//! ([`crate::outliner_menu`]).

use std::collections::{BTreeMap, BTreeSet};

use opennml_document::owner::SLOTS;
use opennml_document::palette::Palette;
use opennml_document::{NEUTRAL, ObjectId};

use crate::editor::{Action, Editor};
use crate::hiding::ids as hiding;
use crate::level_view::LevelView;
use crate::players::{PlayersView, slot_color};
use crate::texts::{self, Texts};

/// Texts of the outliner (own texts of the editor, `crates/opennml-ui/texts/*.txt`): 99 660-99 699.
pub mod ids {
    pub const OUTLINER: i32 = 99_660;
    pub const SEARCH_HINT: i32 = 99_661;
    pub const GROUP_BY: i32 = 99_662;
    pub const BY_OWNER: i32 = 99_663;
    pub const BY_CATEGORY: i32 = 99_664;
    pub const NO_GROUPING: i32 = 99_665;
    /// `%d`: objects, `%d`: selected objects.
    pub const COUNT: i32 = 99_666;
    /// `%d`: objects found, `%d`: objects, `%d`: selected objects.
    pub const COUNT_FOUND: i32 = 99_667;
    pub const OTHER_TYPES: i32 = 99_668;
    pub const NO_MATCH: i32 = 99_669;
    pub const ROW_HINT: i32 = 99_670;
    pub const CLEAR_SEARCH: i32 = 99_671;
    pub const NO_OBJECTS: i32 = 99_672;
}

/// ID of the search field of the outliner.
pub const SEARCH_FIELD: &str = "outliner_search";

/// State of the outliner panel: grouping, search, where Shift+click starts and the selection it showed last.
#[derive(Debug, Clone, Default)]
pub struct OutlinerPanel {
    pub grouping: Grouping,
    pub search: String,
    /// The object clicked last without Shift: a Shift+click adds the rows from it to the clicked one.
    anchor: Option<ObjectId>,
    /// The selection as the outliner knows it; a different one was made elsewhere (map, details, commands).
    known: BTreeSet<ObjectId>,
}

impl OutlinerPanel {
    /// The object to scroll to once the selection was changed outside the outliner: one that joined it (the
    /// smallest ID), none if objects only left it. Remembers `selection` as known.
    pub fn follow(&mut self, selection: &BTreeSet<ObjectId>) -> Option<ObjectId> {
        if *selection == self.known {
            return None;
        }
        let joined = selection.difference(&self.known).next().copied();
        self.known.clone_from(selection);
        joined
    }
}

impl Editor {
    /// The lines of the outliner for the open document ([`outline`]); `None` without a document.
    pub fn outline(&self) -> Option<Outline<'_>> {
        let (Some(doc), Some(level)) = (&self.doc, &self.level) else {
            return None;
        };
        Some(outline(
            level,
            doc.palette(),
            self.outliner.grouping,
            &self.outliner.search,
            &self.hidden,
            &self.selection,
        ))
    }

    /// A click on the row of object `id`: alone it selects the object, with Ctrl it joins or leaves the selection,
    /// with Shift the rows from the last clicked one to it join the selection (in the order of the rows).
    pub fn outliner_click(&mut self, id: ObjectId, modifiers: egui::Modifiers) {
        let range = match self.outliner.anchor {
            Some(anchor) if modifiers.shift => self.outline().map(|outline| {
                let ids: Vec<ObjectId> = outline
                    .lines
                    .iter()
                    .filter_map(|line| match line {
                        Line::Object(row) => Some(row.id),
                        Line::Group(_) => None,
                    })
                    .collect();
                let at = |id| ids.iter().position(|&i| i == id);
                match (at(anchor), at(id)) {
                    (Some(a), Some(b)) => ids[a.min(b)..=a.max(b)].to_vec(),
                    _ => vec![id],
                }
            }),
            _ => None,
        };
        match range {
            Some(range) => self.selection.extend(range),
            None if modifiers.shift => {
                self.selection.insert(id);
            }
            None => {
                self.click(Some(id), modifiers.command);
                self.outliner.anchor = Some(id);
            }
        }
        self.outliner.known.clone_from(&self.selection);
    }

    /// A double click on the row of object `id`: the camera moves to the object.
    pub fn outliner_double_click(&self, id: ObjectId) -> Vec<Action> {
        self.level
            .as_ref()
            .and_then(|level| level.object(id))
            .map_or_else(Vec::new, |o| {
                vec![Action::LookAt([o.position[0], o.position[2]])]
            })
    }
}

/// How the outliner groups the objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Grouping {
    /// By owner: the player slots 0-7, then neutral.
    #[default]
    Owner,
    /// By the nation and category of the type in the palette; types the palette does not know last.
    Category,
    /// A flat list in file order.
    None,
}

/// What the outliner shows: its lines in order (group headers and object rows) and the counts.
#[derive(Debug, Clone, PartialEq)]
pub struct Outline<'a> {
    pub lines: Vec<Line<'a>>,
    /// Objects of the level.
    pub objects: usize,
    /// Objects the search finds (all without search).
    pub found: usize,
    /// Selected objects of the level (also those the search does not find).
    pub selected: usize,
}

impl Outline<'_> {
    /// The message the outliner shows instead of rows (the level has no objects, or the search finds none), `None`
    /// if it has rows.
    pub fn empty_message(&self) -> Option<i32> {
        if !self.lines.is_empty() {
            None
        } else if self.objects == 0 {
            Some(ids::NO_OBJECTS)
        } else {
            Some(ids::NO_MATCH)
        }
    }

    /// The objects of the rows of the group `key`, in order (none without such a group).
    pub fn rows_of_group(&self, key: GroupKey) -> Vec<ObjectId> {
        let rows = self
            .lines
            .iter()
            .skip_while(|line| !matches!(line, Line::Group(group) if group.key == key))
            .skip(1);
        rows.map_while(|line| match line {
            Line::Object(row) => Some(row.id),
            Line::Group(_) => None,
        })
        .collect()
    }
}

/// One line of the outliner.
#[derive(Debug, Clone, PartialEq)]
pub enum Line<'a> {
    Group(Group<'a>),
    Object(Row<'a>),
}

/// The header of a group: its key and how many of its rows are shown and hidden.
#[derive(Debug, Clone, PartialEq)]
pub struct Group<'a> {
    pub key: GroupKey<'a>,
    /// Rows of the group (that the search finds).
    pub count: usize,
    /// Of these the ones hidden in the map view.
    pub hidden: usize,
}

/// What a group gathers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum GroupKey<'a> {
    /// Objects of a player slot (0-7) or neutral ([`NEUTRAL`], also objects without owner).
    Owner(i32),
    /// Objects whose type has this nation and category in the palette.
    Category {
        nation: Option<&'a str>,
        category: &'a str,
    },
    /// Objects of types the palette does not know.
    OtherTypes,
}

/// One object of the outliner.
#[derive(Debug, Clone, PartialEq)]
pub struct Row<'a> {
    pub id: ObjectId,
    /// Object type (`OBJ_GUID`).
    pub guid: u32,
    /// Name of the type in the project file (`None` for a type it does not know).
    pub type_name: Option<&'a str>,
    /// Player slot or [`NEUTRAL`] (also without owner).
    pub owner: i32,
    pub script_name: Option<&'a str>,
    pub selected: bool,
    /// Hidden in the map view.
    pub hidden: bool,
}

/// The lines of the outliner for the objects of `level`: grouped by `grouping` (categories from `palette`), only the
/// objects whose type or script name contain `search` (ignoring case; all for an empty search), marked as hidden
/// (`hidden`) and selected (`selection`). Groups without rows stay out; within a group the rows keep the file order.
pub fn outline<'a>(
    level: &'a LevelView,
    palette: &'a Palette,
    grouping: Grouping,
    search: &str,
    hidden: &BTreeSet<ObjectId>,
    selection: &BTreeSet<ObjectId>,
) -> Outline<'a> {
    let search = search.trim().to_lowercase();
    let matches = |name: Option<&str>| name.is_some_and(|n| n.to_lowercase().contains(&search));
    let selected = level
        .objects()
        .iter()
        .filter(|o| selection.contains(&o.id))
        .count();
    let rows: Vec<Row> = level
        .objects()
        .iter()
        .map(|object| Row {
            id: object.id,
            guid: object.guid,
            type_name: level.type_name(object.id),
            owner: object.owner.unwrap_or(NEUTRAL),
            script_name: object.script_name.as_deref(),
            selected: selection.contains(&object.id),
            hidden: hidden.contains(&object.id),
        })
        .filter(|row| search.is_empty() || matches(row.type_name) || matches(row.script_name))
        .collect();
    let found = rows.len();
    // The category per type (the palette looks up linearly).
    let categories: BTreeMap<u32, GroupKey> = match grouping {
        Grouping::Category => palette
            .entries()
            .iter()
            .map(|entry| {
                let key = GroupKey::Category {
                    nation: entry.nation.as_deref(),
                    category: &entry.category,
                };
                (entry.guid, key)
            })
            .collect(),
        _ => BTreeMap::new(),
    };
    let key = |row: &Row<'a>| -> Option<GroupKey<'a>> {
        match grouping {
            Grouping::Owner => Some(GroupKey::Owner(row.owner)),
            Grouping::Category => Some(
                categories
                    .get(&row.guid)
                    .copied()
                    .unwrap_or(GroupKey::OtherTypes),
            ),
            Grouping::None => None,
        }
    };
    // Grouped: a stable sort by key keeps the file order within each group.
    let mut keyed: Vec<(Option<GroupKey>, Row)> = rows.into_iter().map(|r| (key(&r), r)).collect();
    keyed.sort_by_key(|(key, _)| *key);
    let mut lines = Vec::with_capacity(keyed.len());
    let mut rest = &keyed[..];
    while let Some((key, _)) = rest.first() {
        let len = rest.iter().take_while(|(k, _)| k == key).count();
        let (group, after) = rest.split_at(len);
        rest = after;
        if let Some(key) = *key {
            lines.push(Line::Group(Group {
                key,
                count: group.len(),
                hidden: group.iter().filter(|(_, r)| r.hidden).count(),
            }));
        }
        lines.extend(group.iter().map(|(_, row)| Line::Object(row.clone())));
    }
    Outline {
        lines,
        objects: level.objects().len(),
        found,
        selected,
    }
}

/// The outliner into `ui` (the upper part of the right bar): search, grouping, counts and the rows in sight.
pub fn show(editor: &mut Editor, ui: &mut egui::Ui) -> Vec<Action> {
    let t = editor.texts;
    ui.heading(t.get(ids::OUTLINER));
    let panel = &mut editor.outliner;
    ui.horizontal(|ui| {
        let clear = !panel.search.is_empty();
        let width = ui.available_width() - if clear { 28.0 } else { 0.0 };
        ui.add(
            egui::TextEdit::singleline(&mut panel.search)
                .id(egui::Id::new(SEARCH_FIELD))
                .hint_text(t.get(ids::SEARCH_HINT))
                .desired_width(width),
        );
        if clear
            && ui
                .small_button("\u{00D7}")
                .on_hover_text(t.get(ids::CLEAR_SEARCH))
                .clicked()
        {
            panel.search.clear();
        }
    });
    ui.horizontal(|ui| {
        ui.label(t.get(ids::GROUP_BY));
        for (grouping, id) in [
            (Grouping::Owner, ids::BY_OWNER),
            (Grouping::Category, ids::BY_CATEGORY),
            (Grouping::None, ids::NO_GROUPING),
        ] {
            ui.selectable_value(&mut panel.grouping, grouping, t.get(id));
        }
    });
    let scroll_to = panel.follow(&editor.selection);
    let Some(outline) = editor.outline() else {
        return Vec::new();
    };
    let count = if outline.found == outline.objects {
        t.fill(
            ids::COUNT,
            &[&outline.objects.to_string(), &outline.selected.to_string()],
        )
    } else {
        t.fill(
            ids::COUNT_FOUND,
            &[
                &outline.found.to_string(),
                &outline.objects.to_string(),
                &outline.selected.to_string(),
            ],
        )
    };
    ui.horizontal(|ui| {
        ui.small(count).on_hover_text(t.get(ids::ROW_HINT));
        if !editor.hidden.is_empty() {
            ui.small(t.fill(hiding::HIDDEN_COUNT, &[&editor.hidden.len().to_string()]));
        }
    });
    ui.separator();
    if let Some(message) = outline.empty_message() {
        ui.weak(t.get(message));
        return Vec::new();
    }
    let Some(level) = editor.level.as_ref() else {
        return Vec::new();
    };
    let players = &level.players;
    let row_height = ui.spacing().interact_size.y;
    let mut area = egui::ScrollArea::vertical()
        .auto_shrink(false)
        .id_salt("outliner_rows");
    let target = scroll_to.and_then(|id| {
        outline
            .lines
            .iter()
            .position(|line| matches!(line, Line::Object(row) if row.id == id))
    });
    if let Some(index) = target {
        // The row in the middle of the list.
        let step = row_height + ui.spacing().item_spacing.y;
        let offset = index as f32 * step - (ui.available_height() - step) / 2.0;
        area = area.vertical_scroll_offset(offset.max(0.0));
    }
    let grouped = editor.outliner.grouping != Grouping::None;
    let mut clicked = None;
    let mut double_clicked = None;
    // The eye of a row or group: the objects whose eye was clicked; a right-click and the entry of its menu.
    let mut group_eye: Option<Vec<ObjectId>> = None;
    let mut row_eye = None;
    let mut secondary = None;
    let mut menu = None;
    let offered = editor.row_actions();
    area.show_rows(ui, row_height, outline.lines.len(), |ui, range| {
        for line in &outline.lines[range] {
            match line {
                Line::Group(group) => {
                    ui.horizontal(|ui| {
                        ui.set_min_height(row_height);
                        let state = crate::hiding::Eye::of_group(group.count, group.hidden);
                        if crate::hiding::eye(ui, state, t.get(hiding::GROUP_EYE_HINT)).clicked() {
                            group_eye = Some(outline.rows_of_group(group.key));
                        }
                        let (label, color) = group_label(t, group.key, players);
                        let mut text = egui::RichText::new(label).strong();
                        if let Some(color) = color {
                            text = text.color(color);
                        }
                        ui.label(text);
                        ui.weak(format!("({})", group.count));
                    });
                }
                Line::Object(row) => {
                    ui.horizontal(|ui| {
                        if grouped {
                            ui.add_space(12.0);
                        }
                        let state = crate::hiding::Eye::of_row(row.hidden);
                        if crate::hiding::eye(ui, state, t.get(hiding::EYE_HINT)).clicked() {
                            row_eye = Some(row.id);
                        }
                        let response = ui.add(row_button(t, row, ui.available_width(), row_height));
                        // egui counts a double click soon after another click as a triple click.
                        if response.double_clicked() || response.triple_clicked() {
                            double_clicked = Some(row.id);
                        } else if response.clicked() {
                            clicked = Some((row.id, ui.input(|i| i.modifiers)));
                        }
                        if response.secondary_clicked() {
                            secondary = Some(row.id);
                        }
                        response.context_menu(|ui| {
                            if let Some(action) = crate::outliner_menu::row_menu(ui, t, &offered) {
                                menu = Some(action);
                            }
                        });
                    });
                }
            }
        }
    });
    drop(outline);
    if let Some((id, modifiers)) = clicked {
        editor.outliner_click(id, modifiers);
    }
    if let Some(id) = secondary {
        editor.outliner_secondary_click(id);
    }
    let mut actions = Vec::new();
    if let Some(ids) = group_eye {
        actions.extend(editor.toggle_all_hidden(&ids));
    }
    if let Some(id) = row_eye {
        actions.extend(editor.toggle_hidden(id));
    }
    if let Some(action) = menu {
        actions.extend(editor.outliner_menu(action));
    }
    if let Some(id) = double_clicked {
        actions.extend(editor.outliner_double_click(id));
    }
    actions
}

/// The row of an object: type and script name on the left, the owner in the color of its slot on the right.
fn row_button<'a>(t: Texts, row: &Row, width: f32, height: f32) -> egui::Button<'a> {
    let type_name = row
        .type_name
        .map_or_else(|| row.guid.to_string(), str::to_string);
    let left = match row.script_name {
        Some(name) => format!("{type_name}  \"{name}\""),
        None => type_name,
    };
    let owner = crate::details::owner_name(t, row.owner);
    let owner = match owner_color(row.owner) {
        Some(color) => egui::RichText::new(owner).color(color),
        None => egui::RichText::new(owner).weak(),
    };
    // A hidden object is listed dimmed.
    let left = if row.hidden {
        egui::RichText::new(left).weak()
    } else {
        egui::RichText::new(left)
    };
    egui::Button::selectable(row.selected, left)
        .right_text(owner)
        .min_size(egui::vec2(width, height))
        .truncate()
}

/// Label of a group and the color of its slot.
fn group_label(t: Texts, key: GroupKey, players: &PlayersView) -> (String, Option<egui::Color32>) {
    match key {
        GroupKey::Owner(owner) => (players.owner_label(t, owner), owner_color(owner)),
        GroupKey::Category { nation, category } => {
            let nation = nation.map_or_else(|| t.get(texts::NO_NATION), str::to_string);
            let label = if category.is_empty() {
                nation
            } else {
                format!("{nation} / {category}")
            };
            (label, None)
        }
        GroupKey::OtherTypes => (t.get(ids::OTHER_TYPES), None),
    }
}

/// The color of a player slot (none for neutral).
fn owner_color(owner: i32) -> Option<egui::Color32> {
    SLOTS.contains(&owner).then(|| slot_color(owner))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use opennml_document::{NEUTRAL, Origin, START_POSITION_GUID};
    use opennml_rda::GameVersion;

    use super::*;
    use crate::testkit::river;

    /// The object rows of `outline` in order.
    fn rows<'a>(outline: &'a Outline<'a>) -> Vec<&'a Row<'a>> {
        outline
            .lines
            .iter()
            .filter_map(|line| match line {
                Line::Object(row) => Some(row),
                Line::Group(_) => None,
            })
            .collect()
    }

    /// The groups of `outline` with the rows below each.
    fn groups<'a>(outline: &'a Outline<'a>) -> Vec<(&'a Group<'a>, Vec<&'a Row<'a>>)> {
        let mut groups: Vec<(&Group, Vec<&Row>)> = Vec::new();
        for line in &outline.lines {
            match line {
                Line::Group(group) => groups.push((group, Vec::new())),
                Line::Object(row) => groups.last_mut().expect("row before a group").1.push(row),
            }
        }
        groups
    }

    #[test]
    fn without_grouping_every_object_is_a_row_in_file_order() {
        let dir = tempfile::tempdir().unwrap();
        let Some(editor) = river(dir.path()) else {
            return;
        };
        let level = editor.level.as_ref().unwrap();
        let palette = editor.doc.as_ref().unwrap().palette();
        let none = BTreeSet::new();
        let outline = outline(level, palette, Grouping::None, "", &none, &none);
        assert!(outline.lines.iter().all(|l| matches!(l, Line::Object(_))));
        let ids: Vec<ObjectId> = rows(&outline).iter().map(|r| r.id).collect();
        let all: Vec<ObjectId> = level.objects().iter().map(|o| o.id).collect();
        assert_eq!(ids, all);
        assert_eq!(outline.objects, 818);
        assert_eq!(outline.found, 818);
        assert_eq!(outline.selected, 0);
        // The two start positions are rows too, owned by their slot.
        let starts: Vec<&Row> = rows(&outline)
            .into_iter()
            .filter(|r| r.guid == START_POSITION_GUID)
            .collect();
        assert_eq!(starts.len(), 2);
        assert!(starts.iter().all(|r| r.owner != NEUTRAL));
        // A row tells type, owner and script name of its object.
        let first = &level.objects()[0];
        let row = rows(&outline)[0];
        assert_eq!(row.type_name, level.type_name(first.id));
        assert_eq!(row.owner, first.owner.unwrap_or(NEUTRAL));
        assert_eq!(row.script_name, first.script_name.as_deref());
    }

    #[test]
    fn by_owner_the_slots_come_in_order_then_neutral() {
        let dir = tempfile::tempdir().unwrap();
        let Some(editor) = river(dir.path()) else {
            return;
        };
        let level = editor.level.as_ref().unwrap();
        let palette = editor.doc.as_ref().unwrap().palette();
        let none = BTreeSet::new();
        let outline = outline(level, palette, Grouping::Owner, "", &none, &none);
        let groups = groups(&outline);
        let keys: Vec<GroupKey> = groups.iter().map(|(g, _)| g.key).collect();
        // The level has players on slots 0 and 2.
        let slots: Vec<i32> = level.players.infos().map(|p| p.slot).collect();
        assert_eq!(slots, [0, 2]);
        assert_eq!(
            keys,
            [
                GroupKey::Owner(0),
                GroupKey::Owner(2),
                GroupKey::Owner(NEUTRAL)
            ]
        );
        let mut seen = BTreeSet::new();
        for (group, rows) in &groups {
            assert_eq!(group.count, rows.len());
            assert_eq!(group.hidden, 0);
            for row in rows {
                assert_eq!(GroupKey::Owner(row.owner), group.key);
                assert!(seen.insert(row.id), "{:?} twice", row.id);
            }
            // File order within a group.
            assert!(rows.windows(2).all(|w| {
                let index = |id| level.objects().iter().position(|o| o.id == id);
                index(w[0].id) < index(w[1].id)
            }));
        }
        assert_eq!(seen.len(), 818);
        // Each slot group holds its start position.
        for (_, rows) in &groups[..2] {
            assert!(rows.iter().any(|r| r.guid == START_POSITION_GUID));
        }
    }

    #[test]
    fn by_category_the_groups_follow_the_palette() {
        let dir = tempfile::tempdir().unwrap();
        let Some(editor) = river(dir.path()) else {
            return;
        };
        let level = editor.level.as_ref().unwrap();
        let palette = editor.doc.as_ref().unwrap().palette();
        let none = BTreeSet::new();
        let outline = outline(level, palette, Grouping::Category, "", &none, &none);
        let groups = groups(&outline);
        assert!(groups.len() > 3, "{} groups", groups.len());
        let mut seen = BTreeSet::new();
        for (group, rows) in &groups {
            assert_eq!(group.count, rows.len());
            for row in rows {
                // The group of a row is the nation and category of its type in the palette.
                let expected = match palette.get(row.guid) {
                    Some(entry) => GroupKey::Category {
                        nation: entry.nation.as_deref(),
                        category: &entry.category,
                    },
                    None => GroupKey::OtherTypes,
                };
                assert_eq!(group.key, expected, "{:?}", row.type_name);
                assert!(seen.insert(row.id));
            }
        }
        assert_eq!(seen.len(), 818);
        // Every group once, in the order of the palette (without nation first), unknown types last.
        let keys: Vec<GroupKey> = groups.iter().map(|(g, _)| g.key).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(keys, sorted);
        // The start positions have their group too.
        let starts = groups
            .iter()
            .flat_map(|(_, rows)| rows)
            .filter(|r| r.guid == START_POSITION_GUID)
            .count();
        assert_eq!(starts, 2);
    }

    #[test]
    fn the_search_finds_type_names_ignoring_case() {
        let dir = tempfile::tempdir().unwrap();
        let Some(editor) = river(dir.path()) else {
            return;
        };
        let level = editor.level.as_ref().unwrap();
        let palette = editor.doc.as_ref().unwrap().palette();
        let none = BTreeSet::new();
        // "Palme 01" to "Palme 06" (38 objects) and "Stechpalme 03/05/06" (3), all neutral.
        let outline = outline(level, palette, Grouping::Owner, " PALME", &none, &none);
        assert_eq!(outline.found, 41);
        assert_eq!(outline.objects, 818);
        let groups = groups(&outline);
        assert_eq!(groups.len(), 1, "groups without a row stay out");
        assert_eq!(groups[0].0.key, GroupKey::Owner(NEUTRAL));
        assert_eq!(groups[0].0.count, 41);
        assert!(groups[0].1.iter().all(|r| {
            let name = r.type_name.unwrap();
            name.starts_with("Palme ") || name.starts_with("Stechpalme ")
        }));
        // Nothing found: no lines.
        let nothing = super::outline(
            level,
            palette,
            Grouping::Category,
            "no such type",
            &none,
            &none,
        );
        assert!(nothing.lines.is_empty());
        assert_eq!(nothing.found, 0);
    }

    #[test]
    fn the_search_finds_script_names_ignoring_case() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let campaign = "data/levels/kampagne1/kamp1-1/kamp1-1.lvl";
        editor.open(&Origin::Original(campaign.into())).unwrap();
        let level = editor.level.as_ref().unwrap();
        let palette = editor.doc.as_ref().unwrap().palette();
        let none = BTreeSet::new();
        // The headquarters of Drake is a "Bürgerhaus (Eng)" named "drake hauptquartier".
        let outline = outline(level, palette, Grouping::None, "Drake", &none, &none);
        let found: Vec<(Option<&str>, Option<&str>)> = rows(&outline)
            .iter()
            .map(|r| (r.type_name, r.script_name))
            .collect();
        assert_eq!(
            found,
            [(Some("Bürgerhaus (Eng)"), Some("drake hauptquartier"))]
        );
        let escort = super::outline(level, palette, Grouping::None, "ESKORTE", &none, &none);
        assert_eq!(escort.found, 2);
    }

    /// The IDs of the object rows of the editor's outline, in order.
    fn shown(editor: &Editor) -> Vec<ObjectId> {
        rows(&editor.outline().unwrap())
            .iter()
            .map(|r| r.id)
            .collect()
    }

    /// The rows of the editor's outline marked as selected.
    fn marked(editor: &Editor) -> BTreeSet<ObjectId> {
        let outline = editor.outline().unwrap();
        rows(&outline)
            .iter()
            .filter(|r| r.selected)
            .map(|r| r.id)
            .collect()
    }

    #[test]
    fn a_selection_on_the_map_is_marked_in_the_outliner_and_scrolled_to() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let ids = shown(&editor);
        editor.outliner.follow(&editor.selection);
        editor.click(Some(ids[500]), false);
        assert_eq!(marked(&editor), BTreeSet::from([ids[500]]));
        assert_eq!(editor.outline().unwrap().selected, 1);
        assert_eq!(editor.outliner.follow(&editor.selection), Some(ids[500]));
        // Once: the next pass leaves the scrolling to the user.
        assert_eq!(editor.outliner.follow(&editor.selection), None);
        // An object added on the map is the one to scroll to.
        editor.click(Some(ids[20]), true);
        assert_eq!(marked(&editor), BTreeSet::from([ids[20], ids[500]]));
        assert_eq!(editor.outliner.follow(&editor.selection), Some(ids[20]));
        // Clearing the selection scrolls nowhere.
        editor.click(None, false);
        assert!(marked(&editor).is_empty());
        assert_eq!(editor.outliner.follow(&editor.selection), None);
    }

    #[test]
    fn a_click_in_the_outliner_is_the_selection_of_the_editor() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let ctrl = egui::Modifiers::COMMAND;
        let shift = egui::Modifiers::SHIFT;
        let plain = egui::Modifiers::NONE;
        editor.outliner.grouping = Grouping::None;
        let ids = shown(&editor);
        editor.outliner.follow(&editor.selection);
        editor.outliner_click(ids[1], plain);
        assert_eq!(editor.selection, BTreeSet::from([ids[1]]));
        editor.outliner_click(ids[3], ctrl);
        assert_eq!(editor.selection, BTreeSet::from([ids[1], ids[3]]));
        editor.outliner_click(ids[1], ctrl);
        assert_eq!(editor.selection, BTreeSet::from([ids[3]]));
        assert_eq!(marked(&editor), editor.selection);
        // Shift adds the rows from the last clicked one to the clicked one.
        editor.outliner_click(ids[0], plain);
        editor.outliner_click(ids[3], shift);
        assert_eq!(
            editor.selection,
            BTreeSet::from_iter(ids[..4].iter().copied())
        );
        assert_eq!(marked(&editor), editor.selection);
        // The outliner does not scroll to a selection made in it.
        assert_eq!(editor.outliner.follow(&editor.selection), None);
        // A plain click replaces the selection, also one made on the map.
        editor.click(Some(ids[9]), false);
        editor.outliner_click(ids[2], plain);
        assert_eq!(editor.selection, BTreeSet::from([ids[2]]));
    }

    #[test]
    fn shift_click_follows_the_order_of_the_rows() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let outline = editor.outline().unwrap();
        let groups = groups(&outline);
        // By owner the last object of slot 0 and the first of slot 2 are neighbours, but not in file order.
        let last_of_0 = groups[0].1.last().unwrap().id;
        let first_of_2 = groups[1].1[0].id;
        editor.outliner_click(last_of_0, egui::Modifiers::NONE);
        editor.outliner_click(first_of_2, egui::Modifiers::SHIFT);
        assert_eq!(editor.selection, BTreeSet::from([last_of_0, first_of_2]));
    }

    #[test]
    fn a_double_click_moves_the_camera_to_the_object() {
        let dir = tempfile::tempdir().unwrap();
        let Some(editor) = river(dir.path()) else {
            return;
        };
        let object = editor.level.as_ref().unwrap().objects()[7].clone();
        let [x, _, z] = object.position;
        assert_eq!(
            editor.outliner_double_click(object.id),
            [Action::LookAt([x, z])]
        );
    }

    #[test]
    fn hidden_objects_stay_in_the_outliner_marked_as_hidden() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let ids = shown(&editor);
        editor.hidden = BTreeSet::from([ids[0], ids[1]]);
        let outline = editor.outline().unwrap();
        assert_eq!(outline.found, 818);
        let hidden: BTreeSet<ObjectId> = rows(&outline)
            .iter()
            .filter(|r| r.hidden)
            .map(|r| r.id)
            .collect();
        assert_eq!(hidden, editor.hidden);
        let total: usize = groups(&outline).iter().map(|(g, _)| g.hidden).sum();
        assert_eq!(total, 2);
    }

    /// An editor with a new empty level of 64 x 64 tiles.
    fn empty_level(dir: &std::path::Path) -> Option<Editor> {
        use opennml_document::new_level::{EmptyLevel, NewLevel, project_textures};
        let mut editor = crate::testkit::editor(dir)?;
        let textures = project_textures(&editor.vfs).unwrap();
        let level = NewLevel::Empty(EmptyLevel {
            size: 64,
            base_texture: *textures.keys().next().unwrap(),
            height: 0.0,
            water_level: -10.0,
        });
        editor.new_level(&level).unwrap();
        Some(editor)
    }

    /// Height of the outliner's part of the right bar after `passes` passes of the surface of `editor` in `ctx`.
    fn outliner_height(ctx: &egui::Context, editor: &mut Editor, passes: usize) -> f32 {
        for _ in 0..passes {
            crate::testkit::pass(ctx, editor, Vec::new());
        }
        egui::PanelState::load(ctx, egui::Id::new("outliner"))
            .expect("the outliner was shown")
            .size()
            .y
    }

    /// The outliner of an empty level is as high as that of a level with objects, and stays so when objects come:
    /// their rows show.
    #[test]
    fn the_outliner_of_an_empty_level_keeps_its_height_when_objects_come() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = empty_level(dir.path()) else {
            return;
        };
        let ctx = egui::Context::default();
        outliner_height(&ctx, &mut editor, 3);
        for slot in 0..2 {
            editor.execute(opennml_document::Command::SetStartPosition {
                slot,
                x: 1000.0 + 500.0 * slot as f32,
                z: 1000.0,
            });
        }
        let empty_first = outliner_height(&ctx, &mut editor, 3);
        // Nothing creeps from pass to pass.
        assert_eq!(outliner_height(&ctx, &mut editor, 3), empty_first);

        let river_dir = tempfile::tempdir().unwrap();
        let mut river = river(river_dir.path()).unwrap();
        let river_ctx = egui::Context::default();
        assert_eq!(empty_first, outliner_height(&river_ctx, &mut river, 3));
    }

    /// Without objects the outliner says that the level has none; "no object matches" only answers a search.
    #[test]
    fn an_empty_level_has_its_own_message_in_the_outliner() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = empty_level(dir.path()) else {
            return;
        };
        assert_eq!(
            editor.outline().unwrap().empty_message(),
            Some(ids::NO_OBJECTS)
        );
        editor.outliner.search = "palm".into();
        assert_eq!(
            editor.outline().unwrap().empty_message(),
            Some(ids::NO_OBJECTS)
        );

        let river_dir = tempfile::tempdir().unwrap();
        let mut river = river(river_dir.path()).unwrap();
        assert_eq!(river.outline().unwrap().empty_message(), None);
        river.outliner.search = "no such type".into();
        assert_eq!(
            river.outline().unwrap().empty_message(),
            Some(ids::NO_MATCH)
        );
    }

    /// Every text of the outliner exists in both languages.
    #[test]
    fn every_outliner_text_exists_in_both_languages() {
        crate::texts::assert_texts_exist(ids::OUTLINER..=ids::NO_OBJECTS);
        let english = Texts {
            version: GameVersion::English,
        };
        assert_eq!(
            english.fill(ids::COUNT, &["818", "2"]),
            "818 objects, 2 selected"
        );
        let german = Texts {
            version: GameVersion::German,
        };
        assert_eq!(
            german.fill(ids::COUNT_FOUND, &["41", "818", "0"]),
            "41 von 818 Objekten, 0 ausgewählt"
        );
    }
}
