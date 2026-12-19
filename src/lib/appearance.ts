/**
 * Appearance: light/dark mode (following the system by default), a color palette per mode, the accent color, and
 * text sizes for the window and the terminal. Stored in localStorage (nothing in it is secret) and applied as CSS
 * variables on <html>, so the UI and the xterm theme come from the same values.
 */
import { useSyncExternalStore } from "react";
import type { ITheme } from "@xterm/xterm";

export type Mode = "system" | "light" | "dark";
export type DarkPalette = "midnight" | "graphite" | "black";
export type LightPalette = "paper" | "mist";
export type CursorStyle = "block" | "bar" | "underline";

export interface Appearance {
  mode: Mode;
  darkPalette: DarkPalette;
  lightPalette: LightPalette;
  /** #rrggbb */
  accent: string;
  uiFontSize: number;
  terminalFontSize: number;
  cursorStyle: CursorStyle;
  cursorBlink: boolean;
}

export const UI_FONT = { min: 10, max: 22, default: 13 };
export const TERMINAL_FONT = { min: 8, max: 36, default: 14 };

export const DEFAULTS: Appearance = {
  mode: "system",
  darkPalette: "midnight",
  lightPalette: "paper",
  accent: "#ffc430",
  uiFontSize: UI_FONT.default,
  terminalFontSize: TERMINAL_FONT.default,
  cursorStyle: "block",
  cursorBlink: true,
};

export const ACCENTS: { name: string; color: string }[] = [
  { name: "Amber", color: "#ffc430" },
  { name: "Orange", color: "#ff8a3d" },
  { name: "Rose", color: "#f2617a" },
  { name: "Violet", color: "#9b7bff" },
  { name: "Blue", color: "#4c8dff" },
  { name: "Teal", color: "#2bb5a0" },
  { name: "Green", color: "#3fb950" },
];

/** Colors every palette sets; each is the CSS variable `--<key>` (camelCase becomes kebab-case). */
interface Palette {
  bg: string;
  panel: string;
  panel2: string;
  border: string;
  borderHover: string;
  text: string;
  muted: string;
  field: string;
  hover: string;
  selected: string;
  scrollbar: string;
  rowBorder: string;
  rowHover: string;
  track: string;
  fileIcon: string;
  overlay: string;
  shadow: string;
  danger: string;
  dangerBg: string;
  dangerBgHover: string;
  dangerText: string;
  ok: string;
  okBg: string;
  warn: string;
  warnBg: string;
  warnBorder: string;
  warnTagBg: string;
  info: string;
  infoBg: string;
  violet: string;
  violetBg: string;
  desktop: string;
}

const DARK_STATUS = {
  overlay: "rgb(4 6 10 / .72)",
  shadow: "rgb(0 0 0 / .6)",
  danger: "#ff6b6b",
  dangerBg: "#3a1a1d",
  dangerBgHover: "#4a2024",
  dangerText: "#ffb3b3",
  ok: "#4fd18b",
  okBg: "#1d3328",
  warn: "#ffb347",
  warnBg: "#2a1f14",
  warnBorder: "#5c3f22",
  warnTagBg: "#3a2a17",
  info: "#7fb4ff",
  infoBg: "#1e2a3d",
  violet: "#c3a3ff",
  violetBg: "#2c2140",
  desktop: "#080a10",
};

const LIGHT_STATUS = {
  overlay: "rgb(20 24 32 / .35)",
  shadow: "rgb(20 24 32 / .18)",
  danger: "#c62828",
  dangerBg: "#fde8e8",
  dangerBgHover: "#fbd5d5",
  dangerText: "#a31515",
  // At least 4.5:1 on okBg and on every light panel (the SFTP tag and FIPS badge are small bold text).
  ok: "#15703d",
  okBg: "#e2f4ea",
  warn: "#9a5600",
  warnBg: "#fff4e5",
  warnBorder: "#f0c58a",
  warnTagBg: "#fdefdc",
  info: "#1f5fbf",
  infoBg: "#e3edfc",
  violet: "#6b3fc4",
  violetBg: "#eee6fb",
  desktop: "#2a2d34",
};

