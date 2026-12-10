//! The editor mode terrain: the switch between the editor modes at the start of the toolbar, the tools and the
//! brush in the left panel, and the brush stroke dragged on the map.
//!
//! Pressing on the map starts a stroke, dragging adds points, releasing executes exactly one [`Command::BrushStroke`];
//! Escape or a right-click while dragging discards it, and the document stays unchanged. While dragging, the map view
//! shows the stroke ([`Action::PreviewStroke`]) computed by the same [`HeightStroke`] (or [`PaintStroke`] for the
//! texture and the tint brush) the document runs for the command, so the result after releasing equals the preview. A
//! tool that paints a value has a pipette: a press then takes the value under the pointer and switches back to the
//! brush ([`Editor::pick`]).
//!
//! The state lives in the [`Editor`] without egui (mode, [`TerrainTools`], the running [`Stroke`]); the map view only
//! turns mouse positions into ground points and shows the previews.

use opennml_control::EditorMode;
use opennml_document::brush::{
    Brush, BrushTool, HeightStroke, MAX_RADIUS, PaintCells, PaintStroke,
};
use opennml_document::{Command, CommandError};
use opennml_world::terrain::Terrain;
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
    /// [`BrushTool::Texture`] with the chosen ground texture ([`TerrainTools::texture`]); has a pipette.
    Texture,
    /// [`BrushTool::Tint`] with the chosen tint ([`TerrainTools::tint`]); has a pipette.
    Tint,
}

impl TerrainTool {
    /// The tools in the order of the panel.
    pub const ALL: [TerrainTool; 5] = [
        Self::RaiseLower,
        Self::Smooth,
        Self::Flatten,
        Self::Texture,
        Self::Tint,
    ];

    fn name(self) -> i32 {
        match self {
            Self::RaiseLower => ids::RAISE_LOWER,
            Self::Smooth => ids::SMOOTH,
            Self::Flatten => ids::FLATTEN,
            Self::Texture => crate::ground_texture::ids::TEXTURE,
            Self::Tint => crate::tint::ids::TINT,
        }
    }

    fn hint(self) -> i32 {
        match self {
            Self::RaiseLower => ids::RAISE_LOWER_HINT,
            Self::Smooth => ids::SMOOTH_HINT,
            Self::Flatten => ids::FLATTEN_HINT,
            Self::Texture => crate::ground_texture::ids::TEXTURE_HINT,
            Self::Tint => crate::tint::ids::TINT_HINT,
        }
    }

    /// Does the tool paint a value that a pipette can take from the terrain?
    pub fn has_pipette(self) -> bool {
        match self {
            Self::Texture | Self::Tint => true,
            Self::RaiseLower | Self::Smooth | Self::Flatten => false,
        }
    }
}

/// The chosen tool, brush and painted values of the editor mode terrain; they stay when the mode or the level
/// changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerrainTools {
    pub tool: TerrainTool,
    pub brush: Brush,
    /// The ground texture the texture brush paints (`TEX_GUID`); `None` until one is chosen in the palette or with
    /// the pipette.
    pub texture: Option<u32>,
    /// The tint the tint brush paints (`COLOR_GUID`); `None` = no tint, which removes tints (the start).
    pub tint: Option<u32>,
    /// A press on the map takes the value of the tool there ([`TerrainTool::has_pipette`]) instead of painting, then
    /// the brush is back.
    pub pipette: bool,
}

impl TerrainTools {
    /// Chooses `tool`; the pipette ends.
    pub fn choose(&mut self, tool: TerrainTool) {
        self.tool = tool;
        self.pipette = false;
    }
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
            texture: None,
            tint: None,
            pipette: false,
        }
    }
}

/// The brush stroke being dragged: what the command at the release will be, and the stroke the preview shows.
#[derive(Debug, Clone)]
pub struct Stroke {
    brush: Brush,
    kind: StrokeKind,
    /// Points of the stroke in world coordinates `[x, z]`, without repeats.
    points: Vec<[f32; 2]>,
}

/// What a stroke changes, with the value it paints: the heights of grid points, or a value painted on cells (tiles
/// of the ground textures, grid points of the tints).
#[derive(Debug, Clone)]
enum StrokeKind {
    Heights(HeightStroke),
    /// Tiles painted with a ground texture (`TEX_GUID`).
    Tiles(PaintStroke, u32),
    /// Grid points painted with a tint (`COLOR_GUID`, `None` = no tint) and the color it shows.
    Tints(PaintStroke, Option<u32>, Option<[u8; 3]>),
}

