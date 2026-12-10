//! The editor mode terrain: the switch between the editor modes at the start of the toolbar, the tools and the
//! brush in the left panel, and the brush stroke dragged on the map.
//!
//! Pressing on the map starts a stroke, dragging adds points, releasing executes exactly one
//! [`Command::BrushStroke`]; Escape or a right-click while dragging discards it, and the document stays unchanged.
//! While dragging, the map view shows the stroke ([`Action::PreviewStroke`]) computed by the same
//! [`HeightStroke`] the document runs for the command, so the result after releasing equals the preview.
//!
//! The state lives in the [`Editor`] without egui (mode, [`TerrainTools`], the running [`Stroke`]); the map view only
//! turns mouse positions into ground points and shows the previews.

use opennml_control::EditorMode;
use opennml_document::Command;
use opennml_document::brush::{Brush, BrushTool, HeightStroke, MAX_RADIUS};
use serde::Serialize;

use crate::editor::{Action, Editor};
use crate::texts::{self, Texts};

/// Own texts of the editor mode terrain: 99 853-99 869 (after the brush stroke texts of the document commands).
pub mod ids {
    pub const OBJECTS: i32 = 99_853;
    pub const TERRAIN: i32 = 99_854;
    pub const SCENARIO: i32 = 99_855;
    pub const SCENARIO_LOCKED: i32 = 99_856;
    pub const RAISE_LOWER: i32 = 99_857;
    pub const SMOOTH: i32 = 99_858;
    pub const FLATTEN: i32 = 99_859;
    pub const RAISE_LOWER_HINT: i32 = 99_860;
    pub const SMOOTH_HINT: i32 = 99_861;
    pub const FLATTEN_HINT: i32 = 99_862;
    pub const BRUSH: i32 = 99_863;
    pub const RADIUS: i32 = 99_864;
    pub const STRENGTH: i32 = 99_865;
    pub const FALLOFF: i32 = 99_866;
    pub const BRUSH_KEYS: i32 = 99_867;
}

/// Error of switching to the editor mode scenario (control channel; the switch of the toolbar shows it locked).
pub const SCENARIO_LOCKED: &str =
    "the editor mode scenario is locked: it comes later (allowed: objects, terrain)";

/// Smallest radius the panel and the keys set (tiles).
pub const MIN_RADIUS: f32 = 0.5;
/// Smallest strength the panel and the keys set.
pub const MIN_STRENGTH: f32 = 0.05;
/// Change of the radius per key press (tiles).
pub const RADIUS_STEP: f32 = 1.0;
/// Change of the strength per key press.
pub const STRENGTH_STEP: f32 = 0.1;

/// A tool of the editor mode terrain. Serialized in snake case for the editor `state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TerrainTool {
    /// Raises the heights under the brush, lowers them with Shift held ([`BrushTool::Raise`], [`BrushTool::Lower`]).
    #[default]
    RaiseLower,
    /// [`BrushTool::Smooth`].
    Smooth,
    /// [`BrushTool::Flatten`] to the height under the first point of the stroke.
    Flatten,
}

impl TerrainTool {
    /// The tools in the order of the panel.
    pub const ALL: [TerrainTool; 3] = [Self::RaiseLower, Self::Smooth, Self::Flatten];

    fn name(self) -> i32 {
        match self {
            Self::RaiseLower => ids::RAISE_LOWER,
            Self::Smooth => ids::SMOOTH,
            Self::Flatten => ids::FLATTEN,
        }
    }

    fn hint(self) -> i32 {
        match self {
            Self::RaiseLower => ids::RAISE_LOWER_HINT,
            Self::Smooth => ids::SMOOTH_HINT,
            Self::Flatten => ids::FLATTEN_HINT,
        }
    }
}

/// The chosen tool and brush of the editor mode terrain; they stay when the mode or the level changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerrainTools {
    pub tool: TerrainTool,
    pub brush: Brush,
}

impl Default for TerrainTools {
    fn default() -> Self {
        Self {
            tool: TerrainTool::default(),
            brush: Brush {
                radius: 4.0,
                strength: 0.5,
                falloff: 0.5,
            },
        }
    }
}

