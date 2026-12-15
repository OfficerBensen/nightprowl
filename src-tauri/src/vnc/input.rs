//! Input events from the frontend, turned into RFB KeyEvent and PointerEvent messages.
//! Keys arrive as X11 keysyms (the frontend maps `KeyboardEvent.key`), which is what
//! VNC expects: the local keyboard layout decides the characters.

use serde::Deserialize;

use super::rfb;

/// Most events accepted in one `vnc_input` call.
pub const MAX_EVENTS: usize = 256;
/// RDP-style wheel units (120 per notch), as the frontend sends them for both protocols.
const WHEEL_NOTCH: i32 = 120;
/// Keys held at once that are remembered for `ReleaseAll`.
const MAX_HELD_KEYS: usize = 32;

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum InputEvent {
    /// Pointer position in desktop pixels.
    MouseMove { x: u16, y: u16 },
    /// `button` uses `MouseEvent.button` numbering (0 left, 1 middle, 2 right, 3 back).
    MouseButton { button: u8, down: bool },
    /// Wheel movement, 120 per notch; positive is up / right.
    Wheel { vertical: bool, delta: i16 },
    /// X11 keysym.
    Key { keysym: u32, down: bool },
    /// Releases every pressed key and button (the tab lost focus).
    ReleaseAll,
}

/// Pointer and keyboard state, so wheel clicks keep the held buttons and `ReleaseAll`
/// knows what to release.
#[derive(Debug, Default)]
pub struct InputState {
    buttons: u8,
    x: u16,
    y: u16,
    wheel_v: i32,
    wheel_h: i32,
    held: Vec<u32>,
}

/// RFB button-mask bit for a `MouseEvent.button`; X11 numbering (1 left, 2 middle,
/// 3 right, 8 back). Forward (X11 button 9) does not fit the 8-bit mask.
fn button_bit(button: u8) -> Option<u8> {
    match button {
        0 => Some(1 << 0),
        1 => Some(1 << 1),
        2 => Some(1 << 2),
        3 => Some(1 << 7),
        _ => None,
    }
}

impl InputState {
    fn pointer(&self, out: &mut Vec<u8>, buttons: u8) {
        out.extend_from_slice(&rfb::pointer_event(buttons, self.x, self.y));
    }

    /// Appends the messages for `event` to `out`. `width`/`height` bound the pointer.
    pub fn apply(&mut self, event: &InputEvent, width: u16, height: u16, out: &mut Vec<u8>) {
        match *event {
            InputEvent::MouseMove { x, y } => {
                self.x = x.min(width.saturating_sub(1));
                self.y = y.min(height.saturating_sub(1));
                self.pointer(out, self.buttons);
            }
            InputEvent::MouseButton { button, down } => {
                let Some(bit) = button_bit(button) else {
                    return;
                };
                if down {
                    self.buttons |= bit;
                } else {
                    self.buttons &= !bit;
                }
                self.pointer(out, self.buttons);
            }
            InputEvent::Wheel { vertical, delta } => {
                // X11 buttons 4/5 scroll up/down, 6/7 left/right: one press and release
                // per notch.
                let (acc, plus, minus) = if vertical {
                    (&mut self.wheel_v, 1u8 << 3, 1u8 << 4)
                } else {
                    (&mut self.wheel_h, 1u8 << 6, 1u8 << 5)
                };
                *acc = (*acc + i32::from(delta)).clamp(-WHEEL_NOTCH * 64, WHEEL_NOTCH * 64);
                let mut clicks = Vec::new();
                while *acc >= WHEEL_NOTCH {
                    *acc -= WHEEL_NOTCH;
                    clicks.push(plus);
                }
                while *acc <= -WHEEL_NOTCH {
                    *acc += WHEEL_NOTCH;
                    clicks.push(minus);
                }
                for bit in clicks {
                    self.pointer(out, self.buttons | bit);
                    self.pointer(out, self.buttons);
                }
            }
            InputEvent::Key { keysym, down } => {
                if keysym == 0 {
                    return;
                }
                if down {
                    if !self.held.contains(&keysym) && self.held.len() < MAX_HELD_KEYS {
                        self.held.push(keysym);
                    }
                } else {
                    self.held.retain(|&k| k != keysym);
                }
                out.extend_from_slice(&rfb::key_event(down, keysym));
            }
            InputEvent::ReleaseAll => {
                for keysym in std::mem::take(&mut self.held).into_iter().rev() {
                    out.extend_from_slice(&rfb::key_event(false, keysym));
                }
                if self.buttons != 0 {
                    self.buttons = 0;
                    self.pointer(out, 0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(state: &mut InputState, events: &[InputEvent]) -> Vec<u8> {
        let mut out = Vec::new();
        for e in events {
            state.apply(e, 100, 100, &mut out);
        }
        out
    }

    #[test]
    fn parses_frontend_events() {
        let events: Vec<InputEvent> = serde_json::from_str(
            r#"[{"type":"mouseMove","x":10,"y":20},{"type":"key","keysym":65307,"down":true},
                {"type":"wheel","vertical":true,"delta":-120},{"type":"releaseAll"}]"#,
        )
        .unwrap();
        assert_eq!(events.len(), 4);
        assert!(serde_json::from_str::<InputEvent>(r#"{"type":"key","scancode":1}"#).is_err());
    }

    #[test]
    fn buttons_and_pointer_are_clamped() {
        let mut s = InputState::default();
        let out = run(
            &mut s,
            &[
                InputEvent::MouseMove { x: 500, y: 5 },
                InputEvent::MouseButton {
                    button: 2,
                    down: true,
                },
            ],
        );
        // PointerEvent: type 5, mask, x, y.
        assert_eq!(&out[..6], &[5, 0, 0, 99, 0, 5]);
        assert_eq!(&out[6..], &[5, 4, 0, 99, 0, 5]);
    }

    #[test]
    fn wheel_notches_become_button_clicks() {
        let mut s = InputState::default();
        let out = run(
            &mut s,
            &[
                InputEvent::Wheel {
                    vertical: true,
                    delta: 60,
                },
                InputEvent::Wheel {
                    vertical: true,
                    delta: 70,
                },
            ],
        );
        // One notch up: button 4 pressed and released.
        assert_eq!(out.len(), 12);
        assert_eq!(out[1], 1 << 3);
        assert_eq!(out[7], 0);
        let out = run(
            &mut s,
            &[InputEvent::Wheel {
                vertical: false,
                delta: -255,
            }],
        );
        // Two notches left (button 6), 10 + 255 - 240 left over... accumulated -245.
        assert_eq!(out.len(), 24);
        assert_eq!(out[1], 1 << 5);
    }

    #[test]
    fn release_all_lets_go_of_keys_and_buttons() {
        let mut s = InputState::default();
        run(
            &mut s,
            &[
                InputEvent::Key {
                    keysym: 0xFFE3,
                    down: true,
                },
                InputEvent::Key {
                    keysym: 0x61,
                    down: true,
                },
                InputEvent::Key {
                    keysym: 0x61,
                    down: false,
                },
                InputEvent::MouseButton {
                    button: 0,
                    down: true,
                },
            ],
        );
        let out = run(&mut s, &[InputEvent::ReleaseAll]);
        // KeyEvent up for Control_L, then a pointer event with no buttons.
        assert_eq!(&out[..8], &[4, 0, 0, 0, 0, 0, 0xFF, 0xE3]);
        assert_eq!(&out[8..10], &[5, 0]);
        assert!(run(&mut s, &[InputEvent::ReleaseAll]).is_empty());
    }
}