impl StrokeKind {
    /// Adds the ground point `at`: what the view shows of the stamps it adds.
    fn push(&mut self, at: [f32; 2]) -> Result<StrokePreview, CommandError> {
        Ok(match self {
            Self::Heights(heights) => StrokePreview::Heights(heights.push(at)?),
            Self::Tiles(tiles, guid) => StrokePreview::Tiles(
                tiles
                    .push(at)?
                    .into_iter()
                    .map(|(x, z)| (x, z, Some(*guid)))
                    .collect(),
            ),
            Self::Tints(points, _, rgb) => StrokePreview::Tints(
                points
                    .push(at)?
                    .into_iter()
                    .map(|(x, z)| (x, z, *rgb))
                    .collect(),
            ),
        })
    }

    /// The preview that shows the values of `terrain` (the document's) again where the stroke changed the view.
    fn restore(&self, terrain: &Terrain) -> StrokePreview {
        match self {
            Self::Heights(heights) => StrokePreview::Heights(
                heights
                    .heights()
                    .into_iter()
                    .map(|(x, z, _)| (x, z, terrain.vertex(x, z).position.y))
                    .collect(),
            ),
            Self::Tiles(tiles, _) => StrokePreview::Tiles(
                tiles
                    .hits()
                    .into_iter()
                    .map(|(x, z)| (x, z, terrain.tile(x, z)))
                    .collect(),
            ),
            Self::Tints(points, ..) => StrokePreview::Tints(
                points
                    .hits()
                    .into_iter()
                    .map(|(x, z)| (x, z, terrain.vertex(x, z).color))
                    .collect(),
            ),
        }
    }
}

impl Stroke {
    /// The brush tool of the stroke (Shift and the flatten height are decided at the press).
    pub fn tool(&self) -> BrushTool {
        match &self.kind {
            StrokeKind::Heights(heights) => heights.tool(),
            StrokeKind::Tiles(_, guid) => BrushTool::Texture { guid: *guid },
            StrokeKind::Tints(_, color, _) => BrushTool::Tint { color: *color },
        }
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
    /// Ground textures of tiles `(x, z, texture)` (apply with `Terrain::set_tiles`; `None`: a GUID the project file
    /// does not know).
    Tiles(Vec<(usize, usize, Option<u32>)>),
    /// Tints of grid points `(x, z, color)` as the terrain shows them (apply with `Terrain::set_tints`;
    /// `COLOR_DIFFUSE` as RGB, `None`: white).
    Tints(Vec<(usize, usize, Option<[u8; 3]>)>),
}

impl StrokePreview {
    fn is_empty(&self) -> bool {
        match self {
            Self::Heights(heights) => heights.is_empty(),
            Self::Tiles(tiles) => tiles.is_empty(),
            Self::Tints(tints) => tints.is_empty(),
        }
    }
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
    /// at `at`, the texture brush paints the chosen ground texture, the tint brush the chosen tint. The first point
    /// stamps at once. A stroke still running is discarded first. With the pipette the press takes the value under `at`
    /// instead ([`Editor::pick`]).
    pub fn press_stroke(&mut self, at: [f32; 2], lower: bool) -> Vec<Action> {
        if self.mode != EditorMode::Terrain {
            return Vec::new();
        }
        let mut actions = self.cancel_stroke();
        if self.terrain_tools.pipette {
            self.pick(at);
            return actions;
        }
        let Some(doc) = &self.doc else {
            return actions;
        };
        let terrain = doc.terrain();
        let TerrainTools {
            tool,
            brush,
            texture,
            tint,
            ..
        } = self.terrain_tools;
        let tool = match tool {
            TerrainTool::RaiseLower if lower => BrushTool::Lower,
            TerrainTool::RaiseLower => BrushTool::Raise,
            TerrainTool::Smooth => BrushTool::Smooth,
            TerrainTool::Flatten => BrushTool::Flatten {
                height: terrain.height_at(at[0], at[1]),
            },
            TerrainTool::Texture => match texture {
                Some(guid) => BrushTool::Texture { guid },
                None => {
                    self.status = Some(
                        self.texts
                            .get(crate::ground_texture::ids::NO_TEXTURE_CHOSEN),
                    );
                    return actions;
                }
            },
            TerrainTool::Tint => BrushTool::Tint { color: tint },
        };
        let kind = match tool {
            BrushTool::Texture { guid } => PaintStroke::new(PaintCells::Tiles, brush, terrain)
                .map(|stroke| StrokeKind::Tiles(stroke, guid)),
            BrushTool::Tint { color } => {
                let rgb = color
                    .and_then(|guid| doc.project_colors().get(&guid))
                    .map(|c| c.rgb());
                PaintStroke::new(PaintCells::GridPoints, brush, terrain)
                    .map(|stroke| StrokeKind::Tints(stroke, color, rgb))
            }
            _ => HeightStroke::new(tool, brush, terrain).map(StrokeKind::Heights),
        };
        match kind {
            Ok(kind) => {
                self.stroke = Some(Stroke {
                    brush,
                    kind,
                    points: Vec::new(),
                });
                actions.extend(self.drag_stroke(at));
            }
            Err(error) => self.refused(&error),
        }
        actions
    }

