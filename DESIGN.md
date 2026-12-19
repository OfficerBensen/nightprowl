---
name: Nightprowl
description: A local-only remote-connection manager for SSH, SFTP, RDP and VNC, built for an all-day shift.
colors:
  accent-amber: "#ffc430"
  accent-amber-hover: "#ffd05a"
  on-accent: "#111318"
  midnight-bg: "#0b0e15"
  midnight-panel: "#121621"
  midnight-panel-raised: "#171c29"
  midnight-field: "#0d111a"
  midnight-border: "#242a3a"
  midnight-border-hover: "#3a4256"
  midnight-field-border: "#636773"
  midnight-hover: "#1d2333"
  midnight-selected: "#252c3f"
  midnight-text: "#d7dae0"
  midnight-muted: "#8a91a3"
  remote-desktop-black: "#080a10"
  status-ok: "#4fd18b"
  status-ok-bg: "#1d3328"
  status-warn: "#ffb347"
  status-warn-bg: "#2a1f14"
  status-warn-border: "#5c3f22"
  status-danger: "#ff6b6b"
  status-danger-bg: "#3a1a1d"
  status-danger-text: "#ffb3b3"
  status-info: "#7fb4ff"
  status-info-bg: "#1e2a3d"
  broadcast-violet: "#c3a3ff"
  broadcast-violet-bg: "#2c2140"
  paper-bg: "#ffffff"
  paper-panel: "#f5f6f8"
  paper-border: "#d9dce3"
  paper-text: "#1d2129"
  paper-muted: "#5f6674"
typography:
  display:
    fontFamily: "Segoe UI, system-ui, -apple-system, Roboto, sans-serif"
    fontSize: "2.3077rem"
    fontWeight: 700
    letterSpacing: "0.5px"
  headline:
    fontFamily: "Segoe UI, system-ui, -apple-system, Roboto, sans-serif"
    fontSize: "1.3077rem"
    fontWeight: 600
  title:
    fontFamily: "Segoe UI, system-ui, -apple-system, Roboto, sans-serif"
    fontSize: "1.1538rem"
    fontWeight: 600
  lead:
    fontFamily: "Segoe UI, system-ui, -apple-system, Roboto, sans-serif"
    fontSize: "1.0769rem"
    fontWeight: 400
    lineHeight: 1.5
  body:
    fontFamily: "Segoe UI, system-ui, -apple-system, Roboto, sans-serif"
    fontSize: "1rem"
    fontWeight: 400
    lineHeight: 1.5
  label:
    fontFamily: "Segoe UI, system-ui, -apple-system, Roboto, sans-serif"
    fontSize: "0.9231rem"
    fontWeight: 400
  tag:
    fontFamily: "Segoe UI, system-ui, -apple-system, Roboto, sans-serif"
    fontSize: "0.8462rem"
    fontWeight: 700
    letterSpacing: "0.4px"
  group-heading:
    fontFamily: "Segoe UI, system-ui, -apple-system, Roboto, sans-serif"
    fontSize: "0.8462rem"
    fontWeight: 400
    letterSpacing: "0.6px"
  mono:
    fontFamily: "Cascadia Mono, Consolas, Menlo, monospace"
    fontSize: "0.9231rem"
    fontWeight: 400
rounded:
  tag: "4px"
  control: "6px"
  group: "8px"
  menu: "10px"
  dialog: "12px"
  dot: "50%"
spacing:
  xs: "4px"
  sm: "6px"
  md: "10px"
  lg: "12px"
  xl: "16px"
  editor: "20px 24px"
