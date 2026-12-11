//! Panel "Check": the findings of the check of the level ([`Document::check`]), errors before warnings. The check runs
//! on request (button, F7, menu) and before every test play; a click on a finding selects its object and moves the
//! camera there, or opens its player slot in the level panel. The list belongs to the state it was made for: after a
//! change it is marked as outdated until the next check.
//!
//! The findings stand in groups ([`Document::group_findings`]): one per kind, open at first, and under it one per
//! object type, closed at first. What the user opens or closes stays so over later checks while the editor runs
//! (egui keeps it under the kind, or kind and type, not under the place in the list).

use opennml_document::{Document, Finding, FindingKind, KindGroup, Severity, TypeGroup};

use crate::editor::{Action, Editor};
use crate::texts::Texts;

/// Text IDs of the panel (99 530-99 549; the texts of the findings themselves follow from 99 550 on, the names of
/// their kinds from 99 570 on, their IDs come from the document: `FindingKind::text_id`, `FindingKind::name_id`).
pub mod ids {
    pub const CHECK: i32 = 99_530;
    /// `%s`: errors, `%s`: warnings.
    pub const COUNTS: i32 = 99_531;
    pub const NO_FINDINGS: i32 = 99_532;
    pub const ERROR: i32 = 99_533;
    pub const WARNING: i32 = 99_534;
    /// Cause of a blocked test play: `%s` number of errors, `%s` their texts.
    pub const BLOCKED: i32 = 99_535;
    pub const HINT: i32 = 99_536;
    pub const CHECK_LEVEL: i32 = 99_537;
    pub const OUTDATED: i32 = 99_538;
}

/// State of the panel between passes.
#[derive(Debug, Default)]
pub struct CheckPanel {
    /// The panel is shown.
    pub shown: bool,
    /// The findings of the last check and the revision of the document they belong to.
    pub result: Option<(u64, Vec<Finding>)>,
    /// The findings of [`CheckPanel::result`] in groups, made with them (while their objects exist).
    pub groups: Vec<KindGroup>,
}

impl CheckPanel {
    /// The findings of the last check if they belong to the state of `doc`.
    pub fn current(&self, doc: &Document) -> Option<&[Finding]> {
        self.result
            .as_ref()
            .filter(|(revision, _)| *revision == doc.revision())
            .map(|(_, findings)| findings.as_slice())
    }
}

impl Editor {
    /// Checks the open level and shows the findings in the panel.
    pub fn run_check(&mut self) {
        let Some(doc) = &self.doc else {
            return;
        };
        let findings = doc.check(&self.vfs);
        log::info!(
            "Check of {}: {} errors, {} warnings",
            doc.base_name(),
            count(&findings, Severity::Error),
            count(&findings, Severity::Warning)
        );
        self.check.groups = doc.group_findings(&findings);
        self.check.result = Some((doc.revision(), findings));
        self.check.shown = true;
    }

    /// Shows what `finding` is about: its object selected and in the middle of the view, or its player slot opened in
    /// the level panel (and its start position in the middle of the view, if it has one).
    pub fn show_finding(&mut self, finding: &Finding) -> Vec<Action> {
        let Some(level) = &self.level else {
            return Vec::new();
        };
        if let Some(object) = finding.object.and_then(|id| level.object(id)) {
            self.selection = std::iter::once(object.id).collect();
            let [x, _, z] = object.position;
            return vec![Action::LookAt([x, z])];
        }
        let Some(slot) = finding.slot else {
            return Vec::new();
        };
        self.players.reveal = Some(slot);
        level
            .players
            .infos()
            .find(|p| p.slot == slot)
            .and_then(|p| p.start_position)
            .map_or_else(Vec::new, |[x, _, z]| vec![Action::LookAt([x, z])])
    }

    /// Cause of a test play the check blocks: the number of errors and their texts.
    pub fn blocked_cause(&self, errors: &[Finding]) -> String {
        let messages: Vec<String> = errors
            .iter()
            .map(|f| f.message(self.texts.version))
            .collect();
        self.texts.fill(
            ids::BLOCKED,
            &[&errors.len().to_string(), &messages.join(" ")],
        )
    }
}

fn count(findings: &[Finding], severity: Severity) -> usize {
    findings.iter().filter(|f| f.severity == severity).count()
}

/// The panel at the bottom of the window, above the status line (if shown and a level is open).
pub fn panel(editor: &mut Editor, ui: &mut egui::Ui) -> Vec<Action> {
    let Some(doc) = &editor.doc else {
        return Vec::new();
    };
    if !editor.check.shown {
        return Vec::new();
    }
    let t = editor.texts;
    let outdated = editor
        .check
        .result
        .as_ref()
        .is_some_and(|_| editor.check.current(doc).is_none());
    let findings = editor
        .check
        .result
        .as_ref()
        .map_or(&[][..], |(_, findings)| findings.as_slice());
    let groups = &editor.check.groups;
    let checked = editor.check.result.is_some();
    let mut check = false;
    let mut close = false;
    let mut chosen = None;
    // About a third of the window high at first.
    let height = ui.ctx().content_rect().height() / 3.0;
    egui::Panel::bottom("check")
        .resizable(true)
        .default_size(height)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading(t.get(ids::CHECK));
                check = ui
                    .add(egui::Button::new(t.get(ids::CHECK_LEVEL)).shortcut_text("F7"))
                    .clicked();
                if checked {
                    let errors = count(findings, Severity::Error);
                    let warnings = count(findings, Severity::Warning);
                    if findings.is_empty() {
                        ui.label(t.get(ids::NO_FINDINGS));
                    } else {
                        let text =
                            t.fill(ids::COUNTS, &[&errors.to_string(), &warnings.to_string()]);
                        let color = if errors > 0 {
                            ui.visuals().error_fg_color
                        } else {
                            ui.visuals().warn_fg_color
                        };
                        ui.colored_label(color, text);
                    }
                }
                if outdated {
                    ui.colored_label(ui.visuals().warn_fg_color, t.get(ids::OUTDATED));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = ui.small_button("x").clicked();
                });
            });
            ui.small(t.get(ids::HINT));
            ui.separator();
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for group in groups {
                        kind_group(ui, t, findings, group, &mut chosen);
                    }
                });
        });
    let chosen = chosen.and_then(|index| findings.get(index)).cloned();
    if close {
        editor.check.shown = false;
    }
    if check {
        editor.run_check();
    }
    match chosen {
        Some(finding) => editor.show_finding(&finding),
        None => Vec::new(),
    }
}

