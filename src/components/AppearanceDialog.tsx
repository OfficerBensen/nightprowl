import { useId } from "react";
import { useModalFocus } from "../lib/modalFocus";
import {
  ACCENTS,
  DARK_PALETTES,
  LIGHT_PALETTES,
  TERMINAL_FONT,
  UI_FONT,
  resetAppearance,
  stepFontSize,
  updateAppearance,
  useAppearance,
  type CursorStyle,
  type DarkPalette,
  type LightPalette,
  type Mode,
} from "../lib/appearance";
import { MinusIcon, PlusIcon } from "./icons";

const MODES: { value: Mode; label: string }[] = [
  { value: "system", label: "Match system" },
  { value: "light", label: "Light" },
  { value: "dark", label: "Dark" },
];

const CURSORS: Record<CursorStyle, string> = { block: "Block", bar: "Bar", underline: "Underline" };

/** Light/dark mode, palettes, accent color and text sizes. Changes apply at once and are saved. */
export function AppearanceDialog({ onClose }: { onClose: () => void }) {
  const trap = useModalFocus();
  const { settings, dark } = useAppearance();
  const customId = useId();
  const presetAccent = ACCENTS.some((a) => a.color === settings.accent);

  return (
    <div
      className="overlay overlay-window"
      role="dialog"
      aria-modal="true" ref={trap}
      aria-labelledby="appearance-title"
      onKeyDown={(e) => {
        if (e.key === "Escape") onClose();
      }}
    >
      <div className="dialog appearance">
        <h3 id="appearance-title">Appearance</h3>

        <fieldset className="appearance-row">
          <legend>Mode</legend>
          <div className="segmented" role="radiogroup" aria-label="Mode">
            {MODES.map((m) => (
              <button
                key={m.value}
                type="button"
                role="radio"
                aria-checked={settings.mode === m.value}
                onClick={() => updateAppearance({ mode: m.value })}
              >
                {m.label}
              </button>
            ))}
          </div>
          {settings.mode === "system" && <span className="hint">Now {dark ? "dark" : "light"}</span>}
        </fieldset>

        <div className="appearance-grid">
          <label>
            Dark theme
            <select
              value={settings.darkPalette}
              onChange={(e) => updateAppearance({ darkPalette: e.target.value as DarkPalette, mode: settings.mode === "light" ? "dark" : settings.mode })}
            >
              {Object.entries(DARK_PALETTES).map(([k, p]) => (
                <option key={k} value={k}>
                  {p.name}
                </option>
              ))}
            </select>
          </label>
          <label>
            Light theme
            <select
              value={settings.lightPalette}
              onChange={(e) => updateAppearance({ lightPalette: e.target.value as LightPalette, mode: settings.mode === "dark" ? "light" : settings.mode })}
            >
              {Object.entries(LIGHT_PALETTES).map(([k, p]) => (
                <option key={k} value={k}>
                  {p.name}
                </option>
              ))}
            </select>
          </label>
        </div>

        <fieldset className="appearance-row">
          <legend>Highlight color</legend>
          <div className="swatches" role="radiogroup" aria-label="Highlight color">
            {ACCENTS.map((a) => (
              <button
                key={a.color}
                type="button"
                role="radio"
                className="swatch"
                aria-checked={settings.accent === a.color}
                aria-label={a.name}
                title={a.name}
                style={{ background: a.color }}
                onClick={() => updateAppearance({ accent: a.color })}
              />
            ))}
            <label className={`swatch swatch-custom ${presetAccent ? "" : "checked"}`} htmlFor={customId} title="Custom color">
              <input
                id={customId}
                type="color"
                aria-label="Custom highlight color"
                value={settings.accent}
                onChange={(e) => updateAppearance({ accent: e.target.value })}
              />
            </label>
          </div>
        </fieldset>

        <div className="appearance-grid">
          <SizeStepper
            label="Window text"
            value={settings.uiFontSize}
            range={UI_FONT}
            onStep={(d) => stepFontSize("ui", d)}
          />
          <SizeStepper
            label="Terminal text"
            value={settings.terminalFontSize}
            range={TERMINAL_FONT}
            onStep={(d) => stepFontSize("terminal", d)}
          />
          <label>
            Terminal cursor
            <select value={settings.cursorStyle} onChange={(e) => updateAppearance({ cursorStyle: e.target.value as CursorStyle })}>
              {Object.entries(CURSORS).map(([k, label]) => (
                <option key={k} value={k}>
                  {label}
                </option>
              ))}
            </select>
          </label>
          <label className="check appearance-blink">
            <input
              type="checkbox"
              checked={settings.cursorBlink}
              onChange={(e) => updateAppearance({ cursorBlink: e.target.checked })}
            />
            Blinking cursor
          </label>
        </div>

        <p className="hint">
          Shortcuts: Ctrl + and Ctrl − make the window text larger or smaller, Ctrl 0 resets it. In a terminal they change
          the terminal text instead.
        </p>

        <div className="editor-foot">
          <button type="button" onClick={resetAppearance}>
            Reset to defaults
          </button>
          <span className="spacer" />
          <button type="button" className="primary" autoFocus onClick={onClose}>
            Done
          </button>
        </div>
      </div>
    </div>
  );
}

function SizeStepper(props: {
  label: string;
  value: number;
  range: { min: number; max: number; default: number };
  onStep: (delta: number) => void;
}) {
  const { label, value, range, onStep } = props;
  return (
    <div className="stepper-field">
      <span>{label}</span>
      <div className="stepper" role="group" aria-label={label}>
        <button type="button" aria-label={`Smaller ${label.toLowerCase()}`} disabled={value <= range.min} onClick={() => onStep(-1)}>
          <MinusIcon size={1} />
        </button>
        <output aria-live="polite">{value} px</output>
        <button type="button" aria-label={`Larger ${label.toLowerCase()}`} disabled={value >= range.max} onClick={() => onStep(1)}>
          <PlusIcon size={1} />
        </button>
        <button type="button" className="link" disabled={value === range.default} onClick={() => onStep(0)}>
          Reset
        </button>
      </div>
    </div>
  );
}