    /// The pipette: takes the value of the chosen tool at the ground point `at` (world `[x, z]`) as the chosen value
    /// and switches back to the brush. Where there is none (outside the map, a GUID the project file does not know)
    /// the pipette stays and the status line says why.
    pub fn pick(&mut self, at: [f32; 2]) {
        let Some(doc) = &self.doc else {
            return;
        };
        match self.terrain_tools.tool {
            TerrainTool::Texture => match doc.texture_at(at[0], at[1]) {
                Some(guid) => {
                    self.terrain_tools.texture = Some(guid);
                    self.terrain_tools.pipette = false;
                }
                None => {
                    self.status = Some(self.texts.get(crate::ground_texture::ids::NO_TEXTURE_HERE));
                }
            },
            TerrainTool::Tint => match doc.tint_at(at[0], at[1]) {
                Some(tint) => {
                    self.terrain_tools.tint = tint;
                    self.terrain_tools.pipette = false;
                }
                None => {
                    self.status = Some(self.texts.get(crate::tint::ids::NO_GRID_POINT_HERE));
                }
            },
            TerrainTool::RaiseLower | TerrainTool::Smooth | TerrainTool::Flatten => {
                self.terrain_tools.pipette = false;
            }
        }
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
        match stroke.kind.push(at) {
            Ok(preview) => {
                stroke.points.push(at);
                if preview.is_empty() {
                    Vec::new()
                } else {
                    vec![Action::PreviewStroke(preview)]
                }
            }
            Err(error) => {
                self.refused(&error);
                Vec::new()
            }
        }
    }

    /// Releasing ends the running stroke with exactly one [`Command::BrushStroke`] of its points; a stroke the
    /// document finds nothing to change with (no height, tile or tint differs) gives no step. If the document refuses
    /// the command, the map shows the document again.
    pub fn release_stroke(&mut self) -> Vec<Action> {
        let Some(stroke) = self.stroke.take() else {
            return Vec::new();
        };
        let restore = self.restore(&stroke);
        let tool = stroke.tool();
        let Some(doc) = &mut self.doc else {
            return Vec::new();
        };
        match doc.execute(Command::BrushStroke {
            tool,
            brush: stroke.brush,
            points: stroke.points,
        }) {
            Ok(()) => self.objects_changed(),
            Err(CommandError::NothingToChange) => Vec::new(),
            Err(error) => {
                self.refused(&error);
                restore
            }
        }
    }

    /// Discards the running stroke without a command (Escape, right-click, switching the mode, a change of the
    /// document): the map shows the heights of the document again.
    pub fn cancel_stroke(&mut self) -> Vec<Action> {
        match self.stroke.take() {
            Some(stroke) => self.restore(&stroke),
            None => Vec::new(),
        }
    }

    /// The preview that shows the document's terrain again where `stroke` changed the view.
    fn restore(&self, stroke: &Stroke) -> Vec<Action> {
        let Some(doc) = &self.doc else {
            return Vec::new();
        };
        let preview = stroke.kind.restore(doc.terrain());
        if preview.is_empty() {
            return Vec::new();
        }
        vec![Action::PreviewStroke(preview)]
    }

