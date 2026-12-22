---
name: Nightprowl
description: A local-only remote-connection manager for SSH, SFTP, RDP, VNC, Telnet, serial, WSL and local shells, built for an all-day shift.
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
  graphite-bg: "#161618"
  graphite-panel: "#1e1e21"
  graphite-panel-raised: "#242428"
  graphite-field: "#18181b"
  graphite-border: "#333338"
  graphite-border-hover: "#4a4a52"
  graphite-field-border: "#6e6e71"
  graphite-hover: "#2b2b30"
  graphite-text: "#e2e2e5"
  graphite-muted: "#9a9aa3"
  black-bg: "#000000"
  black-panel: "#0a0a0c"
  black-panel-raised: "#111114"
  black-field: "#050506"
  black-border: "#1f1f24"
  black-border-hover: "#34343c"
  black-field-border: "#626266"
  black-hover: "#18181c"
  black-text: "#dcdce0"
  black-muted: "#85858f"
  paper-bg: "#ffffff"
  paper-panel: "#f5f6f8"
  paper-panel-raised: "#eceef2"
  paper-field: "#ffffff"
  paper-border: "#d9dce3"
  paper-border-hover: "#b9bec9"
  paper-field-border: "#86888c"
  paper-hover: "#e4e7ec"
  paper-text: "#1d2129"
  paper-muted: "#5f6674"
  mist-bg: "#f3f5f9"
  mist-panel: "#e8ecf2"
  mist-panel-raised: "#dfe4ec"
  mist-field: "#ffffff"
  mist-border: "#cbd2de"
  mist-border-hover: "#a9b3c4"
  mist-field-border: "#7d8289"
  mist-hover: "#d6dde8"
  mist-text: "#1b2230"
  mist-muted: "#566072"
  light-status-ok: "#15703d"
  light-status-ok-bg: "#e2f4ea"
  light-status-warn: "#9a5600"
  light-status-warn-bg: "#fff4e5"
  light-status-danger: "#c62828"
  light-status-danger-bg: "#fde8e8"
  light-status-info: "#1f5fbf"
  light-status-info-bg: "#e3edfc"
  light-broadcast-violet: "#6b3fc4"
  light-broadcast-violet-bg: "#eee6fb"
  accent-orange: "#ff8a3d"
  accent-rose: "#f2617a"
  accent-violet: "#9b7bff"
  accent-blue: "#4c8dff"
  accent-teal: "#2bb5a0"
  accent-green: "#3fb950"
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
  tab: "0"
  hairline: "1px"
  swatch: "2px"
  track: "3px"
  tag: "4px"
  segment: "5px"
  control: "6px"
  segmented: "7px"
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
- Remote Black (#080a10) is Midnight's; Graphite uses #0e0e10, Black #000000 and the light palettes #2a2d34.

### Palettes
The user picks one dark and one light palette; the system setting (or a forced mode) chooses between them. Every palette fills the same roles, so components never name a palette.

| Role | Midnight (dark, default) | Graphite (dark) | Black (dark) | Paper (light, default) | Mist (light) |
|---|---|---|---|---|---|
| Background | #0b0e15 | #161618 | #000000 | #ffffff | #f3f5f9 |
| Panel | #121621 | #1e1e21 | #0a0a0c | #f5f6f8 | #e8ecf2 |
| Raised panel | #171c29 | #242428 | #111114 | #eceef2 | #dfe4ec |
| Field | #0d111a | #18181b | #050506 | #ffffff | #ffffff |
| Border | #242a3a | #333338 | #1f1f24 | #d9dce3 | #cbd2de |
| Border hover | #3a4256 | #4a4a52 | #34343c | #b9bec9 | #a9b3c4 |
| Field border (computed) | #636773 | #6e6e71 | #626266 | #86888c | #7d8289 |
| Hover | #1d2333 | #2b2b30 | #18181c | #e4e7ec | #d6dde8 |
| Selected | #252c3f | #34343b | #222228 | #dde3ee | #cdd7e6 |
| Text | #d7dae0 | #e2e2e5 | #dcdce0 | #1d2129 | #1b2230 |
| Muted | #8a91a3 | #9a9aa3 | #85858f | #5f6674 | #566072 |

Graphite is a warm-neutral grey for people who find the navy too blue; Black is for OLED screens and dark rooms; Mist is a softer, tinted light mode for long daylight shifts. A new palette must define every role above, and its muted text must reach 4.5:1 on its panel.

### Accent Choices
Amber (#ffc430, default, the logo's eyes), Orange (#ff8a3d), Rose (#f2617a), Violet (#9b7bff), Blue (#4c8dff), Teal (#2bb5a0), Green (#3fb950). Whichever the user picks, accent text and On Accent are recomputed for contrast, so every accent is safe in both modes. Green and Violet sit near the Connected and Broadcast colours; they still work because status always comes with words or shapes.

### Status
- **Connected Green** (#4fd18b on #1d3328; #15703d on #e2f4ea in light palettes): connected dot (with a soft glow), FIPS badge, SFTP tag, finished transfers.
- **Warning Orange** (#ffb347 on #2a1f14, border #5c3f22): warnings, legacy and "Not encrypted" badges, VNC and Telnet tags, the reconnect countdown, connecting dots.
- **Danger Red** (#ff6b6b, fill #3a1a1d, text #ffb3b3): errors, danger buttons and the border and title of a danger dialog.
- **Signal Blue** (#7fb4ff on #1e2a3d): SSH tag, symlinks.
- **Broadcast Violet** (#c3a3ff on #2c2140): RDP tag, and the broadcast banner, tab icon and 2px terminal frame.

Light palettes darken the status set so small bold text still reaches 4.5:1: green #15703d on #e2f4ea, orange #9a5600 on #fff4e5, red #c62828 on #fde8e8 (text #a31515), blue #1f5fbf on #e3edfc, violet #6b3fc4 on #eee6fb.

### Named Rules
**The One Light Rule.** The accent marks the single place to look or the one active thing. If two accent fills compete in one view, one of them is wrong.

**The Meaning Before Colour Rule.** Status colours appear only with words or a familiar shape (badge text, banner text, a dot beside a label); a colour alone never carries a security state.

## Typography

**UI Font:** the operating system's own (Segoe UI, system-ui, -apple-system, Roboto, sans-serif), so the app feels at home on each OS.
**Mono Font:** Cascadia Mono, Consolas, Menlo, monospace, for terminals, paths, fingerprints, algorithm names, snippets and key hints.

All sizes are rem against the user's window text size (`--ui-font-size`, 13px by default, 10 to 22px); the terminal has its own size (14px default). Body text sits below the usual 16px web floor on purpose: this is a dense all-day tool and the user sets the size. Every font size in the CSS is one of the role variables below (`--text-tag` to `--text-display`). Never set a pixel font size or a new rem step.

### Scale
Seven steps, each one the eye can tell from its neighbours. Pixel sizes follow the window text size:

| Variable | rem | at 10px | at 13px (default) | at 22px |
|---|---|---|---|---|
| `--text-tag` | 0.8462 | 8.5 | 11 | 18.6 |
| `--text-small` | 0.9231 | 9.2 | 12 | 20.3 |
| `--text-body` | 1 | 10 | 13 | 22 |
| `--text-lead` | 1.0769 | 10.8 | 14 | 23.7 |
| `--text-title` | 1.1538 | 11.5 | 15 | 25.4 |
| `--text-headline` | 1.3077 | 13.1 | 17 | 28.8 |
| `--text-display` | 2.3077 | 23.1 | 30 | 50.8 |

Every font size is one of these seven; there are no literal font sizes. Icons are drawn, not typed (see Icons below), so they never need a size of their own.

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
- **Pop-out bar** (`0 2px 8px var(--shadow)`): the full-screen desktop toolbar while it is slid in.
- **Accent edge** (`inset 0 2px 0 var(--accent)`): the active tab and the focused pane's bar; an inset line, not a lift.
- **Connected glow** (`0 0 6px var(--ok)`): the connected status dot, the eyes' glow in miniature.

### Named Rules
**The Only Floating Things Rule.** Shadows belong to what floats over the work (dialogs, menus, the slid-in full-screen bar). Panels, cards, rows and tabs stay flat.

## Shapes

Small, quiet curves. Radius grows with the size of the thing and how far it floats:

| Token | Radius | Used for |
|---|---|---|
| tab | 0 | tabs, pane bars, inner corners of joined controls |
| hairline | 1px | the error status diamond |
| swatch | 2px | file-type squares in the file list |
| track | 3px | progress bar tracks |
| tag | 4px | protocol tags, badges, kbd hints |
| segment | 5px | options inside a segmented control, scrollbar thumbs |
| control | 6px | buttons, inputs, rows, icon buttons |
| segmented | 7px | the segmented control around its 5px options (inner radius plus its 2px padding) |
| group | 8px | grouped fieldsets (password, port forwarding) |
| menu | 10px | floating menus (the snippet picker, More) |
| dialog | 12px | modal dialogs, quick connect included |
| dot | 50% | status dots, accent swatches |

Joined controls (the zoom group) square off their inner corners. Tabs have no radius at all, separated by 1px borders. Don't add a radius outside this list; a nested shape takes its parent's radius minus the padding between them. Borders are always 1px; 2px is reserved for focus rings, the accent edge and the broadcast frame.

## Components

### Icons
Line icons drawn on a 16-unit grid with a 1.4 stroke and round ends (`components/icons.tsx`: close, plus, minus, play, arrow up, home, search, import, export, settings, known hosts, smart card, refresh, chevrons), matching the app bar's and sidebar's own icons. They are sized in em, so they follow the window text size, and always decorative: the button they sit in carries the name. Never use a Unicode glyph or emoji as an icon.

Text selection takes the accent at 32% over the surface, and text fields use the accent as their caret, so neither falls back to the browser's blue.

### Buttons
Plain and compact. A raised-panel fill with a 1px border, 6px radius and 5px 10px padding; hover lightens the fill and the border. **Primary** fills with the accent, On Accent text at 600. **Danger** uses the danger fill, danger border and pale red text. **Link** buttons are bare muted text that turns accent on hover. **Icon** buttons are bare muted glyphs that brighten to text colour. Disabled is 45% opacity. Focus is a 2px accent-text outline, 1px offset, on every control.

### Inputs
Field-coloured, 1px Field Border, 6px radius, 6px 8px padding, full width. Focus swaps the border to accent text rather than adding a ring. Labels sit above in Label style; hints below in muted Label. Placeholders use the muted colour, never the browser grey.

### Navigation: tabs and bars
The tab bar is a strip of bordered cells (36px tall, at most 220px wide) with a status dot, the label and a close glyph. The active tab takes the window background and the 2px accent top edge, so it joins the page beneath it. The app bar is a row of link buttons beside the logo mark, with icon buttons at the far end. Link buttons that do not fit (a large text size or a narrow window) move, from the end, into a More menu (a panel-coloured list with the floating shadow, opening under More), so no tool is ever clipped.

### Connection tree rows
Each row is a protocol tag, the name with a muted host line beneath, and a "go" glyph that appears in accent on hover or selection. Folder headings are uppercase muted group headings with a caret and count.

Import and Export share one row of plain buttons under the search box. The start page's recent connections use the same protocol tag, name and muted target on one line, borderless until hovered; one click connects.

### Settings
One dialog with a vertical section list on the left (icon and label, the chosen one on the Selected fill) and the section's content on the right. Its height is fixed so changing section never resizes it.

### Protocol tags and badges
Small 700-weight pills on a tinted fill: SSH and local shells blue, SFTP and WSL green, RDP and serial violet, VNC and Telnet orange. Security badges (FIPS green; Legacy, No NLA, Not encrypted in orange) are the same shape, uppercase.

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