/// The brush stroke being dragged: what the command at the release will be, and the stroke on the heights the
/// preview shows.
#[derive(Debug, Clone)]
pub struct Stroke {
    tool: BrushTool,
    brush: Brush,
    heights: HeightStroke,
    /// Points of the stroke in world coordinates `[x, z]`, without repeats.
    points: Vec<[f32; 2]>,
}

impl Stroke {
    /// The brush tool of the stroke (Shift and the flatten height are decided at the press).
    pub fn tool(&self) -> BrushTool {
        self.tool
    }

    pub fn points(&self) -> &[[f32; 2]] {
        &self.points
    }
}

/// What the map view shows of a stroke being dragged, or of a discarded one to show the document again; the
/// document stays.
#[derive(Debug, Clone, PartialEq)]
pub enum StrokePreview {
    /// Heights of grid points `(x, z, height)` (apply with `Terrain::set_heights`); the objects on the terrain follow
    /// (`Document::objects_following`).
    Heights(Vec<(usize, usize, f32)>),
}

impl Editor {
    /// Switches the editor mode: ends placing, setting a start position and a running stroke (the actions show the
    /// terrain of the document again). The selection stays. [`SCENARIO_LOCKED`] for the scenario.
    pub fn set_mode(&mut self, mode: EditorMode) -> Result<Vec<Action>, String> {
        if mode == EditorMode::Scenario {
            return Err(SCENARIO_LOCKED.into());
        }
        let actions = self.cancel_stroke();
        self.cancel_placing();
        self.players.placing_start = None;
        self.mode = mode;
        Ok(actions)
    }

    /// Changes the radius of the brush by `steps` x [`RADIUS_STEP`] within [`MIN_RADIUS`] and the largest radius.
    pub fn change_radius(&mut self, steps: i32) {
        let brush = &mut self.terrain_tools.brush;
        brush.radius = (brush.radius + steps as f32 * RADIUS_STEP).clamp(MIN_RADIUS, MAX_RADIUS);
    }

    /// Changes the strength of the brush by `steps` x [`STRENGTH_STEP`] within [`MIN_STRENGTH`] and 1.
    pub fn change_strength(&mut self, steps: i32) {
        let brush = &mut self.terrain_tools.brush;
        let strength = brush.strength + steps as f32 * STRENGTH_STEP;
        brush.strength = ((strength * 100.0).round() / 100.0).clamp(MIN_STRENGTH, 1.0);
    }

    /// Pressing on the ground point `at` (world `[x, z]`) in the editor mode terrain starts a stroke with the chosen
    /// tool and brush: raising becomes lowering with `lower` (Shift held), flattening takes the height of the terrain
    /// at `at`. The first point stamps at once. A stroke still running is discarded first.
    pub fn press_stroke(&mut self, at: [f32; 2], lower: bool) -> Vec<Action> {
        if self.mode != EditorMode::Terrain {
            return Vec::new();
        }
        let mut actions = self.cancel_stroke();
        let Some(doc) = &self.doc else {
            return actions;
        };
        let terrain = doc.terrain();
        let TerrainTools { tool, brush } = self.terrain_tools;
        let tool = match tool {
            TerrainTool::RaiseLower if lower => BrushTool::Lower,
            TerrainTool::RaiseLower => BrushTool::Raise,
            TerrainTool::Smooth => BrushTool::Smooth,
            TerrainTool::Flatten => BrushTool::Flatten {
                height: terrain.height_at(at[0], at[1]),
            },
        };
        match HeightStroke::new(tool, brush, terrain) {
            Ok(heights) => {
                self.stroke = Some(Stroke {
                    tool,
                    brush,
                    heights,
                    points: Vec::new(),
                });
                actions.extend(self.drag_stroke(at));
            }
            Err(error) => self.refused(&error),
        }
        actions
    }