    fn refused(&mut self, error: &CommandError) {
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

/// The part of the left panel in the editor mode terrain: the tools and the brush; for the texture brush the
/// pipette and the palette of the ground textures (`project` textures, previews from `vfs`), for the tint brush the
/// pipette and the palette of the colors of `project`.
pub(crate) fn section(
    ui: &mut egui::Ui,
    t: Texts,
    tools: &mut TerrainTools,
    palette: &mut crate::ground_texture::TexturePalette,
    vfs: &opennml_rda::Vfs,
    project: Palettes<'_>,
) {
    use crate::ground_texture::ids as texture;
    ui.heading(t.get(ids::TERRAIN));
    ui.horizontal_wrapped(|ui| {
        for tool in TerrainTool::ALL {
            let button = egui::Button::selectable(tools.tool == tool, t.get(tool.name()));
            if ui.add(button).on_hover_text(t.get(tool.hint())).clicked() {
                tools.choose(tool);
            }
        }
    });
    ui.add_space(4.0);
    ui.strong(t.get(ids::BRUSH));
    // Textures and tints are painted whole: strength and falloff do not matter.
    let shapes = !tools.tool.has_pipette();
    let brush = &mut tools.brush;
    egui::Grid::new("brush").num_columns(2).show(ui, |ui| {
        ui.label(t.get(ids::RADIUS));
        ui.add(egui::Slider::new(&mut brush.radius, MIN_RADIUS..=MAX_RADIUS).logarithmic(true));
        ui.end_row();
        ui.label(t.get(ids::STRENGTH));
        ui.add_enabled(
            shapes,
            egui::Slider::new(&mut brush.strength, MIN_STRENGTH..=1.0),
        );
        ui.end_row();
        ui.label(t.get(ids::FALLOFF));
        ui.add_enabled(shapes, egui::Slider::new(&mut brush.falloff, 0.0..=1.0));
        ui.end_row();
    });
    ui.small(t.get(ids::BRUSH_KEYS));
    let (whole, pipette_hint) = match tools.tool {
        TerrainTool::Texture => (texture::WHOLE_TILES, texture::PIPETTE_HINT),
        TerrainTool::Tint => (
            crate::tint::ids::WHOLE_GRID_POINTS,
            crate::tint::ids::PIPETTE_HINT,
        ),
        TerrainTool::RaiseLower | TerrainTool::Smooth | TerrainTool::Flatten => return,
    };
    ui.small(t.get(whole));
    ui.add_space(4.0);
    let pipette = egui::Button::selectable(tools.pipette, t.get(texture::PIPETTE));
    if ui.add(pipette).on_hover_text(t.get(pipette_hint)).clicked() {
        tools.pipette = !tools.pipette;
    }
    if tools.tool == TerrainTool::Tint {
        crate::tint::palette(ui, t, project.colors, &mut tools.tint);
    } else {
        palette.show(ui, t, vfs, project.textures, &mut tools.texture);
    }
}

/// What the palettes of the left panel show: the ground textures and the colors of the project file.
#[derive(Clone, Copy)]
pub(crate) struct Palettes<'a> {
    pub textures: &'a std::collections::BTreeMap<u32, opennml_formats::prj::ProjectTexture>,
    pub colors: &'a std::collections::BTreeMap<u32, opennml_formats::prj::ProjectColor>,
}

#[cfg(test)]
mod tests {
    use opennml_control::EditorMode;
    use opennml_document::brush::BrushTool;
    use opennml_document::{Command, EntryKind};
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

        // At full strength a stamp brings fully hit grid points to the target.
        editor.terrain_tools.tool = TerrainTool::Flatten;
        editor.terrain_tools.brush.strength = 1.0;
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

    /// The tiles `preview` shows after the previews among `actions`.
    fn show_tiles(preview: &mut Terrain, actions: &[Action]) {
        for action in actions {
            if let Action::PreviewStroke(StrokePreview::Tiles(tiles)) = action {
                preview.set_tiles(tiles.iter().copied());
            }
        }
    }

    /// A ground texture of the project other than the one of the tile at `at`.
    fn other_texture(editor: &Editor, at: [f32; 2]) -> u32 {
        let doc = editor.doc.as_ref().unwrap();
        let here = doc.texture_at(at[0], at[1]);
        *doc.project_textures()
            .keys()
            .find(|&&guid| Some(guid) != here)
            .unwrap()
    }

    /// The texture brush paints the chosen ground texture: press, drag and release give one brush stroke with the
    /// texture tool; the map view showed the tiles while dragging as the document has them afterwards.
    #[test]
    fn the_texture_brush_paints_the_chosen_ground_texture_in_one_stroke_as_previewed() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        terrain_mode(&mut editor);
        let before = editor.doc.as_ref().unwrap().terrain().clone();
        let mut preview = before.clone();
        let guid = other_texture(&editor, middle(&editor, 0.0));
        editor.terrain_tools.choose(TerrainTool::Texture);
        editor.terrain_tools.texture = Some(guid);

        show_tiles(
            &mut preview,
            &editor.press_stroke(middle(&editor, 0.0), true),
        );
        for dx in [1.0, 2.0, 3.0] {
            show_tiles(&mut preview, &editor.drag_stroke(middle(&editor, dx)));
        }
        let doc = editor.doc.as_ref().unwrap();
        assert!(!doc.is_modified(), "the document stays while dragging");
        assert_ne!(preview.tiles, before.tiles);
        assert_eq!(preview.vertices, before.vertices, "the heights stay");