components:
  button:
    backgroundColor: "{colors.midnight-panel-raised}"
    textColor: "{colors.midnight-text}"
    rounded: "{rounded.control}"
    padding: "5px 10px"
  button-hover:
    backgroundColor: "{colors.midnight-hover}"
  button-primary:
    backgroundColor: "{colors.accent-amber}"
    textColor: "{colors.on-accent}"
    rounded: "{rounded.control}"
    padding: "5px 10px"
  button-primary-hover:
    backgroundColor: "{colors.accent-amber-hover}"
  button-danger:
    backgroundColor: "{colors.status-danger-bg}"
    textColor: "{colors.status-danger-text}"
    rounded: "{rounded.control}"
    padding: "5px 10px"
  input:
    backgroundColor: "{colors.midnight-field}"
    textColor: "{colors.midnight-text}"
    rounded: "{rounded.control}"
    padding: "6px 8px"
  protocol-tag-ssh:
    backgroundColor: "{colors.status-info-bg}"
    textColor: "{colors.status-info}"
    typography: "{typography.tag}"
    rounded: "{rounded.tag}"
    padding: "2px 4px"
  protocol-tag-rdp:
    backgroundColor: "{colors.broadcast-violet-bg}"
    textColor: "{colors.broadcast-violet}"
    typography: "{typography.tag}"
    rounded: "{rounded.tag}"
    padding: "2px 4px"
  badge-legacy:
    backgroundColor: "{colors.status-warn-bg}"
    textColor: "{colors.status-warn}"
    typography: "{typography.tag}"
    rounded: "{rounded.tag}"
    padding: "2px 5px"
  tab:
    textColor: "{colors.midnight-muted}"
    height: "36px"
    width: "220px"
  tab-active:
    backgroundColor: "{colors.midnight-bg}"
    textColor: "{colors.midnight-text}"
  dialog:
    backgroundColor: "{colors.midnight-panel}"
    rounded: "{rounded.dialog}"
    padding: "18px 20px"
---

# Design System: Nightprowl

## Overview

**Creative North Star: "The Eyes in the Dark"**

The logo is two amber cat eyes on a midnight square, and the interface is built the same way: almost everything recedes into layered navy, and the one warm colour appears only where the eye should land. A primary button, the active tab's top edge, the focused pane, a directory in the file list, a progress bar. Everything else is quiet tone on tone, so that after eight hours of open sessions the window still feels calm and the next action is still obvious.

This is a tool, not a showcase. Density is high, chrome is thin, and the sessions themselves (terminal text, remote desktops, file lists) own the space. Status colour carries meaning, never decoration: green is connected or done, orange is a warning or a legacy choice, red is an error or a danger, blue and violet tell protocols and broadcast apart. The user can change mode, palette, accent and text size, so the system is written in roles, never in fixed pixels or a fixed hue.

It is never a SaaS dashboard (no gradient cards, big rounded tiles or marketing gloss inside the app) and never busy enterprise software (no ribbons, nested panel stacks or chrome that crowds out the sessions).

**Key Characteristics:**
- One accent, from the logo, used sparingly as the point of attention.
- Flat tonal layers separated by 1px borders; shadows only on things that float.
- Dense rows, small radii, system fonts, monospace for anything technical.
- Status colour is semantic and always paired with words.
- Every value is a role variable so user palettes, accents and text sizes all hold.

## Colors

A cool, low-chroma navy stack with a single warm amber light and a small semantic status set; light palettes mirror the same roles.