export const DARK_PALETTES: Record<DarkPalette, { name: string; colors: Palette }> = {
  midnight: {
    name: "Midnight",
    colors: {
      bg: "#0b0e15", panel: "#121621", panel2: "#171c29", border: "#242a3a", borderHover: "#3a4256",
      text: "#d7dae0", muted: "#8a91a3", field: "#0d111a", hover: "#1d2333", selected: "#252c3f",
      scrollbar: "#262d3f", rowBorder: "#161b27", rowHover: "#161c2a", track: "#1c2232", fileIcon: "#3a4256",
      ...DARK_STATUS,
    },
  },
  graphite: {
    name: "Graphite",
    colors: {
      bg: "#161618", panel: "#1e1e21", panel2: "#242428", border: "#333338", borderHover: "#4a4a52",
      text: "#e2e2e5", muted: "#9a9aa3", field: "#18181b", hover: "#2b2b30", selected: "#34343b",
      scrollbar: "#3a3a40", rowBorder: "#222226", rowHover: "#26262a", track: "#2a2a2f", fileIcon: "#4a4a52",
      ...DARK_STATUS,
      desktop: "#0e0e10",
    },
  },
  black: {
    name: "Black",
    colors: {
      bg: "#000000", panel: "#0a0a0c", panel2: "#111114", border: "#1f1f24", borderHover: "#34343c",
      text: "#dcdce0", muted: "#85858f", field: "#050506", hover: "#18181c", selected: "#222228",
      scrollbar: "#26262c", rowBorder: "#121215", rowHover: "#141418", track: "#17171b", fileIcon: "#34343c",
      ...DARK_STATUS,
      desktop: "#000000",
    },
  },
};

export const LIGHT_PALETTES: Record<LightPalette, { name: string; colors: Palette }> = {
  paper: {
    name: "Paper",
    colors: {
      bg: "#ffffff", panel: "#f5f6f8", panel2: "#eceef2", border: "#d9dce3", borderHover: "#b9bec9",
      text: "#1d2129", muted: "#5f6674", field: "#ffffff", hover: "#e4e7ec", selected: "#dde3ee",
      scrollbar: "#c5cad3", rowBorder: "#eceef2", rowHover: "#f0f2f6", track: "#e1e4ea", fileIcon: "#b4bac6",
      ...LIGHT_STATUS,
    },
  },
  mist: {
    name: "Mist",
    colors: {
      bg: "#f3f5f9", panel: "#e8ecf2", panel2: "#dfe4ec", border: "#cbd2de", borderHover: "#a9b3c4",
      text: "#1b2230", muted: "#566072", field: "#ffffff", hover: "#d6dde8", selected: "#cdd7e6",
      scrollbar: "#b8c1cf", rowBorder: "#dde2ea", rowHover: "#e6eaf1", track: "#d3d9e3", fileIcon: "#a9b3c4",
      ...LIGHT_STATUS,
    },
  },
};

/** ANSI colors that stay readable on a light background (the xterm defaults are made for dark ones). */
const LIGHT_ANSI: ITheme = {
  black: "#1d2129", red: "#c62828", green: "#1b7f3b", yellow: "#8a6100",
  blue: "#1f5fbf", magenta: "#8e3fb5", cyan: "#0f7c8c", white: "#6b7280",
  brightBlack: "#5f6674", brightRed: "#d93c3c", brightGreen: "#22943f", brightYellow: "#a27200",
  brightBlue: "#3470d6", brightMagenta: "#a04ccc", brightCyan: "#138a9b", brightWhite: "#8b93a1",
};

// ---------- color math ----------

type Rgb = [number, number, number];

