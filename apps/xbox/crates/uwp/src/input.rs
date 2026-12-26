//! The controller, the media remote and a keyboard as the interface's keys.
//!
//! Windows gives apps the controller as virtual keys on the window, the left stick as presses of
//! a direction with repeats of its own, so one table covers every way in. What each button does
//! follows Microsoft's guidance for apps on a TV
//! (<https://learn.microsoft.com/windows/apps/design/input/gamepad-and-remote-interactions>): A
//! chooses, B goes back, Y searches, Menu opens a title's actions, View the navigation, the
//! triggers page up and down and the bumpers left and right.

use pley_base::Key;

/// The Windows virtual key of the controller's B, which the system also answers by itself.
pub const GAMEPAD_B: i32 = 196;

/// The key for a Windows virtual key code (`Windows.System.VirtualKey`).
pub fn key_of(code: i32) -> Key {
    match code {
        // A, B, X and Y.
        195 => Key::Ok,
        GAMEPAD_B => Key::Back,
        197 => Key::PlayPause,
        198 => Key::Search,
        // The bumpers, right then left, and the triggers, left then right.
        199 => Key::PageRight,
        200 => Key::PageLeft,
        201 => Key::PageUp,
        202 => Key::PageDown,
        // The D-pad, then the left stick.
        203 | 211 => Key::Up,
        204 | 212 => Key::Down,
        205 | 214 => Key::Left,
        206 | 213 => Key::Right,
        // Menu, then View.
        207 => Key::Menu,
        208 => Key::Rail,
        // A keyboard: arrows, Enter, Escape and the browser's Back, Backspace, the space bar,
        // the context menu key. Its digits come as what they type ([`typed`]).
        38 => Key::Up,
        40 => Key::Down,
        37 => Key::Left,
        39 => Key::Right,
        13 => Key::Enter,
        27 | 166 => Key::Back,
        8 => Key::Delete,
        93 => Key::Menu,
        33 => Key::PageUp,
        34 => Key::PageDown,
        32 => Key::Space,
        179 => Key::PlayPause,
        176 => Key::Next,
        177 => Key::Previous,
        178 => Key::Stop,
        170 => Key::Search,
        _ => Key::Unknown,
    }
}

/// What a keyboard typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    /// A digit, as the remote's of other TVs: it types, and picks a channel.
    Digit(u8),
    Char(char),
}

/// What a character the window received types, if anything.
pub fn typed(code: u32) -> Option<Typed> {
    let c = char::from_u32(code).filter(|c| !c.is_control())?;
    Some(match c.to_digit(10) {
        Some(d) => Typed::Digit(d as u8),
        None => Typed::Char(c),
    })
}

#[cfg(test)]
mod tests {
    use windows::System::VirtualKey;

    use super::*;

    #[test]
    fn the_controllers_buttons_do_what_an_xbox_app_s_do() {
        for (code, key) in [
            (VirtualKey::GamepadA, Key::Ok),
            (VirtualKey::GamepadB, Key::Back),
            (VirtualKey::GamepadX, Key::PlayPause),
            (VirtualKey::GamepadY, Key::Search),
            (VirtualKey::GamepadLeftShoulder, Key::PageLeft),
            (VirtualKey::GamepadRightShoulder, Key::PageRight),
            (VirtualKey::GamepadLeftTrigger, Key::PageUp),
            (VirtualKey::GamepadRightTrigger, Key::PageDown),
            (VirtualKey::GamepadMenu, Key::Menu),
            (VirtualKey::GamepadView, Key::Rail),
            (VirtualKey::GamepadDPadUp, Key::Up),
            (VirtualKey::GamepadDPadDown, Key::Down),
            (VirtualKey::GamepadDPadLeft, Key::Left),
            (VirtualKey::GamepadDPadRight, Key::Right),
            (VirtualKey::GamepadLeftThumbstickUp, Key::Up),
            (VirtualKey::GamepadLeftThumbstickDown, Key::Down),
            (VirtualKey::GamepadLeftThumbstickLeft, Key::Left),
            (VirtualKey::GamepadLeftThumbstickRight, Key::Right),
            (VirtualKey::GamepadRightThumbstickUp, Key::Unknown),
        ] {
            assert_eq!(key_of(code.0), key, "{code:?}");
        }
        assert_eq!(VirtualKey::GamepadB.0, GAMEPAD_B);
    }

    #[test]
    fn a_keyboard_works_too() {
        for (code, key) in [
            (VirtualKey::Up, Key::Up),
            (VirtualKey::Left, Key::Left),
            (VirtualKey::Enter, Key::Enter),
            (VirtualKey::Escape, Key::Back),
            (VirtualKey::Back, Key::Delete),
            (VirtualKey::GoBack, Key::Back),
            (VirtualKey::Application, Key::Menu),
            (VirtualKey::PageUp, Key::PageUp),
            (VirtualKey::PageDown, Key::PageDown),
            (VirtualKey::Space, Key::Space),
            (VirtualKey::Search, Key::Search),
            (VirtualKey::Number7, Key::Unknown),
        ] {
            assert_eq!(key_of(code.0), key, "{code:?}");
        }
    }

    #[test]
    fn a_digit_typed_is_a_digit_key_once() {
        assert_eq!(typed('7' as u32), Some(Typed::Digit(7)));
        assert_eq!(typed('@' as u32), Some(Typed::Char('@')));
        assert_eq!(typed('é' as u32), Some(Typed::Char('é')));
        // Backspace, Enter and Escape are keys.
        for control in [8, 13, 27] {
            assert_eq!(typed(control), None);
        }
    }
}
