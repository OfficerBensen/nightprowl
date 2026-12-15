/** `KeyboardEvent` → X11 keysym, as VNC expects. Characters come from `key`, so the local
 * keyboard layout decides them (unlike RDP, which sends physical scancodes). */

/** Non-character keys by `KeyboardEvent.key`. */
const NAMED: Readonly<Record<string, number>> = {
  Backspace: 0xff08,
  Tab: 0xff09,
  Enter: 0xff0d,
  Pause: 0xff13,
  ScrollLock: 0xff14,
  Escape: 0xff1b,
  Delete: 0xffff,
  Home: 0xff50,
  ArrowLeft: 0xff51,
  ArrowUp: 0xff52,
  ArrowRight: 0xff53,
  ArrowDown: 0xff54,
  PageUp: 0xff55,
  PageDown: 0xff56,
  End: 0xff57,
  Insert: 0xff63,
  PrintScreen: 0xff61,
  ContextMenu: 0xff67,
  NumLock: 0xff7f,
  CapsLock: 0xffe5,
  AltGraph: 0xfe03,
  F1: 0xffbe,
  F2: 0xffbf,
  F3: 0xffc0,
  F4: 0xffc1,
  F5: 0xffc2,
  F6: 0xffc3,
  F7: 0xffc4,
  F8: 0xffc5,
  F9: 0xffc6,
  F10: 0xffc7,
  F11: 0xffc8,
  F12: 0xffc9,
};

/** Modifiers by `KeyboardEvent.code`, so left and right stay distinct. */
const MODIFIERS: Readonly<Record<string, number>> = {
  ShiftLeft: 0xffe1,
  ShiftRight: 0xffe2,
  ControlLeft: 0xffe3,
  ControlRight: 0xffe4,
  AltLeft: 0xffe9,
  AltRight: 0xffea,
  MetaLeft: 0xffeb,
  MetaRight: 0xffec,
};

/** Keypad keys by `code` when NumLock gives a character (KP_0…KP_9 etc.). */
const KEYPAD: Readonly<Record<string, number>> = {
  NumpadEnter: 0xff8d,
  NumpadMultiply: 0xffaa,
  NumpadAdd: 0xffab,
  NumpadSubtract: 0xffad,
  NumpadDecimal: 0xffae,
  NumpadDivide: 0xffaf,
};

export const KEYSYM_CONTROL_L = 0xffe3;
export const KEYSYM_ALT_L = 0xffe9;
export const KEYSYM_DELETE = 0xffff;
const KEYSYM_ISO_LEVEL3_SHIFT = 0xfe03;

/** The keysym for a key event, or null if it has none (dead keys, IME composition). */
export function keysymFor(e: { key: string; code: string }): number | null {
  const mod = MODIFIERS[e.code];
  if (mod !== undefined) {
    // AltGr on Windows layouts reports AltRight with key "AltGraph".
    return e.key === "AltGraph" ? KEYSYM_ISO_LEVEL3_SHIFT : mod;
  }
  const kp = KEYPAD[e.code];
  if (kp !== undefined) return kp;
  if (e.code.startsWith("Numpad") && /^[0-9]$/.test(e.key)) return 0xffb0 + Number(e.key);
  const named = NAMED[e.key];
  if (named !== undefined) return named;
  // A single character (one code point): Latin-1 maps directly, the rest to 0x01000000 + U.
  const [ch, ...rest] = [...e.key];
  if (ch === undefined || rest.length > 0) return null;
  const cp = ch.codePointAt(0) ?? 0;
  if (cp < 0x20 || cp === 0x7f) return null;
  return cp <= 0xff ? cp : 0x01000000 + cp;
}
