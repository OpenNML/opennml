//! Conversion of viewer values into the types of the state snapshot (`opennml_control`), without winit and
//! GPU (testable). The state snapshot is assembled in `App::snapshot`; the conversions of camera, object under the
//! mouse, effects and shadows are in `opennml_view` (`camera`, `pick`, `state`).

use std::collections::VecDeque;

use opennml_audio::capture::CaptureSummary;
use opennml_audio::engine::AudioEngine;
use opennml_audio::spatial::Pan;
use opennml_client::clock::ClockMode;
use opennml_control::{
    AspectName, AudioState, CaptureState, CaptureSummaryData, ClockMode as ClockModeName,
    MusicState, RecentSoundState, RecentVoiceState, VoiceState, WeatherName,
};
use opennml_world::environment::WeatherKind;

use crate::config::AspectSetting;
use opennml_client::game::notices::SoundRequest;
use opennml_client::game::voices::Voices;

pub fn aspect_name(aspect: AspectSetting) -> AspectName {
    match aspect {
        AspectSetting::Correct => AspectName::Correct,
        AspectSetting::Original43 => AspectName::Original43,
        AspectSetting::Stretch => AspectName::Stretch,
    }
}

pub fn weather_name(kind: Option<WeatherKind>) -> WeatherName {
    match kind {
        None => WeatherName::None,
        Some(WeatherKind::Rain) => WeatherName::Rain,
        Some(WeatherKind::Snow) => WeatherName::Snow,
    }
}

pub fn weather_kind(name: WeatherName) -> Option<WeatherKind> {
    match name {
        WeatherName::None => None,
        WeatherName::Rain => Some(WeatherKind::Rain),
        WeatherName::Snow => Some(WeatherKind::Snow),
    }
}

pub fn clock_mode_name(mode: ClockMode) -> ClockModeName {
    match mode {
        ClockMode::Realtime => ClockModeName::Realtime,
        ClockMode::Paused => ClockModeName::Paused,
    }
}

/// This many combat sounds are kept by `audio.recent_sounds` (protocol 11).
pub const RECENT_SOUNDS: usize = 16;

/// Remembers a requested combat sound (`Sound3d`, also when muted) for `audio.recent_sounds`; the
/// older ones drop out after [`RECENT_SOUNDS`] entries. Other sounds are ignored.
pub fn record_recent_sound(recent: &mut VecDeque<RecentSoundState>, request: &SoundRequest) {
    let SoundRequest::Object3d {
        action,
        flags,
        guid,
        object,
        ..
    } = *request
    else {
        return;
    };
    recent.push_back(RecentSoundState {
        action,
        flags,
        guid,
        object,
    });
    while recent.len() > RECENT_SOUNDS {
        recent.pop_front();
    }
}

/// The `audio` section of the state snapshot.
/// Sound including selection and command replies ([`Voices`]) and the last combat sounds.
pub fn audio_state(
    audio: &AudioEngine,
    replies: &Voices,
    sounds: &VecDeque<RecentSoundState>,
) -> AudioState {
    let sound = &audio.sound;
    let voices = sound
        .voices()
        .filter_map(|(channel, voice)| {
            let c = sound.mixer().channel(channel)?;
            let (l, r) = c.gains();
            Some(VoiceState {
                id: voice.id,
                channel,
                file: voice.file.clone(),
                category: voice.category.name().into(),
                stream: voice.stream,
                position: voice.position.map(|p| p.to_array()),
                volume: c.volume(),
                vol3d: c.vol3d(),
                pan: match c.pan() {
                    Pan::Position(p) => Some(p),
                    Pan::Stereo => None,
                },
                gains: [l, r],
                fading: voice.fade.is_some_and(|f| f.active),
            })
        })
        .collect();
    let music = &audio.music;
    AudioState {
        device: audio.device().map(Into::into),
        mute: audio.mute(),
        volumes: sound.volumes(),
        listener: sound.listener_tiles().to_array(),
        frames: sound.frames(),
        voices,
        music: MusicState {
            status: music.status.name().into(),
            playing: music.playing().map(Into::into),
            current: music.current.clone(),
            attack_track: music.attack.clone(),
            attack_enabled: audio.attack_override(),
            attack_points: audio.attack_points(),
            attack_source: if audio.attack_override() {
                "manual"
            } else {
                "sim"
            }
            .into(),
            timer_ms: music.timer,
            pause_ms: music.pause,
            menu: audio.menu.playing(sound).map(Into::into),
        },
        capture: audio.capture_status().map(|(path, frames)| CaptureState {
            path: path.display().to_string(),
            frames,
        }),
        unit_response: replies.unit_response,
        responses: replies.responses,
        select_lock: replies.lock,
        recent_voices: replies
            .recent
            .iter()
            .map(|v| RecentVoiceState {
                kind: v.request.kind.name().into(),
                object: v.request.object.0,
                guid: v.request.guid,
                action: v.request.action,
                flags: v.request.flags,
                category: v.request.category.name().into(),
                index: v.request.index,
                file: v.file.clone(),
            })
            .collect(),
        recent_sounds: sounds.iter().cloned().collect(),
    }
}

/// Result of `audio_capture stop`.
pub fn capture_data(summary: CaptureSummary) -> CaptureSummaryData {
    CaptureSummaryData {
        path: summary.path.display().to_string(),
        frames: summary.frames,
        length_ms: summary.length_ms,
        peak: summary.peak,
        rms: summary.rms,
        envelope: summary.envelope,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn recent_sounds_keep_the_last_sixteen_combat_sounds_only() {
        let mut recent = VecDeque::new();
        let sound = |n: u32| SoundRequest::Object3d {
            action: n as i32,
            flags: 0x12,
            position: Vec3::ZERO,
            guid: 1107,
            object: 0x0001_0000 + n,
        };
        record_recent_sound(&mut recent, &SoundRequest::Message(872));
        assert!(recent.is_empty(), "combat sounds only");
        for n in 0..20 {
            record_recent_sound(&mut recent, &sound(n));
        }
        assert_eq!(recent.len(), RECENT_SOUNDS);
        assert_eq!(
            recent.front(),
            Some(&RecentSoundState {
                action: 4,
                flags: 0x12,
                guid: 1107,
                object: 0x0001_0004,
            }),
            "the oldest four dropped out"
        );
        assert_eq!(recent.back().map(|s| s.action), Some(19));
    }

    #[test]
    fn names_convert_both_ways() {
        assert_eq!(
            aspect_name(AspectSetting::Original43),
            AspectName::Original43
        );
        assert_eq!(clock_mode_name(ClockMode::Paused), ClockModeName::Paused);
        for kind in [None, Some(WeatherKind::Rain), Some(WeatherKind::Snow)] {
            assert_eq!(weather_kind(weather_name(kind)), kind);
        }
    }
}
