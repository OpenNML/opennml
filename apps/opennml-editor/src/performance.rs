//! Performance display: frame rate, frame time (average and worst of the last second) and the number of drawn
//! objects in a corner of the map. Switched in the menu View; the settings file remembers it.

use std::collections::VecDeque;
use std::path::PathBuf;

use opennml_client::settings::{load_settings, save_settings};

use crate::editor::Editor;

/// Text IDs of the performance display (99 800-99 819).
pub mod ids {
    pub const PERFORMANCE_DISPLAY: i32 = 99_800;
    /// `%s`: frames per second.
    pub const FPS: i32 = 99_801;
    /// `%s`: average, `%s`: worst frame time in ms.
    pub const FRAME_TIME: i32 = 99_802;
    /// `%d`: number of drawn objects.
    pub const DRAWN_OBJECTS: i32 = 99_803;
    /// `%s`: cause.
    pub const SETTINGS_NOT_SAVED: i32 = 99_804;
}

/// State of the performance display.
#[derive(Debug, Default)]
pub struct PerformanceDisplay {
    /// The display is shown (key `EditorPerformanceDisplay` of the settings file).
    pub shown: bool,
    /// Frame times of the window (or the scripted run).
    pub frames: FrameStats,
    /// Settings file that remembers `shown`; `None`: only for this session.
    settings: Option<PathBuf>,
}

impl Editor {
    /// Takes the settings file `path` (checked with `settings_path_for`): the performance display is shown as it
    /// says.
    pub fn with_settings(mut self, path: PathBuf) -> Self {
        self.performance.shown = load_settings(&path, &self.vfs).editor_performance_display;
        self.performance.settings = Some(path);
        self
    }

    /// Shows or hides the performance display and writes the choice into the settings file; the rest of the file is
    /// read anew first, so that what the game wrote in the meantime stays. A failure shows in the status line.
    pub fn show_performance_display(&mut self, shown: bool) {
        self.performance.shown = shown;
        let Some(path) = &self.performance.settings else {
            return;
        };
        let mut config = load_settings(path, &self.vfs);
        config.editor_performance_display = shown;
        if let Err(error) = save_settings(path, &config) {
            let cause = format!("{error:#}");
            self.status = Some(self.texts.fill(ids::SETTINGS_NOT_SAVED, &[&cause]));
        }
    }
}

/// Distance of the display from the corner of the map and of its text from its edge (points).
const MARGIN: f32 = 8.0;
const PADDING: f32 = 6.0;

/// Draws the display, if shown, into the upper right corner of `map` (the free area of the map in points) over the
/// map: frame rate, frame time and `drawn` objects. Below the panels and dialogs (background layer).
pub fn draw(ctx: &egui::Context, map: egui::Rect, editor: &Editor, drawn: usize) {
    if !editor.performance.shown {
        return;
    }
    let t = editor.texts;
    let mut lines = Vec::new();
    if let Some(s) = editor.performance.frames.summary() {
        lines.push(t.fill(ids::FPS, &[&format!("{:.0}", s.fps)]));
        let average = format!("{:.1}", s.average_ms);
        let worst = format!("{:.1}", s.worst_ms);
        lines.push(t.fill(ids::FRAME_TIME, &[&average, &worst]));
    }
    lines.push(t.fill(ids::DRAWN_OBJECTS, &[&drawn.to_string()]));
    let painter = ctx.layer_painter(egui::LayerId::background());
    let color = egui::Color32::from_gray(235);
    let galley = painter.layout_no_wrap(lines.join("\n"), egui::FontId::monospace(12.0), color);
    let size = galley.size() + egui::vec2(2.0 * PADDING, 2.0 * PADDING);
    let rect = egui::Rect::from_min_size(
        egui::pos2(map.right() - MARGIN - size.x, map.top() + MARGIN),
        size,
    );
    painter.rect_filled(rect, 4.0, egui::Color32::from_black_alpha(170));
    painter.galley(rect.min + egui::vec2(PADDING, PADDING), galley, color);
}

/// Span of the frame statistics in ms.
const WINDOW_MS: f32 = 1000.0;

/// Frame times of the last second.
#[derive(Debug, Default)]
pub struct FrameStats {
    /// Durations of the newest frames in ms, oldest first; together at most one second (at least the newest frame).
    frames: VecDeque<f32>,
    /// Sum of `frames`.
    total_ms: f32,
}

/// What the display shows of the frame times.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameSummary {
    pub fps: f32,
    pub average_ms: f32,
    pub worst_ms: f32,
}

