//! Input of the `winit` window programs (viewer, `opennml-game`) converted into the client's own events
//! ([`crate::keys`]): physical key and wheel (the programs map the mouse buttons themselves). The game session and the
//! menu host take only the own types; an embedding program with another window toolkit converts its events itself.

use winit::event::MouseScrollDelta;
use winit::keyboard::{KeyCode as WinitKey, NativeKeyCode, PhysicalKey};

use crate::keys::KeyCode;

/// The Pause key without a scancode (Windows on-screen keyboard) as `winit` reports it: `winit` then asks Windows for
/// the scancode of `VK_PAUSE` and gets only the prefix of the pause sequence `E1 1D 45`, which its table does not know.
const PAUSE_WITHOUT_SCANCODE: PhysicalKey =
    PhysicalKey::Unidentified(NativeKeyCode::Windows(0xE11D));

/// Declares [`key_code`] from the names that `winit` and [`KeyCode`] share.
macro_rules! same_names {
    ($($name:ident),* $(,)?) => {
        /// The client's key code of a physical key of `winit`: the key of the same name, [`KeyCode::Other`] for a
        /// key the original has no VK for; `None` for a key `winit` cannot identify, except the Pause key without a
        /// scancode.
        pub fn key_code(key: PhysicalKey) -> Option<KeyCode> {
            if key == PAUSE_WITHOUT_SCANCODE {
                return Some(KeyCode::Pause);
            }
            let PhysicalKey::Code(code) = key else {
                return None;
            };
            Some(match code {
                $(WinitKey::$name => KeyCode::$name,)*
                _ => KeyCode::Other,
            })
        }

        /// The `winit` keys of the shared names (test of completeness).
        #[cfg(test)]
        const SHARED: &[WinitKey] = &[$(WinitKey::$name),*];
    };
}

same_names!(
    Backspace,
    Tab,
    Enter,
    NumpadEnter,
    ShiftLeft,
    ShiftRight,
    ControlLeft,
    ControlRight,
    AltLeft,
    AltRight,
    Pause,
    CapsLock,
    Escape,
    Space,
    PageUp,
    PageDown,
    End,
    Home,
    ArrowLeft,
    ArrowUp,
    ArrowRight,
    ArrowDown,
    PrintScreen,
    Insert,
    Delete,
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    KeyA,
    KeyB,
    KeyC,
    KeyD,
    KeyE,
    KeyF,
    KeyG,
    KeyH,
    KeyI,
    KeyJ,
    KeyK,
    KeyL,
    KeyM,
    KeyN,
    KeyO,
    KeyP,
    KeyQ,
    KeyR,
    KeyS,
    KeyT,
    KeyU,
    KeyV,
    KeyW,
    KeyX,
    KeyY,
    KeyZ,
    SuperLeft,
    SuperRight,
    ContextMenu,
    Numpad0,
    Numpad1,
    Numpad2,
    Numpad3,
    Numpad4,
    Numpad5,
    Numpad6,
    Numpad7,
    Numpad8,
    Numpad9,
    NumpadMultiply,
    NumpadAdd,
    NumpadSubtract,
    NumpadDecimal,
    NumpadDivide,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    F13,
    F14,
    F15,
    F16,
    F17,
    F18,
    F19,
    F20,
    F21,
    F22,
    F23,
    F24,
    NumLock,
    ScrollLock,
    BracketLeft,
    BracketRight,
    Comma,
    Slash,
    Period,
    Backslash,
    Semicolon,
    Minus,
    Backquote,
    Equal,
    Quote,
    IntlBackslash,
);

/// Direction of the mouse wheel: `Some(true)` upward (closer), `Some(false)` downward; purely horizontal scrolling (`y
/// == 0`) is ignored.
pub fn wheel_up(delta: MouseScrollDelta) -> Option<bool> {
    let y = match delta {
        MouseScrollDelta::LineDelta(_, y) => y,
        MouseScrollDelta::PixelDelta(p) => p.y as f32,
    };
    (y != 0.0).then_some(y > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every own key code except `Other` comes from the `winit` key of the same name, and the names agree with the
    /// `Debug` form that the state snapshot shows (`HeldKeys::names`).
    #[test]
    fn every_own_key_code_has_its_winit_key_of_the_same_name() {
        let mapped: Vec<KeyCode> = SHARED
            .iter()
            .map(|&w| {
                let own = key_code(PhysicalKey::Code(w)).unwrap();
                assert_eq!(format!("{own:?}"), format!("{w:?}"));
                own
            })
            .collect();
        let mut expected: Vec<KeyCode> = KeyCode::ALL
            .iter()
            .copied()
            .filter(|&k| k != KeyCode::Other)
            .collect();
        let mut sorted = mapped.clone();
        sorted.sort();
        expected.sort();
        assert_eq!(sorted, expected);
        assert_eq!(
            key_code(PhysicalKey::Code(WinitKey::MediaPlayPause)),
            Some(KeyCode::Other)
        );
        assert_eq!(
            key_code(PhysicalKey::Code(WinitKey::Fn)),
            Some(KeyCode::Other)
        );
        assert_eq!(
            key_code(PhysicalKey::Unidentified(
                winit::keyboard::NativeKeyCode::Unidentified
            )),
            None
        );
    }

    /// The Pause key of the Windows on-screen keyboard acts like the real one; every other unidentified key stays
    /// unknown.
    #[test]
    fn pause_without_a_scancode_is_the_pause_key() {
        let windows = |code| key_code(PhysicalKey::Unidentified(NativeKeyCode::Windows(code)));
        assert_eq!(windows(0xE11D), Some(KeyCode::Pause));
        assert_eq!(windows(0xE01D), None);
        assert_eq!(windows(0x001D), None);
        assert_eq!(windows(0), None);
    }

    /// The scancode table of the layout keys ([`crate::vk::layout_scancode`]) agrees with that of `winit`.
    #[cfg(windows)]
    #[test]
    fn layout_scancodes_agree_with_winit() {
        use winit::platform::scancode::PhysicalKeyExtScancode;
        let mut layout_keys = 0;
        for &w in SHARED {
            let own = key_code(PhysicalKey::Code(w)).unwrap();
            if let Some(scancode) = crate::vk::layout_scancode(own) {
                layout_keys += 1;
                assert_eq!(PhysicalKey::Code(w).to_scancode(), Some(scancode), "{w:?}");
            }
        }
        assert_eq!(layout_keys, 48);
    }

    #[test]
    fn horizontal_wheel_scrolls_are_ignored() {
        use winit::dpi::PhysicalPosition;
        assert_eq!(wheel_up(MouseScrollDelta::LineDelta(0.0, 1.0)), Some(true));
        assert_eq!(
            wheel_up(MouseScrollDelta::LineDelta(0.0, -1.0)),
            Some(false)
        );
        assert_eq!(wheel_up(MouseScrollDelta::LineDelta(2.0, 0.0)), None);
        assert_eq!(
            wheel_up(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
                5.0, 0.0
            ))),
            None
        );
        assert_eq!(
            wheel_up(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
                0.0, -3.0
            ))),
            Some(false)
        );
    }
}