    /// Adds the ground point `at` to the running stroke: the preview of the stamps it adds. A point the stroke cannot
    /// take (too many stamps) is left out; the status line tells why.
    pub fn drag_stroke(&mut self, at: [f32; 2]) -> Vec<Action> {
        let Some(stroke) = &mut self.stroke else {
            return Vec::new();
        };
        if stroke.points.last() == Some(&at) {
            return Vec::new();
        }
        match stroke.heights.push(at) {
            Ok(heights) => {
                stroke.points.push(at);
                if heights.is_empty() {
                    Vec::new()
                } else {
                    vec![Action::PreviewStroke(StrokePreview::Heights(heights))]
                }
            }
            Err(error) => {
                self.refused(&error);
                Vec::new()
            }
        }
    }

    /// Releasing ends the running stroke with exactly one [`Command::BrushStroke`] of its points; a stroke that
    /// changes no height gives no command. If the document refuses the command, the map shows the document again.
    pub fn release_stroke(&mut self) -> Vec<Action> {
        let (Some(stroke), Some(doc)) = (self.stroke.take(), &self.doc) else {
            return Vec::new();
        };
        let terrain = doc.terrain();
        let changes = stroke
            .heights
            .heights()
            .into_iter()
            .any(|(x, z, h)| terrain.vertex(x, z).position.y.to_bits() != h.to_bits());
        if !changes {
            return Vec::new();
        }
        let restore = self.restore(&stroke);
        let actions = self.execute(Command::BrushStroke {
            tool: stroke.tool,
            brush: stroke.brush,
            points: stroke.points,
        });
        if actions.is_empty() {
            return restore;
        }
        actions
    }

    /// Discards the running stroke without a command (Escape, right-click, switching the mode, a change of the
    /// document): the map shows the heights of the document again.
    pub fn cancel_stroke(&mut self) -> Vec<Action> {
        match self.stroke.take() {
            Some(stroke) => self.restore(&stroke),
            None => Vec::new(),
        }
    }

    /// The preview that shows the document's heights again where `stroke` changed the view.
    fn restore(&self, stroke: &Stroke) -> Vec<Action> {
        let Some(doc) = &self.doc else {
            return Vec::new();
        };
        let terrain = doc.terrain();
        let heights: Vec<(usize, usize, f32)> = stroke
            .heights
            .heights()
            .into_iter()
            .map(|(x, z, _)| (x, z, terrain.vertex(x, z).position.y))
            .collect();
        if heights.is_empty() {
            return Vec::new();
        }
        vec![Action::PreviewStroke(StrokePreview::Heights(heights))]
    }

    fn refused(&mut self, error: &opennml_document::CommandError) {
        let cause = self.texts.command_error(error);
        self.status = Some(self.texts.fill(texts::NOT_CHANGED, &[&cause]));
    }

    /// Keys of the editor mode terrain while no text field has the focus: `-` and `+` change the radius, `,` and `.`
    /// the strength of the brush.
    pub(crate) fn terrain_shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers};
        if self.mode != EditorMode::Terrain || self.doc.is_none() || ctx.text_edit_focused() {
            return;
        }
        let (smaller, larger, weaker, stronger) = ctx.input_mut(|i| {
            let mut key = |key| i.consume_key(Modifiers::NONE, key);
            (
                key(Key::Minus),
                key(Key::Plus) | key(Key::Equals),
                key(Key::Comma),
                key(Key::Period),
            )
        });
        self.change_radius(i32::from(larger) - i32::from(smaller));
        self.change_strength(i32::from(stronger) - i32::from(weaker));
    }

    /// The switch of the editor mode at the start of the toolbar: objects and terrain, the scenario shown locked.
    pub(crate) fn mode_switch(&mut self, ui: &mut egui::Ui) -> Vec<Action> {
        let t = self.texts;
        let mut actions = Vec::new();
        let has_doc = self.doc.is_some();
        for (mode, id) in [
            (EditorMode::Objects, ids::OBJECTS),
            (EditorMode::Terrain, ids::TERRAIN),
        ] {
            let button = egui::Button::selectable(self.mode == mode, t.get(id));
            if ui.add_enabled(has_doc, button).clicked() && self.mode != mode {
                actions.extend(self.set_mode(mode).unwrap_or_default());
            }
        }
        let scenario = egui::Button::selectable(false, t.get(ids::SCENARIO));
        ui.add_enabled(false, scenario)
            .on_disabled_hover_text(t.get(ids::SCENARIO_LOCKED));
        actions
    }
}