impl FrameStats {
    /// One frame that took `ms`.
    pub fn record(&mut self, ms: f32) {
        self.frames.push_back(ms);
        self.total_ms += ms;
        while self.total_ms > WINDOW_MS && self.frames.len() > 1 {
            self.frames.pop_front();
            // Summed anew, so that rounding does not pile up over a long session.
            self.total_ms = self.frames.iter().sum();
        }
    }

    /// Frame rate, average and worst frame time of the last second; `None` before the first frame.
    pub fn summary(&self) -> Option<FrameSummary> {
        let worst_ms = self.frames.iter().copied().reduce(f32::max)?;
        let count = self.frames.len() as f32;
        Some(FrameSummary {
            fps: count * 1000.0 / self.total_ms,
            average_ms: self.total_ms / count,
            worst_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(frames: &[f32]) -> Option<FrameSummary> {
        let mut stats = FrameStats::default();
        for &ms in frames {
            stats.record(ms);
        }
        stats.summary()
    }

    #[test]
    fn frame_times_give_rate_average_and_worst() {
        assert_eq!(summary(&[]), None);
        // Four frames in 70 ms: 57.1 frames per second.
        let s = summary(&[10.0, 10.0, 40.0, 10.0]).unwrap();
        assert_eq!(s.average_ms, 17.5);
        assert_eq!(s.worst_ms, 40.0);
        assert!((s.fps - 57.142_86).abs() < 1e-3, "{s:?}");
    }

    #[test]
    fn a_hitch_counts_for_one_second() {
        // A frame of 200 ms, then 40 frames of 20 ms: together exactly one second, the hitch is still the worst.
        let mut frames = vec![200.0];
        frames.extend([20.0; 40]);
        let s = summary(&frames).unwrap();
        assert_eq!(s.worst_ms, 200.0);
        assert_eq!(s.average_ms, 1000.0 / 41.0);
        // One frame more and the hitch lies more than a second back.
        frames.push(20.0);
        let s = summary(&frames).unwrap();
        assert_eq!(s.worst_ms, 20.0);
        assert_eq!(s.average_ms, 20.0);
        assert_eq!(s.fps, 50.0);
    }

    #[test]
    fn every_text_of_the_display_exists_in_both_languages() {
        use opennml_rda::GameVersion;
        use opennml_ui::own_texts;
        for version in [GameVersion::German, GameVersion::English] {
            for id in ids::PERFORMANCE_DISPLAY..=ids::SETTINGS_NOT_SAVED {
                assert!(own_texts::text(id, version).is_some(), "{id} {version:?}");
            }
        }
    }

    #[test]
    fn a_frame_longer_than_a_second_stays_alone() {
        let s = summary(&[10.0, 1500.0]).unwrap();
        assert_eq!(s.worst_ms, 1500.0);
        assert_eq!(s.average_ms, 1500.0);
    }
}

#[cfg(test)]
mod settings_tests {
    use std::path::Path;

    use opennml_client::settings::{load_settings, save_settings};
    use opennml_formats::engine_ini::EngineConfig;
    use opennml_rda::{GameVersion, Vfs};

    use crate::editor::Editor;
    use crate::texts::Texts;

    fn vfs() -> Vfs {
        Vfs::from_archives(Vec::new())
    }

    /// An editor started with the settings file `settings`.
    fn editor(settings: &Path) -> Editor {
        let texts = Texts {
            version: GameVersion::English,
        };
        Editor::new(vfs(), texts, "ENG").with_settings(settings.to_path_buf())
    }

    #[test]
    fn the_switch_of_the_display_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings").join("Engine.ini");
        // A setting of the game in the same file stays.
        let game = EngineConfig {
            net_turn_raster: 2,
            ..EngineConfig::default()
        };
        save_settings(&settings, &game).unwrap();

        let mut first = editor(&settings);
        assert!(!first.performance.shown);
        first.show_performance_display(true);
        assert!(first.performance.shown);
        assert_eq!(first.status, None);

        let mut second = editor(&settings);
        assert!(second.performance.shown);
        assert_eq!(load_settings(&settings, &vfs()).net_turn_raster, 2);
        second.show_performance_display(false);
        assert!(!editor(&settings).performance.shown);
    }

    #[test]
    fn a_settings_file_that_cannot_be_written_shows_in_the_status_line() {
        let dir = tempfile::tempdir().unwrap();
        // The folder of the settings file is a file.
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, b"").unwrap();
        let mut editor = editor(&blocker.join("Engine.ini"));
        editor.show_performance_display(true);
        assert!(editor.performance.shown, "on for this session");
        let status = editor.status.clone().unwrap_or_default();
        assert!(status.starts_with("Settings not saved: "), "{status}");
    }
}
