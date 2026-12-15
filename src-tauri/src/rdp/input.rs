//! Input events from the frontend, mapped to IronRDP input operations.
//! Keys arrive as PC/AT set-1 scancodes (the frontend maps `KeyboardEvent.code`), so the
//! remote keyboard layout decides the characters, as with mstsc.

use ironrdp::input::{MouseButton, MousePosition, Operation, Scancode, WheelRotations};
use serde::Deserialize;

/// Most events accepted in one `rdp_input` call.
pub const MAX_EVENTS: usize = 256;

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum InputEvent {
    /// Pointer position in desktop pixels.
    MouseMove { x: u16, y: u16 },
    /// `button` uses `MouseEvent.button` numbering (0 left, 1 middle, 2 right, 3/4 back/forward).
    MouseButton { button: u8, down: bool },
    /// Wheel movement in RDP units (120 per notch); positive is up / right.
    Wheel { vertical: bool, delta: i16 },
    /// Set-1 scancode; 0xE0xx for extended keys.
    Key { scancode: u16, down: bool },
    /// Releases every pressed key and button (the tab lost focus).
    ReleaseAll,
}

/// Translates one event. `ReleaseAll` and unknown buttons yield `None`.
pub fn to_operation(event: &InputEvent) -> Option<Operation> {
    Some(match *event {
        InputEvent::MouseMove { x, y } => Operation::MouseMove(MousePosition { x, y }),
        InputEvent::MouseButton { button, down } => {
            let b = match button {
                0 => MouseButton::Left,
                1 => MouseButton::Middle,
                2 => MouseButton::Right,
                3 => MouseButton::X1,
                4 => MouseButton::X2,
                _ => return None,
            };
            if down {
                Operation::MouseButtonPressed(b)
            } else {
                Operation::MouseButtonReleased(b)
            }
        }
        InputEvent::Wheel { vertical, delta } => Operation::WheelRotations(WheelRotations {
            is_vertical: vertical,
            rotation_units: delta,
        }),
        InputEvent::Key { scancode, down } => {
            let code = Scancode::from_u16(scancode);
            if down {
                Operation::KeyPressed(code)
            } else {
                Operation::KeyReleased(code)
            }
        }
        InputEvent::ReleaseAll => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_frontend_events() {
        let events: Vec<InputEvent> = serde_json::from_str(
            r#"[{"type":"mouseMove","x":10,"y":20},{"type":"key","scancode":57419,"down":true},
                {"type":"mouseButton","button":2,"down":false},{"type":"releaseAll"}]"#,
        )
        .unwrap();
        assert!(matches!(
            to_operation(&events[0]),
            Some(Operation::MouseMove(MousePosition { x: 10, y: 20 }))
        ));
        // 0xE04B is extended Left Arrow.
        assert!(matches!(
            to_operation(&events[1]),
            Some(Operation::KeyPressed(code)) if code.as_u8() == (true, 0x4B)
        ));
        assert!(matches!(
            to_operation(&events[2]),
            Some(Operation::MouseButtonReleased(MouseButton::Right))
        ));
        assert!(to_operation(&events[3]).is_none());
    }

    #[test]
    fn rejects_unknown_fields_and_buttons() {
        assert!(serde_json::from_str::<InputEvent>(r#"{"type":"key","scancode":1}"#).is_err());
        assert!(
            to_operation(&InputEvent::MouseButton {
                button: 9,
                down: true
            })
            .is_none()
        );
    }
}
