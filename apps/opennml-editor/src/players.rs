//! Panel of the players, start positions and level defaults: add and remove player slots, name, nation and type,
//! starting resources, the start position (set with a click on the map) and the level defaults (default starting
//! resources, season and time of day). Every change is one command of the document.

use opennml_document::owner::SLOTS;
use opennml_document::{
    Command, Document, LevelDefaults, NATIONS, ObjectInfo, PlayerInfo, Resource, Resources, Season,
};

use crate::texts::{self, Texts};

/// Highest amount of a resource (`data/config/levelresources.cfg`, slider `MAX`).
const MAX_AMOUNT: u32 = 100_000;

/// State of the panel between passes.
#[derive(Debug, Default)]
pub struct PlayersPanel {
    /// Slot whose start position the next click on the map sets.
    pub placing_start: Option<i32>,
    /// Slot to open and scroll to in the next pass (a finding of the check about it was chosen).
    pub reveal: Option<i32>,
    /// Slot whose removal waits for confirmation.
    confirm_remove: Option<i32>,
    /// Text of a field while it has the focus (it applies when the field loses it).
    text_edit: Option<(Field, String)>,
    /// Amount of a field while it is dragged or typed: field, value, value before.
    amount_edit: Option<(Field, f64, f64)>,
}

/// A field of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Name(i32),
    StartResource(i32, Resource),
    LevelResource(Resource),
}

/// What the panel shows, taken from the document when it changes ([`crate::level_view::LevelView`]).
pub struct PlayersView {
    players: Vec<PlayerRow>,
    defaults: LevelDefaults,
}

struct PlayerRow {
    info: PlayerInfo,
    /// Name with a leading text ID resolved.
    display_name: String,
    /// Objects the slot owns (they go with the player).
    objects: usize,
}

impl PlayersView {
    /// The players of `doc` with `objects`, the objects of `doc`; `display_name` resolves a stored name for display.
    pub fn new(
        doc: &Document,
        objects: &[ObjectInfo],
        display_name: impl Fn(&str) -> String,
    ) -> Self {
        let players = doc
            .players()
            .into_iter()
            .map(|info| PlayerRow {
                display_name: display_name(&info.name),
                objects: objects
                    .iter()
                    .filter(|o| o.owner == Some(info.slot))
                    .count(),
                info,
            })
            .collect();
        Self {
            players,
            defaults: doc.level_defaults(),
        }
    }

    /// The players in file order.
    pub fn infos(&self) -> impl Iterator<Item = &PlayerInfo> {
        self.players.iter().map(|p| &p.info)
    }

    /// The level defaults.
    #[cfg(test)]
    pub fn defaults(&self) -> LevelDefaults {
        self.defaults
    }

    /// Name of an owner: the slot with the nation of its player ("Slot 2 (Eng)"), or neutral.
    pub fn owner_label(&self, t: Texts, owner: i32) -> String {
        if !SLOTS.contains(&owner) {
            return t.get(texts::NEUTRAL_NAME);
        }
        let slot = t.fill(texts::SLOT_NUMBER, &[&owner.to_string()]);
        match self.infos().find(|p| p.slot == owner) {
            Some(player) => format!("{slot} ({})", player.nation),
            None => slot,
        }
    }

    fn has_slot(&self, slot: i32) -> bool {
        self.players.iter().any(|p| p.info.slot == slot)
    }

    /// The first player slot without a player.
    fn free_slot(&self) -> Option<i32> {
        SLOTS.clone().find(|&slot| !self.has_slot(slot))
    }
}

/// The color of player slot `slot` on the surface: the marker color of the game.
pub fn slot_color(slot: i32) -> egui::Color32 {
    let [r, g, b, _] = opennml_world::markers::marker_color(slot);
    egui::Color32::from_rgb(r, g, b)
}