function parseHex(hex: string): Rgb | null {
  const m = /^#([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m?.[1]) return null;
  const n = parseInt(m[1], 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

const toHex = (c: Rgb) => "#" + c.map((v) => Math.round(Math.min(255, Math.max(0, v))).toString(16).padStart(2, "0")).join("");

const mix = (a: Rgb, b: Rgb, t: number): Rgb => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];

function luminance([r, g, b]: Rgb): number {
  const lin = (v: number) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

function contrast(a: Rgb, b: Rgb): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
  return (hi + 0.05) / (lo + 0.05);
}

/** Moves `color` toward black or white until it reaches `ratio` against `bg`. */
function withContrast(color: Rgb, bg: Rgb, ratio: number, dark: boolean): Rgb {
  const target: Rgb = dark ? [255, 255, 255] : [0, 0, 0];
  for (let t = 0; t <= 1; t += 0.05) {
    const c = mix(color, target, t);
    if (contrast(c, bg) >= ratio) return c;
  }
  return target;
}

export function isHexColor(s: string): boolean {
  return parseHex(s) !== null;
}

// ---------- store ----------

const STORAGE_KEY = "nightprowl.appearance";
const listeners = new Set<() => void>();
const darkQuery = typeof window !== "undefined" ? window.matchMedia("(prefers-color-scheme: dark)") : null;

const clamp = (n: unknown, r: { min: number; max: number; default: number }) =>
  typeof n === "number" && Number.isFinite(n) ? Math.min(r.max, Math.max(r.min, Math.round(n))) : r.default;

function oneOf<T extends string>(v: unknown, allowed: readonly T[], fallback: T): T {
  return allowed.includes(v as T) ? (v as T) : fallback;
}

/** Validates stored or edited settings; anything unknown falls back to the default. */
function sanitize(raw: Partial<Record<keyof Appearance, unknown>>): Appearance {
  return {
    mode: oneOf(raw.mode, ["system", "light", "dark"], DEFAULTS.mode),
    darkPalette: oneOf(raw.darkPalette, Object.keys(DARK_PALETTES) as DarkPalette[], DEFAULTS.darkPalette),
    lightPalette: oneOf(raw.lightPalette, Object.keys(LIGHT_PALETTES) as LightPalette[], DEFAULTS.lightPalette),
    accent: typeof raw.accent === "string" && isHexColor(raw.accent) ? raw.accent.toLowerCase() : DEFAULTS.accent,
    uiFontSize: clamp(raw.uiFontSize, UI_FONT),
    terminalFontSize: clamp(raw.terminalFontSize, TERMINAL_FONT),
    cursorStyle: oneOf(raw.cursorStyle, ["block", "bar", "underline"], DEFAULTS.cursorStyle),
    cursorBlink: typeof raw.cursorBlink === "boolean" ? raw.cursorBlink : DEFAULTS.cursorBlink,
  };
}

function load(): Appearance {
  try {
    const text = localStorage.getItem(STORAGE_KEY);
    return sanitize(text ? (JSON.parse(text) as Partial<Record<keyof Appearance, unknown>>) : {});
  } catch {
    return { ...DEFAULTS };
  }
}

/** What the settings resolve to right now (the system mode included). */
export interface ResolvedAppearance {
  settings: Appearance;
  dark: boolean;
  colors: Palette;
  accent: string;
  /** The accent where it is used as text: adjusted to stay readable on the background. */
  accentText: string;
}

function resolve(settings: Appearance): ResolvedAppearance {
  const dark = settings.mode === "dark" || (settings.mode === "system" && (darkQuery?.matches ?? true));
  const colors = dark ? DARK_PALETTES[settings.darkPalette].colors : LIGHT_PALETTES[settings.lightPalette].colors;
  const accent = parseHex(settings.accent) ?? [255, 196, 48];
  const bg = parseHex(colors.bg) ?? [0, 0, 0];
  return {
    settings,
    dark,
    colors,
    accent: toHex(accent),
    accentText: toHex(withContrast(accent, bg, 4.5, dark)),
  };
}

let current = resolve(load());

/**
 * The outline of text fields and selects: the palette's border, moved toward white (dark) or black (light) until it
 * reaches 3:1 against every surface a field sits on, so the field's edge is visible (WCAG 1.4.11). Each step away
 * from the surfaces only raises the contrast, so meeting the last one keeps the earlier ones met.
 */
function fieldBorder(r: ResolvedAppearance): string {
  let c = parseHex(r.colors.border) ?? [128, 128, 128];
  for (const surface of [r.colors.bg, r.colors.panel, r.colors.panel2, r.colors.field]) {
    c = withContrast(c, parseHex(surface) ?? [0, 0, 0], 3, r.dark);
  }
  return toHex(c);
}

const kebab = (k: string) => k.replace(/[A-Z]/g, (m) => `-${m.toLowerCase()}`);

function apply(r: ResolvedAppearance) {
  const root = document.documentElement;
  const s = root.style;
  for (const [k, v] of Object.entries(r.colors)) s.setProperty(`--${kebab(k)}`, v);
  const accent = parseHex(r.accent) ?? [255, 196, 48];
  const [ar, ag, ab] = accent.map(Math.round);
  s.setProperty("--accent", r.accent);
  s.setProperty("--accent-hover", toHex(mix(accent, r.dark ? [255, 255, 255] : [0, 0, 0], 0.14)));
  s.setProperty("--accent-dim", `rgb(${ar} ${ag} ${ab} / ${r.dark ? 0.14 : 0.18})`);
  s.setProperty("--accent-text", r.accentText);
  // Text on an accent-colored background (primary buttons).
  s.setProperty("--on-accent", contrast(accent, [17, 19, 24]) >= contrast(accent, [255, 255, 255]) ? "#111318" : "#ffffff");
  s.setProperty("--field-border", fieldBorder(r));
  s.setProperty("--ui-font-size", `${r.settings.uiFontSize}px`);
  s.colorScheme = r.dark ? "dark" : "light";
  root.dataset.theme = r.dark ? "dark" : "light";
}

function emit() {
  apply(current);
  for (const l of listeners) l();
}

darkQuery?.addEventListener("change", () => {
  if (current.settings.mode === "system") {
    current = resolve(current.settings);
    emit();
  }
});

// Another window of the app changed the settings.
window.addEventListener("storage", (e) => {
  if (e.key === STORAGE_KEY) {
    current = resolve(load());
    emit();
  }
});

if (typeof document !== "undefined") apply(current);

export function getAppearance(): ResolvedAppearance {
  return current;
}

export function updateAppearance(change: Partial<Appearance> | ((a: Appearance) => Partial<Appearance>)) {
  const patch = typeof change === "function" ? change(current.settings) : change;
  const settings = sanitize({ ...current.settings, ...patch });
  current = resolve(settings);
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(settings));
  } catch {
    // Storage may be unavailable; the change still applies to this window.
  }
  emit();
}