### Primary
- **Cat-Eye Amber** (#ffc430): the accent, taken from the logo. Primary buttons, the active tab and focused pane's 2px top edge, selected segmented options, resizer and divider highlight while dragging, directory icons, progress bars, the terminal cursor. The user may pick another accent; it always fills this role.
- **Amber Glow** (#ffd05a): hover for accent fills, mixed 14% toward white in dark mode (toward black in light).
- **Accent text** (computed): the accent moved toward white or black until it reaches 4.5:1 on the background; used for links, focus rings, fingerprints and any accent-coloured text.
- **On Accent** (#111318 or #ffffff): text on an accent fill, whichever has the higher contrast.

### Neutral
- **Midnight** (#0b0e15): window and terminal background; the active tab shares it so it reads as the open page.
- **Midnight Panel** (#121621): sidebar, app bar, tab bar, session bar, dialogs, file panel.
- **Raised Panel** (#171c29): plain buttons, status line, info panel, sticky table headers.
- **Field** (#0d111a): inputs and segmented-control troughs, a step darker than the panel.
- **Border** (#242a3a) and **Border Hover** (#3a4256): every divider and button outline.
- **Field Border** (#636773 in Midnight): text fields and selects only. `--field-border` is computed per palette, the border moved until it reaches 3:1 on every surface, so a field's edge is always visible.
- **Hover** (#1d2333) and **Selected** (#252c3f): row and control states.
- **Starlight Text** (#d7dae0) and **Dusk Muted** (#8a91a3): body text and secondary text (labels, hints, subtitles, inactive tabs).
- **Remote Black** (#080a10): behind a remote desktop's canvas.
- Other palettes fill the same roles: Graphite and Black (dark), Paper and Mist (light).

### Status
- **Connected Green** (#4fd18b on #1d3328; #15703d on #e2f4ea in light palettes): connected dot (with a soft glow), FIPS badge, SFTP tag, finished transfers.
- **Warning Orange** (#ffb347 on #2a1f14, border #5c3f22): warnings, legacy and "Not encrypted" badges, VNC tag, the reconnect countdown, connecting dots.
- **Danger Red** (#ff6b6b, fill #3a1a1d, text #ffb3b3): errors, danger buttons and the border and title of a danger dialog.
- **Signal Blue** (#7fb4ff on #1e2a3d): SSH tag, symlinks.
- **Broadcast Violet** (#c3a3ff on #2c2140): RDP tag, and the broadcast banner, tab icon and 2px terminal frame.

### Named Rules
**The One Light Rule.** The accent marks the single place to look or the one active thing. If two accent fills compete in one view, one of them is wrong.

**The Meaning Before Colour Rule.** Status colours appear only with words or a familiar shape (badge text, banner text, a dot beside a label); a colour alone never carries a security state.

## Typography

**UI Font:** the operating system's own (Segoe UI, system-ui, -apple-system, Roboto, sans-serif), so the app feels at home on each OS.
**Mono Font:** Cascadia Mono, Consolas, Menlo, monospace, for terminals, paths, fingerprints, algorithm names, snippets and key hints.

All sizes are rem against the user's window text size (`--ui-font-size`, 13px by default, 10 to 22px); the terminal has its own size (14px default). Body text sits below the usual 16px web floor on purpose: this is a dense all-day tool and the user sets the size. Every font size in the CSS is one of the role variables below (`--text-tag` to `--text-display`); only Unicode glyph icons (+, ×, carets) keep their own optical sizes. Never set a pixel font size or a new rem step.

### Hierarchy
- **Display** (`--text-display`, 700, 2.3077rem, 0.5px tracking): the app name on the start page only.
- **Headline** (`--text-headline`, 600, 1.3077rem): editor page headings and the wordmark (700).
- **Title** (`--text-title`, 600, 1.1538rem): dialog headings; the quick-connect input uses the same size.
- **Lead** (`--text-lead`, 400, 1.0769rem, 1.5 line-height): the start page's line and tips, held to 68ch with space between tips rather than inside them.
- **Body** (`--text-body`, 400, 1rem, 1.5 line-height in dialogs): everything else, inputs, toolbar links and fingerprints included.
- **Label / small** (`--text-small`, 400, 0.9231rem, usually muted): field labels, legends, hints (75ch at most), secondary lines, dense tables (file list, session info), transfer details, inline mono code.
- **Group heading** (`--text-tag`, 400, uppercase, 0.6px tracking, muted): folder names in the connection tree.
- **Tag** (`--text-tag`, 700, 0.8462rem, 0.3 to 0.4px tracking, badges uppercase): protocol tags, security badges, kbd hints, counts, transfer states.

Headings take one weight, 600; 700 is kept for the display name, the wordmark and tags. Headings use `text-wrap: balance` and prose `text-wrap: pretty`.

Numbers that change in place (countdowns, zoom level, file sizes, steppers) use tabular figures.

## Layout

A fixed grid shell: app bar across the top, resizable connection list on the left (22.75rem default, the width remembered), workspace on the right holding the tab bar, the panes, and the transfers bar at the bottom. Tabs hold split panes placed with absolute positions so a split never remounts its neighbours; dividers are 7px hit areas drawn as 1px lines that turn accent while dragged.

Density is tight and consistent: controls pad 5px 10px, rows 6px, bars 6px 10px or 6px 12px, gaps of 6 to 12px, editor pages 20px 24px with a 720px measure in a two-column field grid. Dialogs are at most 560px wide (larger managers up to 900px) and stop 32px from the window edges. Session bars respond to their own pane width with container queries (at 760px badges hide, at 600px the bar wraps and status text goes first), not to the window.

## Elevation & Depth

Flat, with tonal layers. Depth comes from the panel stack (background, panel, raised panel, field) and 1px borders; nothing in the main layout casts a shadow.

### Shadow Vocabulary
- **Dialog** (`0 20px 60px var(--shadow)`): modal dialogs over a dimmed overlay (`--overlay`).
- **Menu** (`0 14px 40px var(--shadow)`): floating menus such as the snippet picker.
- **Pop-out bar** (`0 2px 8px rgb(0 0 0 / .35)`): the full-screen desktop toolbar while it is slid in.
- **Accent edge** (`inset 0 2px 0 var(--accent)`): the active tab and the focused pane's bar; an inset line, not a lift.
- **Connected glow** (`0 0 6px var(--ok)`): the connected status dot, the eyes' glow in miniature.

### Named Rules
**The Only Floating Things Rule.** Shadows belong to what floats over the work (dialogs, menus, the slid-in full-screen bar). Panels, cards, rows and tabs stay flat.

## Shapes

Small, quiet curves. Tags and kbd hints 4px, controls and rows 6px, grouped fieldsets 8px, floating menus 10px, dialogs 12px; status dots and accent swatches are circles. Joined controls (the zoom group) square off their inner corners. Tabs have no radius at all, separated by 1px borders. Borders are always 1px; 2px is reserved for focus rings, the accent edge and the broadcast frame.

## Components

### Buttons
Plain and compact. A raised-panel fill with a 1px border, 6px radius and 5px 10px padding; hover lightens the fill and the border. **Primary** fills with the accent, On Accent text at 600. **Danger** uses the danger fill, danger border and pale red text. **Link** buttons are bare muted text that turns accent on hover. **Icon** buttons are bare muted glyphs that brighten to text colour. Disabled is 45% opacity. Focus is a 2px accent-text outline, 1px offset, on every control.

### Inputs
Field-coloured, 1px Field Border, 6px radius, 6px 8px padding, full width. Focus swaps the border to accent text rather than adding a ring. Labels sit above in Label style; hints below in muted Label. Placeholders use the muted colour, never the browser grey.

### Navigation: tabs and bars
The tab bar is a strip of bordered cells (36px tall, at most 220px wide) with a status dot, the label and a close glyph. The active tab takes the window background and the 2px accent top edge, so it joins the page beneath it. The app bar is a row of link buttons beside the logo mark, with icon buttons at the far end. Link buttons that do not fit (a large text size or a narrow window) move, from the end, into a More menu (a panel-coloured list with the floating shadow, opening under More), so no tool is ever clipped.

### Connection tree rows
Each row is a protocol tag, the name with a muted host line beneath, and a "go" glyph that appears in accent on hover or selection. Folder headings are uppercase muted group headings with a caret and count.

### Protocol tags and badges
Small 700-weight pills on a tinted fill: SSH blue, SFTP green, RDP violet, VNC orange. Security badges (FIPS green; Legacy, No NLA, Not encrypted in orange) are the same shape, uppercase.

### Banners
Full-width strips under the session bar with tinted fill and a bottom border in the same hue: warnings and the reconnect countdown in orange, broadcast in violet, each with its text first and a small button at the end.

### Dialogs
Panel-coloured, 1px border, 12px radius, 18px 20px padding, the Dialog shadow over a dimmed overlay. A danger dialog (key changed) turns its border and title red. Fingerprints and paths are set in mono, fingerprints in accent text.

### Signature: the status dot
An 8px mark on every tab whose shape and colour both carry the state: a grey dot when closed, an orange open ring while connecting, checking the host key or signing in, a red diamond on error, and a green dot with a 6px glow when connected. It is the cat's eye at the scale of a tab. The state is also in words in the tab's accessible name and tooltip.

## Do's and Don'ts

### Do:
- **Do** use the CSS role variables (`--accent`, `--accent-text`, `--panel`, `--muted`, `--warn` and the rest) for every colour, so all five palettes and any accent keep working.
- **Do** keep the accent for the one active or primary thing in a view: a primary button, the active tab edge, the focused pane, progress.
- **Do** use `--accent-text`, never `--accent`, for accent-coloured text and focus rings, so they stay at 4.5:1 on every background.
- **Do** set font sizes in rem against `--ui-font-size` and use tabular figures for changing numbers.
- **Do** pair every status colour with words, and show a visible badge or banner for every legacy, unencrypted or TLS-only choice.
- **Do** keep 1px borders and tonal layers for structure, with shadows only on dialogs, menus and the full-screen bar.
- **Do** honour `prefers-reduced-motion`; motion stays short (150ms) and functional.

### Don't:
- **Don't** turn the app into a SaaS dashboard: no gradient cards, large rounded tiles, hero illustrations or marketing gloss inside the app.
- **Don't** build busy enterprise chrome: no ribbons, nested panel stacks or toolbars that crowd out the sessions.
- **Don't** hard-code hex values or pixel font sizes in components.
- **Don't** use a status colour as decoration, or as the only signal of a security state.
- **Don't** add shadows to panels, rows or tabs, or radii above 12px.
- **Don't** use the accent for a second competing highlight in the same view.