/// The section "Players" and "Level defaults" of the level panel. Returns the command a change asks for.
pub fn section(
    ui: &mut egui::Ui,
    t: Texts,
    view: &PlayersView,
    panel: &mut PlayersPanel,
) -> Option<Command> {
    if panel.placing_start.is_some_and(|slot| !view.has_slot(slot)) {
        panel.placing_start = None;
    }
    if panel
        .confirm_remove
        .is_some_and(|slot| !view.has_slot(slot))
    {
        panel.confirm_remove = None;
    }
    let mut command = None;
    let mut out = |c: Option<Command>| {
        if command.is_none() {
            command = c;
        }
    };
    ui.heading(t.get(texts::PLAYERS));
    for row in &view.players {
        out(player(ui, t, row, view.players.len(), panel));
    }
    ui.horizontal(|ui| {
        let free = view.free_slot();
        let add = ui.add_enabled(free.is_some(), egui::Button::new(t.get(texts::ADD_PLAYER)));
        if let (true, Some(slot)) = (add.clicked(), free) {
            // Nation and type of the last player, like the block the new player is copied from.
            let last = view.players.last().map(|p| &p.info);
            out(Some(Command::AddPlayer {
                slot,
                name: t.fill(texts::DEFAULT_PLAYER_NAME, &[&(slot + 1).to_string()]),
                nation: last.map_or_else(|| NATIONS[0].to_string(), |p| p.nation.clone()),
                kind: last.map_or(0, |p| p.kind),
            }));
        }
        if free.is_none() {
            ui.label(t.get(texts::NO_FREE_SLOT));
        }
    });
    ui.small(t.get(texts::PLAYERS_HINT));
    ui.separator();
    ui.heading(t.get(texts::LEVEL_DEFAULTS));
    egui::Grid::new("level_defaults")
        .num_columns(2)
        .show(ui, |ui| {
            for resource in Resource::ALL {
                ui.label(t.resource(resource));
                let field = Field::LevelResource(resource);
                let current = view.defaults.resources.get(resource);
                if let Some(amount) = amount_field(ui, field, current, &mut panel.amount_edit) {
                    out(Some(Command::SetLevelResource { resource, amount }));
                }
                ui.end_row();
            }
            ui.label(t.get(texts::SEASON));
            let shown = view
                .defaults
                .season
                .map_or_else(|| t.get(texts::NOT_SET), |s| t.season(s));
            egui::ComboBox::from_id_salt("season")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for season in Season::ALL {
                        let selected = view.defaults.season == Some(season);
                        if ui.selectable_label(selected, t.season(season)).clicked() && !selected {
                            out(Some(Command::SetSeason { season }));
                        }
                    }
                });
            ui.end_row();
        });
    command
}

/// One player: a header with slot, name, nation and type, opened the fields.
fn player(
    ui: &mut egui::Ui,
    t: Texts,
    row: &PlayerRow,
    count: usize,
    panel: &mut PlayersPanel,
) -> Option<Command> {
    let info = &row.info;
    let slot = info.slot;
    let title = format!(
        "{} - {} ({}, {})",
        t.fill(texts::SLOT_NUMBER, &[&slot.to_string()]),
        row.display_name,
        info.nation,
        t.player_kind(info.kind)
    );
    let mut command = None;
    let reveal = panel.reveal == Some(slot);
    let response = egui::CollapsingHeader::new(egui::RichText::new(title).color(slot_color(slot)))
        .id_salt(("player", slot))
        .open(reveal.then_some(true))
        .show(ui, |ui| {
            egui::Grid::new(("player_fields", slot))
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label(t.get(texts::NAME));
                    if let Some(name) = name_field(ui, slot, &info.name, &mut panel.text_edit) {
                        command = Some(Command::SetPlayer {
                            slot,
                            name: Some(name),
                            nation: None,
                            kind: None,
                        });
                    }
                    ui.end_row();
                    ui.label(t.get(texts::NATION));
                    egui::ComboBox::from_id_salt(("nation", slot))
                        .selected_text(&info.nation)
                        .show_ui(ui, |ui| {
                            for nation in NATIONS {
                                let selected = info.nation == nation;
                                if ui.selectable_label(selected, nation).clicked() && !selected {
                                    command = Some(Command::SetPlayer {
                                        slot,
                                        name: None,
                                        nation: Some(nation.to_string()),
                                        kind: None,
                                    });
                                }
                            }
                        });
                    ui.end_row();
                    ui.label(t.get(texts::KIND));
                    egui::ComboBox::from_id_salt(("kind", slot))
                        .selected_text(t.player_kind(info.kind))
                        .show_ui(ui, |ui| {
                            for kind in 0..=2 {
                                let selected = info.kind == kind;
                                if ui.selectable_label(selected, t.player_kind(kind)).clicked()
                                    && !selected
                                {
                                    command = Some(Command::SetPlayer {
                                        slot,
                                        name: None,
                                        nation: None,
                                        kind: Some(kind),
                                    });
                                }
                            }
                        });
                    ui.end_row();
                    ui.strong(t.get(texts::STARTING_RESOURCES));
                    ui.end_row();
                    for resource in Resource::ALL {
                        ui.label(t.resource(resource));
                        let field = Field::StartResource(slot, resource);
                        let current = info.resources.get(resource);
                        if let Some(amount) =
                            amount_field(ui, field, current, &mut panel.amount_edit)
                        {
                            command = Some(Command::SetStartResource {
                                slot,
                                resource,
                                amount,
                            });
                        }
                        ui.end_row();
                    }
                    ui.label(t.get(texts::START_POSITION));
                    ui.horizontal(|ui| {
                        match info.start_position {
                            Some([x, _, z]) => ui.label(format!("{x:.0}, {z:.0}")),
                            None => ui.label(t.get(texts::NONE)),
                        };
                        let placing = panel.placing_start == Some(slot);
                        if ui
                            .selectable_label(placing, t.get(texts::SET_ON_MAP))
                            .clicked()
                        {
                            panel.placing_start = (!placing).then_some(slot);
                        }
                    });
                    ui.end_row();
                });
            if panel.placing_start == Some(slot) {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    t.fill(texts::PLACING_START, &[&slot.to_string()]),
                );
            }
            if panel.confirm_remove == Some(slot) {
                ui.label(t.fill(
                    texts::REMOVE_PLAYER_QUESTION,
                    &[&slot.to_string(), &row.objects.to_string()],
                ));
                ui.horizontal(|ui| {
                    if ui.button(t.get(texts::REMOVE)).clicked() {
                        panel.confirm_remove = None;
                        command = Some(Command::RemovePlayer { slot });
                    }
                    if ui.button(t.get(texts::CANCEL)).clicked() {
                        panel.confirm_remove = None;
                    }
                });
            } else {
                let remove = egui::Button::new(t.get(texts::REMOVE_PLAYER));
                if ui.add_enabled(count > 1, remove).clicked() {
                    panel.confirm_remove = Some(slot);
                }
            }
        });
    if reveal {
        response
            .header_response
            .scroll_to_me(Some(egui::Align::Center));
        panel.reveal = None;
    }
    command
}