        let actions = editor.release_stroke();
        assert!(
            matches!(
                actions[..],
                [Action::TerrainChanged(_), Action::ObjectsChanged]
            ),
            "{actions:?}"
        );
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(doc.terrain().tiles, preview.tiles);
        assert_eq!(doc.terrain().vertices, before.vertices);
        let at = middle(&editor, 2.0);
        assert_eq!(doc.texture_at(at[0], at[1]), Some(guid));
        match doc.next_undo() {
            Some(Command::BrushStroke { tool, points, .. }) => {
                assert_eq!(*tool, BrushTool::Texture { guid });
                assert_eq!(points.len(), 4);
            }
            other => panic!("{other:?}"),
        }

        // A discarded texture stroke shows the document's tiles again.
        let mut preview = doc.terrain().clone();
        let start = preview.tiles.clone();
        editor.terrain_tools.texture = Some(other_texture(&editor, middle(&editor, 6.0)));
        show_tiles(
            &mut preview,
            &editor.press_stroke(middle(&editor, 6.0), false),
        );
        assert_ne!(preview.tiles, start);
        show_tiles(&mut preview, &editor.cancel_stroke());
        assert_eq!(preview.tiles, start);
        editor.undo();
        assert!(!editor.doc.as_ref().unwrap().is_modified(), "one step");
    }

    /// Without a chosen ground texture the texture brush starts no stroke and says why.
    #[test]
    fn the_texture_brush_needs_a_chosen_ground_texture() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        terrain_mode(&mut editor);
        editor.terrain_tools.choose(TerrainTool::Texture);
        assert_eq!(editor.terrain_tools.texture, None);
        assert!(editor.press_stroke(middle(&editor, 0.0), false).is_empty());
        assert!(editor.stroke.is_none());
        assert!(editor.status.is_some());
    }

    /// The pipette takes the ground texture of the tile under the click as the chosen texture and switches back to
    /// the brush; it starts no stroke and leaves the document as it is. Choosing another tool ends the pipette.
    #[test]
    fn the_pipette_takes_the_ground_texture_of_a_tile_and_switches_back_to_the_brush() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        terrain_mode(&mut editor);
        let at = middle(&editor, 1.0);
        let here = editor.doc.as_ref().unwrap().texture_at(at[0], at[1]);
        assert!(here.is_some());
        editor.terrain_tools.choose(TerrainTool::Texture);
        editor.terrain_tools.texture = Some(other_texture(&editor, at));
        editor.terrain_tools.pipette = true;

        assert!(editor.press_stroke(at, false).is_empty());
        assert_eq!(editor.terrain_tools.texture, here);
        assert!(!editor.terrain_tools.pipette, "back to the brush");
        assert!(editor.stroke.is_none());
        assert!(editor.release_stroke().is_empty());
        assert!(!editor.doc.as_ref().unwrap().is_modified());

        // Outside the map the pipette takes nothing and stays.
        editor.terrain_tools.pipette = true;
        editor.press_stroke([-1000.0, -1000.0], false);
        assert_eq!(editor.terrain_tools.texture, here);
        assert!(editor.terrain_tools.pipette);
        editor.terrain_tools.choose(TerrainTool::Smooth);
        assert!(!editor.terrain_tools.pipette);
    }

    /// `state` names the chosen ground texture and whether the pipette is active.
    #[test]
    fn the_state_names_the_chosen_ground_texture_and_the_pipette() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut editor) = river(dir.path()) else {
            return;
        };
        let state = |editor: &mut Editor| {
            crate::control::execute(editor, opennml_control::Command::State)
                .unwrap()
                .value
        };
        let value = state(&mut editor);
        assert_eq!(value["texture"], serde_json::Value::Null);
        assert_eq!(value["pipette"], false);
        editor.terrain_tools.choose(TerrainTool::Texture);
        editor.terrain_tools.texture = Some(17);
        editor.terrain_tools.pipette = true;
        let value = state(&mut editor);
        assert_eq!(value["tool"], "texture");
        assert_eq!(value["texture"], 17);
        assert_eq!(value["pipette"], true);
    }

    /// Every text of the editor mode terrain exists in both languages.
    #[test]
    fn every_terrain_mode_text_exists_in_both_languages() {
        use crate::ground_texture::ids as texture;
        crate::texts::assert_texts_exist(
            (ids::OBJECTS..=ids::BRUSH_KEYS)
                .chain(texture::TEXTURE..=texture::PIPETTE_HINT)
                .chain(texture::CHOSEN..=texture::WHOLE_TILES),
        );
    }
}