export function resetAppearance() {
  updateAppearance({ ...DEFAULTS });
}

/** Steps a text size by `delta` (0 resets it). */
export function stepFontSize(which: "ui" | "terminal", delta: number) {
  updateAppearance((a) =>
    which === "ui"
      ? { uiFontSize: delta === 0 ? UI_FONT.default : a.uiFontSize + delta }
      : { terminalFontSize: delta === 0 ? TERMINAL_FONT.default : a.terminalFontSize + delta },
  );
}

/** Maps a keydown to a text-size step: Ctrl/Cmd with +, - or 0. */
export function fontSizeKey(e: KeyboardEvent): number | null {
  if (!(e.ctrlKey || e.metaKey) || e.altKey) return null;
  if (e.key === "=" || e.key === "+" || e.code === "NumpadAdd") return 1;
  if (e.key === "-" || e.key === "_" || e.code === "NumpadSubtract") return -1;
  if (e.key === "0" || e.code === "Numpad0") return 0;
  return null;
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useAppearance(): ResolvedAppearance {
  return useSyncExternalStore(subscribe, getAppearance);
}

/** The xterm theme for the current appearance. */
export function terminalTheme(r: ResolvedAppearance): ITheme {
  const accent = parseHex(r.accent) ?? [255, 196, 48];
  const [ar, ag, ab] = accent.map(Math.round);
  return {
    ...(r.dark ? {} : LIGHT_ANSI),
    background: r.colors.bg,
    foreground: r.colors.text,
    cursor: r.dark ? r.accent : r.accentText,
    cursorAccent: r.colors.bg,
    selectionBackground: `rgba(${ar}, ${ag}, ${ab}, ${r.dark ? 0.28 : 0.3})`,
  };
}