/// The part of the left panel in the editor mode terrain: the tools and the brush.
pub(crate) fn section(ui: &mut egui::Ui, t: Texts, tools: &mut TerrainTools) {
    ui.heading(t.get(ids::TERRAIN));
    ui.horizontal_wrapped(|ui| {
        for tool in TerrainTool::ALL {
            let button = egui::Button::selectable(tools.tool == tool, t.get(tool.name()));
            if ui.add(button).on_hover_text(t.get(tool.hint())).clicked() {
                tools.tool = tool;
            }
        }
    });
    ui.add_space(4.0);
    ui.strong(t.get(ids::BRUSH));
    let brush = &mut tools.brush;
    egui::Grid::new("brush").num_columns(2).show(ui, |ui| {
        ui.label(t.get(ids::RADIUS));
        ui.add(egui::Slider::new(&mut brush.radius, MIN_RADIUS..=MAX_RADIUS).logarithmic(true));
        ui.end_row();
        ui.label(t.get(ids::STRENGTH));
        ui.add(egui::Slider::new(&mut brush.strength, MIN_STRENGTH..=1.0));
        ui.end_row();
        ui.label(t.get(ids::FALLOFF));
        ui.add(egui::Slider::new(&mut brush.falloff, 0.0..=1.0));
        ui.end_row();
    });
    ui.small(t.get(ids::BRUSH_KEYS));
}

#[cfg(test)]
mod tests {
    use opennml_control::EditorMode;
    use opennml_document::brush::BrushTool;
    use opennml_document::{Command, EntryKind};
    use opennml_rda::GameVersion;
    use opennml_ui::own_texts;
    use opennml_world::terrain::Terrain;

    use super::{StrokePreview, TerrainTool, ids};
    use crate::editor::{Action, Editor};
    use crate::testkit::{key, pass, river};

    /// The terrain `preview` after the previews among `actions`, as the map view shows it.
    fn show(preview: &mut Terrain, actions: &[Action]) {
        for action in actions {
            if let Action::PreviewStroke(StrokePreview::Heights(heights)) = action {
                preview.set_heights(heights.iter().copied());
            }
        }
    }

    /// Ground point `[x, z]` in the middle of the level, shifted by `dx` tiles.
    fn middle(editor: &Editor, dx: f32) -> [f32; 2] {
        let terrain = editor.doc.as_ref().unwrap().terrain();
        let p = &terrain.params;
        [p.width() / 2.0 + dx * p.size_x, p.depth() / 2.0]
    }

    fn terrain_mode(editor: &mut Editor) {
        assert_eq!(editor.set_mode(EditorMode::Terrain), Ok(Vec::new()));
    }

    /// Switching the editor mode ends placing and setting a start position; in the editor mode terrain clicks select
    /// no objects and placing does not start. The scenario is locked.
    #[test]
    fn switching_the_editor_mode_ends_placing_and_the_scenario_is_locked() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        assert_eq!(editor.mode, EditorMode::Objects);
        let doc = editor.doc.as_ref().unwrap();
        let guid = doc
            .palette()
            .entries()
            .iter()
            .find(|e| e.kind == EntryKind::Object)
            .unwrap()
            .guid;
        let object = doc.objects()[0].id;
        assert!(editor.choose_type(guid));
        terrain_mode(&mut editor);
        assert_eq!(editor.placing, None);
        assert!(!editor.choose_type(guid), "no placing in the terrain mode");
        editor.click(Some(object), false);
        assert!(editor.selection.is_empty(), "clicks hit no objects");

        assert_eq!(editor.set_mode(EditorMode::Objects), Ok(Vec::new()));
        editor.players.placing_start = Some(0);
        terrain_mode(&mut editor);
        assert_eq!(editor.players.placing_start, None);
        assert!(editor.set_mode(EditorMode::Scenario).is_err());
        assert_eq!(editor.mode, EditorMode::Terrain);

