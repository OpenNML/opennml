//! Surface of the test play: the menu entries to start it (with the slot to play), and while it runs its panel
//! (kind, slot switch, pause, game speed, fog off, steps, checksum, end) beside the picture of the match.

use opennml_document::Severity;

use crate::check_panel::ids;
use crate::editor::{Action, Editor};
use crate::test_play::TestAction;
use crate::texts;

/// Entries of the menu "Test play": start (F5), the check of the level (F7; the number of its errors if they block
/// the test play) and the slot to play.
pub fn start_menu(editor: &mut Editor, ui: &mut egui::Ui) -> Vec<Action> {
    let t = editor.texts;
    let mut actions = Vec::new();
    let Some(level) = &editor.level else {
        ui.add_enabled(false, egui::Button::new(t.get(texts::START_TEST_PLAY)));
        return actions;
    };
    let players: Vec<(u8, String)> = level
        .players
        .infos()
        .filter_map(|p| {
            let slot = u8::try_from(p.slot).ok()?;
            let label = format!(
                "{} - {} ({})",
                t.fill(texts::SLOT_NUMBER, &[&slot.to_string()]),
                editor.player_name(&p.name),
                t.player_kind(p.kind)
            );
            Some((slot, label))
        })
        .collect();
    let start = egui::Button::new(t.get(texts::START_TEST_PLAY)).shortcut_text("F5");
    if ui.add(start).clicked() {
        actions.push(Action::StartTestPlay(editor.test_slot));
        ui.close();
    }
    let check = egui::Button::new(t.get(ids::CHECK_LEVEL)).shortcut_text("F7");
    if ui.add(check).clicked() {
        editor.run_check();
        ui.close();
    }
    // A check of this state with errors: they block the test play.
    let counts = editor
        .doc
        .as_ref()
        .and_then(|doc| editor.check.current(doc))
        .map(|findings| {
            let errors = findings
                .iter()
                .filter(|f| f.severity == Severity::Error)
                .count();
            (errors, findings.len() - errors)
        });
    if let Some((errors, warnings)) = counts.filter(|&(errors, _)| errors > 0) {
        let counts = t.fill(ids::COUNTS, &[&errors.to_string(), &warnings.to_string()]);
        ui.colored_label(ui.visuals().error_fg_color, counts);
    }
    ui.separator();
    ui.label(t.get(texts::PLAY_AS));
    ui.radio_value(&mut editor.test_slot, None, t.get(texts::FIRST_HUMAN));
    for (slot, label) in players {
        ui.radio_value(&mut editor.test_slot, Some(slot), label);
    }
    ui.separator();
    ui.small(t.get(texts::TEST_HINT));
    actions
}

/// The panel of the running test play in the right bar and the picture of the match in the rest of the view. The picture's area goes
/// to [`Editor::test_area`] (the host draws the match in its size and passes the input over it on).
pub fn panel(editor: &mut Editor, ui: &mut egui::Ui) -> Vec<Action> {
    let Some(status) = editor.test.clone() else {
        return Vec::new();
    };
    let t = editor.texts;
    let mut actions = Vec::new();
    egui::Panel::right(crate::editor::RIGHT_BAR)
        .default_size(crate::editor::RIGHT_BAR_WIDTH)
        .show(ui, |ui| {
            ui.heading(t.get(texts::TEST_PLAY));
            ui.label(t.get(match status.kind {
                opennml_document::TestPlayKind::Map => texts::TEST_MAP,
                opennml_document::TestPlayKind::Scenario => texts::TEST_SCENARIO,
            }));
            ui.separator();
            egui::Grid::new("test_play_settings")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label(t.get(texts::SLOT_PLAYED));
                    let shown = status
                        .slots
                        .iter()
                        .find(|(s, _)| *s == status.slot)
                        .map_or_else(|| status.slot.to_string(), |(s, n)| format!("{s} - {n}"));
                    egui::ComboBox::from_id_salt("test_slot")
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            for (slot, name) in &status.slots {
                                let label = format!("{slot} - {name}");
                                if ui.selectable_label(*slot == status.slot, label).clicked()
                                    && *slot != status.slot
                                {
                                    actions.push(Action::TestPlay(TestAction::SetSlot(*slot)));
                                }
                            }
                        });
                    ui.end_row();
                    ui.label(t.get(texts::GAME_SPEED));
                    let mut speed = status.speed;
                    let slider = egui::Slider::new(&mut speed, 0..=opennml_control::MAX_TEST_SPEED);
                    if ui.add(slider).changed() {
                        actions.push(Action::TestPlay(TestAction::SetSpeed(speed)));
                    }
                    ui.end_row();
                });
            let mut paused = status.paused;
            if ui.checkbox(&mut paused, t.get(texts::PAUSE)).changed() {
                actions.push(Action::TestPlay(TestAction::SetPaused(paused)));
            }
            let mut fog_off = status.fog_off;
            if ui.checkbox(&mut fog_off, t.get(texts::FOG_OFF)).changed() {
                actions.push(Action::TestPlay(TestAction::SetFogOff(fog_off)));
            }
            ui.separator();
            egui::Grid::new("test_play_counters")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label(t.get(texts::STEPS));
                    ui.monospace(status.steps.to_string());
                    ui.end_row();
                    ui.label(t.get(texts::CHECKSUM));
                    ui.monospace(format!("{:016x}", status.checksum));
                    ui.end_row();
                });
            ui.separator();
            if ui.button(t.get(texts::END_TEST_PLAY)).clicked() {
                actions.push(Action::TestPlay(TestAction::End));
            }
            ui.small(t.get(texts::TEST_HINT));
        });
    egui::CentralPanel::no_frame().show(ui, |ui| {
        let rect = ui.max_rect();
        ui.allocate_rect(rect, egui::Sense::click_and_drag());
        let ppp = ui.ctx().pixels_per_point();
        let size = (
            (rect.width() * ppp).round().max(1.0) as u32,
            (rect.height() * ppp).round().max(1.0) as u32,
        );
        ui.painter().image(
            status.texture,
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
        editor.test_area = Some((rect, size));
    });
    actions
}