/// Text field of a player name: the stored name (a leading text ID stays visible); the edited text applies when the
/// field loses the focus.
fn name_field(
    ui: &mut egui::Ui,
    slot: i32,
    current: &str,
    edit: &mut Option<(Field, String)>,
) -> Option<String> {
    let field = Field::Name(slot);
    let mut text = match edit {
        Some((f, text)) if *f == field => text.clone(),
        _ => current.to_string(),
    };
    let response = ui.text_edit_singleline(&mut text);
    if response.has_focus() {
        *edit = Some((field, text));
        return None;
    }
    if !matches!(edit, Some((f, _)) if *f == field) {
        return None;
    }
    *edit = None;
    (text != current).then_some(text)
}

/// Amount of a resource (`None` shows as "not set" until it is changed): applies when dragging stops or typing ends.
fn amount_field(
    ui: &mut egui::Ui,
    field: Field,
    current: Option<i32>,
    edit: &mut Option<(Field, f64, f64)>,
) -> Option<u32> {
    let shown = f64::from(current.unwrap_or(0).max(0));
    let (mut value, before) = match edit {
        Some((f, value, before)) if *f == field => (*value, *before),
        _ => (shown, shown),
    };
    let mut drag = egui::DragValue::new(&mut value)
        .range(0..=MAX_AMOUNT)
        .speed(10.0);
    if current.is_none() && !matches!(edit, Some((f, ..)) if *f == field) {
        drag = drag.custom_formatter(|_, _| "-".to_string());
    }
    let response = ui.add(drag);
    if response.dragged() || response.has_focus() {
        *edit = Some((field, value, before));
        return None;
    }
    let was_editing = matches!(edit, Some((f, ..)) if *f == field);
    if was_editing {
        *edit = None;
    }
    let changed = if was_editing {
        value != before
    } else {
        response.changed() && value != shown
    };
    changed.then(|| value.round() as u32)
}

/// Starting resources as text (log of the scripted runs).
pub fn resources_text(resources: &Resources) -> String {
    let amount = |v: Option<i32>| v.map_or_else(|| "-".to_string(), |v| v.to_string());
    format!(
        "wood {}, food {}, gold {}",
        amount(resources.wood),
        amount(resources.food),
        amount(resources.gold)
    )
}