        // Back in the editor mode objects a click selects; the selection stays over a switch.
        editor.set_mode(EditorMode::Objects).unwrap();
        editor.click(Some(object), false);
        terrain_mode(&mut editor);
        assert_eq!(editor.selection.len(), 1);
    }

    /// Press, drag and release give exactly one brush stroke command; what the map view showed while dragging is
    /// the terrain of the document afterwards, and one undo takes the whole stroke back.
    #[test]
    fn pressing_dragging_and_releasing_gives_one_brush_stroke_equal_to_the_preview() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let before = editor.doc.as_ref().unwrap().terrain().clone();
        let mut preview = before.clone();
        // Outside the editor mode terrain a press starts nothing.
        assert!(editor.press_stroke(middle(&editor, 0.0), false).is_empty());
        assert!(editor.stroke.is_none());
        terrain_mode(&mut editor);

        let actions = editor.press_stroke(middle(&editor, 0.0), false);
        assert!(!actions.is_empty(), "the first point stamps at once");
        show(&mut preview, &actions);
        for dx in [0.5, 1.0, 1.0, 2.5, 4.0] {
            let actions = editor.drag_stroke(middle(&editor, dx));
            assert!(
                actions
                    .iter()
                    .all(|a| matches!(a, Action::PreviewStroke(_))),
                "{actions:?}"
            );
            show(&mut preview, &actions);
        }
        let doc = editor.doc.as_ref().unwrap();
        assert!(!doc.is_modified(), "the document stays while dragging");
        assert_eq!(doc.terrain().vertices, before.vertices);
        assert_ne!(preview.vertices, before.vertices);

        let actions = editor.release_stroke();
        assert!(
            matches!(
                actions[..],
                [Action::TerrainChanged(_), Action::ObjectsChanged]
            ),
            "{actions:?}"
        );
        assert!(editor.stroke.is_none());
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(doc.terrain().vertices, preview.vertices);
        match doc.next_undo() {
            Some(Command::BrushStroke {
                tool,
                brush,
                points,
            }) => {
                assert_eq!(*tool, BrushTool::Raise);
                assert_eq!(*brush, editor.terrain_tools.brush);
                // The repeated point is left out.
                assert_eq!(points.len(), 5);
            }
            other => panic!("{other:?}"),
        }
        editor.undo();
        let doc = editor.doc.as_ref().unwrap();
        assert!(!doc.is_modified(), "one step");
        assert_eq!(doc.terrain().vertices, before.vertices);
        assert!(editor.release_stroke().is_empty(), "no stroke running");
    }

    /// A way to end a stroke being dragged, with the actions for the map view.
    type End<'a> = dyn Fn(&mut Editor) -> Vec<Action> + 'a;

    /// Escape or a right-click while dragging discard the stroke: no command, the document unchanged, and the map
    /// view shows its heights again. So does a switch of the editor mode.
    #[test]
    fn escape_or_a_right_click_discard_the_stroke() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let before = editor.doc.as_ref().unwrap().terrain().clone();
        terrain_mode(&mut editor);
        let ctx = egui::Context::default();
        let escape = |editor: &mut Editor| {
            pass(
                &ctx,
                editor,
                vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
            )
        };
        let right_click = |editor: &mut Editor| editor.right_click_on_map();
        let switch = |editor: &mut Editor| {
            let actions = editor.set_mode(EditorMode::Objects).unwrap();
            editor.set_mode(EditorMode::Terrain).unwrap();
            actions
        };
        let ends: [&End<'_>; 3] = [&escape, &right_click, &switch];
        for end in ends {
            let mut preview = before.clone();
            show(
                &mut preview,
                &editor.press_stroke(middle(&editor, 0.0), true),
            );
            show(&mut preview, &editor.drag_stroke(middle(&editor, 3.0)));
            assert_ne!(preview.vertices, before.vertices);
            show(&mut preview, &end(&mut editor));
            assert!(editor.stroke.is_none());
            assert_eq!(
                preview.vertices, before.vertices,
                "the view shows the document"
            );
            assert!(editor.release_stroke().is_empty());
            let doc = editor.doc.as_ref().unwrap();
            assert!(!doc.is_modified());
            assert_eq!(doc.next_undo(), None);
        }
    }

    /// Shift held at the press turns raising into lowering; flattening takes the height under the first point.
    #[test]
    fn shift_lowers_and_flattening_takes_the_height_under_the_first_point() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        terrain_mode(&mut editor);
        let at = middle(&editor, 0.0);
        let ground = |editor: &Editor| {
            editor
                .doc
                .as_ref()
                .unwrap()
                .terrain()
                .height_at(at[0], at[1])
        };
        let height = ground(&editor);

        editor.press_stroke(at, true);
        assert_eq!(editor.stroke.as_ref().unwrap().tool(), BrushTool::Lower);
        editor.release_stroke();
        assert!(ground(&editor) < height, "lowered");
        editor.undo();

        editor.press_stroke(at, false);
        assert_eq!(editor.stroke.as_ref().unwrap().tool(), BrushTool::Raise);
        editor.cancel_stroke();

        editor.terrain_tools.tool = TerrainTool::Flatten;
        let first = middle(&editor, 2.0);
        let target = editor
            .doc
            .as_ref()
            .unwrap()
            .terrain()
            .height_at(first[0], first[1]);
        editor.press_stroke(first, true);
        assert_eq!(
            editor.stroke.as_ref().unwrap().tool(),
            BrushTool::Flatten { height: target }
        );
        editor.drag_stroke(at);
        editor.release_stroke();
        let doc = editor.doc.as_ref().unwrap();
        assert!(matches!(
            doc.next_undo(),
            Some(Command::BrushStroke {
                tool: BrushTool::Flatten { .. },
                ..
            })
        ));
        assert_eq!(
            ground(&editor),
            target,
            "the end point is flat at the target"
        );

        editor.terrain_tools.tool = TerrainTool::Smooth;
        editor.press_stroke(at, true);
        assert_eq!(editor.stroke.as_ref().unwrap().tool(), BrushTool::Smooth);
    }

    /// `-` and `+` change the radius, `,` and `.` the strength of the brush, within their ranges; only in the editor
    /// mode terrain.
    #[test]
    fn keys_change_radius_and_strength() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let ctx = egui::Context::default();
        let press = |editor: &mut Editor, k: egui::Key| {
            pass(&ctx, editor, vec![key(k, egui::Modifiers::NONE)]);
        };
        let start = editor.terrain_tools.brush;
        press(&mut editor, egui::Key::Plus);
        assert_eq!(
            editor.terrain_tools.brush, start,
            "not in the editor mode objects"
        );
        terrain_mode(&mut editor);
        press(&mut editor, egui::Key::Plus);
        press(&mut editor, egui::Key::Equals);
        assert_eq!(editor.terrain_tools.brush.radius, start.radius + 2.0);
        press(&mut editor, egui::Key::Minus);
        assert_eq!(editor.terrain_tools.brush.radius, start.radius + 1.0);
        press(&mut editor, egui::Key::Period);
        assert_eq!(editor.terrain_tools.brush.strength, 0.6);
        press(&mut editor, egui::Key::Comma);
        press(&mut editor, egui::Key::Comma);
        assert_eq!(editor.terrain_tools.brush.strength, 0.4);
        assert_eq!(editor.terrain_tools.brush.falloff, start.falloff);

        editor.change_radius(-100);
        assert_eq!(editor.terrain_tools.brush.radius, super::MIN_RADIUS);
        editor.change_radius(100);
        assert_eq!(
            editor.terrain_tools.brush.radius,
            opennml_document::brush::MAX_RADIUS
        );
        editor.change_strength(-100);
        assert_eq!(editor.terrain_tools.brush.strength, super::MIN_STRENGTH);
        editor.change_strength(100);
        assert_eq!(editor.terrain_tools.brush.strength, 1.0);
    }

    /// An undo (or any change of the document) while a stroke is dragged ends the stroke without a command and
    /// shows the document's heights.
    #[test]
    fn a_change_of_the_document_ends_a_running_stroke() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let before = editor.doc.as_ref().unwrap().terrain().clone();
        editor.execute(Command::SetHeightRect {
            rect: [0, 0, 1, 1],
            height: 5.0,
        });
        terrain_mode(&mut editor);
        let mut preview = editor.doc.as_ref().unwrap().terrain().clone();
        show(
            &mut preview,
            &editor.press_stroke(middle(&editor, 0.0), false),
        );
        let actions = editor.undo();
        show(&mut preview, &actions);
        assert!(editor.stroke.is_none());
        assert!(
            matches!(actions[0], Action::PreviewStroke(_)),
            "{actions:?}"
        );
        // The map takes the undone rect from the document as well.
        let doc = editor.doc.as_ref().unwrap();
        for (x, z) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            preview.set_heights([(x, z, doc.terrain().vertex(x, z).position.y)]);
        }
        assert_eq!(preview.vertices, before.vertices);
        assert!(editor.release_stroke().is_empty());
    }

    /// The control channel switches the editor mode; `state` names mode, tool, brush, the running stroke and the size
    /// of the level.
    #[test]
    fn an_agent_switches_the_editor_mode_and_reads_tool_brush_and_level_size() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let run = |editor: &mut Editor, line: serde_json::Value| {
            let request: opennml_control::Request = serde_json::from_value(line).unwrap();
            request.command.validate()?;
            crate::control::execute(editor, request.command)
        };
        let state = run(&mut editor, serde_json::json!({"id": 1, "cmd": "state"}))
            .unwrap()
            .value;
        assert_eq!(state["mode"], "objects");
        assert_eq!(state["tool"], "raise_lower");
        assert_eq!(
            state["brush"],
            serde_json::json!({"radius": 4.0, "strength": 0.5, "falloff": 0.5})
        );
        assert_eq!(state["stroke"], serde_json::Value::Null);
        let terrain = editor.doc.as_ref().unwrap().terrain();
        let (tiles_x, tiles_z) = (terrain.dim_x(), terrain.dim_z());
        let world = [terrain.params.width(), terrain.params.depth()];
        assert_eq!(
            state["level_size"],
            serde_json::json!({"tiles": [tiles_x, tiles_z], "world": world})
        );

        let reply = run(
            &mut editor,
            serde_json::json!({"id": 2, "cmd": "editor_mode", "mode": "terrain"}),
        )
        .unwrap();
        assert_eq!(reply.value["mode"], "terrain");
        assert_eq!(editor.mode, EditorMode::Terrain);
        editor.terrain_tools.tool = TerrainTool::Flatten;
        editor.press_stroke(middle(&editor, 0.0), false);
        let state = run(&mut editor, serde_json::json!({"id": 3, "cmd": "state"}))
            .unwrap()
            .value;
        assert_eq!(state["tool"], "flatten");
        assert_eq!(state["stroke"]["tool"]["kind"], "flatten");
        assert_eq!(state["stroke"]["points"], 1);

        // Switching ends the stroke; the host gets the preview that shows the document again.
        let reply = run(
            &mut editor,
            serde_json::json!({"id": 4, "cmd": "editor_mode", "mode": "objects"}),
        )
        .unwrap();
        assert!(matches!(reply.actions[..], [Action::PreviewStroke(_)]));
        assert_eq!(reply.value["stroke"], serde_json::Value::Null);
        let locked = run(
            &mut editor,
            serde_json::json!({"id": 5, "cmd": "editor_mode", "mode": "scenario"}),
        )
        .unwrap_err();
        assert!(locked.contains("locked"), "{locked}");
    }

    /// Every text of the editor mode terrain exists in both languages.
    #[test]
    fn every_terrain_mode_text_exists_in_both_languages() {
        for version in [GameVersion::German, GameVersion::English] {
            for id in ids::OBJECTS..=ids::BRUSH_KEYS {
                assert!(own_texts::text(id, version).is_some(), "{id} {version:?}");
            }
        }
    }
}