/// The group of one kind: its name and number of findings as the head, open at first; under it the findings
/// without object type, then one group per object type.
fn kind_group(
    ui: &mut egui::Ui,
    t: Texts,
    findings: &[Finding],
    group: &KindGroup,
    chosen: &mut Option<usize>,
) {
    let head = format!("{} ({})", t.get(group.kind.name_id()), group.count());
    let color = severity_color(ui, group.kind.severity());
    egui::CollapsingHeader::new(egui::RichText::new(head).color(color))
        .id_salt(("check_kind", group.kind))
        .default_open(true)
        .show(ui, |ui| {
            rows(ui, t, findings, &group.findings, chosen);
            for of_type in &group.types {
                type_group(ui, t, findings, group.kind, of_type, chosen);
            }
        });
}

/// The group of one object type under its kind: type name and number of findings as the head, closed at first.
fn type_group(
    ui: &mut egui::Ui,
    t: Texts,
    findings: &[Finding],
    kind: FindingKind,
    group: &TypeGroup,
    chosen: &mut Option<usize>,
) {
    let head = format!("{} ({})", group.name, group.findings.len());
    egui::CollapsingHeader::new(head)
        .id_salt(("check_type", kind, group.guid))
        .default_open(false)
        .show(ui, |ui| rows(ui, t, findings, &group.findings, chosen));
}

/// One row per finding of `indices`: its severity and its full text; a click on the text chooses it.
fn rows(
    ui: &mut egui::Ui,
    t: Texts,
    findings: &[Finding],
    indices: &[usize],
    chosen: &mut Option<usize>,
) {
    for &index in indices {
        let finding = &findings[index];
        ui.horizontal(|ui| {
            let label = match finding.severity {
                Severity::Error => ids::ERROR,
                Severity::Warning => ids::WARNING,
            };
            ui.colored_label(severity_color(ui, finding.severity), t.get(label));
            let row = ui.selectable_label(false, finding.message(t.version));
            if row.clicked() {
                *chosen = Some(index);
            }
        });
    }
}

fn severity_color(ui: &egui::Ui, severity: Severity) -> egui::Color32 {
    match severity {
        Severity::Error => ui.visuals().error_fg_color,
        Severity::Warning => ui.visuals().warn_fg_color,
    }
}

#[cfg(test)]
mod tests {
    use opennml_document::{FindingKind, Origin};
    use opennml_rda::GameVersion;
    use opennml_ui::own_texts;

    use super::ids;
    use crate::testkit::pass;

    /// Width of the right bar after `passes` passes of the surface of `editor` in `ctx`.
    fn right_bar_width(
        ctx: &egui::Context,
        editor: &mut crate::editor::Editor,
        passes: usize,
    ) -> f32 {
        for _ in 0..passes {
            pass(ctx, editor, Vec::new());
        }
        egui::PanelState::load(ctx, egui::Id::new(crate::editor::RIGHT_BAR))
            .expect("the right bar was shown")
            .size()
            .x
    }

    /// A click on a finding selects its object and moves the camera there; the right bar keeps its width (on kamp0-1
    /// a tree under the water level, whose details show its yields as properties: rows wider than the bar in
    /// German).
    #[test]
    fn a_click_on_a_finding_keeps_the_width_of_the_right_bar() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = crate::testkit::editor(dir.path()) else {
            return;
        };
        editor.texts.version = GameVersion::German;
        let level = "data/levels/tutorial0-1/kamp0-1.lvl";
        editor.open(&Origin::Original(level.into())).unwrap();
        let ctx = egui::Context::default();
        editor.run_check();
        let before = right_bar_width(&ctx, &mut editor, 3);

        let findings = editor.check.result.as_ref().unwrap().1.clone();
        let finding = findings
            .iter()
            .find(|f| f.kind == FindingKind::ObjectUnderWater)
            .unwrap();
        let actions = editor.show_finding(finding);
        assert!(matches!(actions[..], [crate::editor::Action::LookAt(_)]));
        assert_eq!(editor.selection.len(), 1);

        assert_eq!(right_bar_width(&ctx, &mut editor, 3), before);
    }

    #[test]
    fn every_text_of_the_panel_exists_in_both_languages() {
        for version in [GameVersion::German, GameVersion::English] {
            let kinds = FindingKind::ALL.iter().map(|kind| kind.name_id());
            for id in (ids::CHECK..=ids::OUTDATED).chain(kinds) {
                assert!(own_texts::text(id, version).is_some(), "{id} {version:?}");
            }
        }
    }
}
