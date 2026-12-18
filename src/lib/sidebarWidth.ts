// The connections sidebar's width, set by dragging its edge. Kept in localStorage (nothing secret); null means the
// default width from the stylesheet.

const KEY = "nightprowl.sidebarWidth";
export const SIDEBAR_MIN = 200;

/** The widest the sidebar may be: half the window, and never more than 720 px. */
export function sidebarMax(): number {
  return Math.max(SIDEBAR_MIN, Math.min(720, Math.floor(window.innerWidth / 2)));
}

export function clampSidebar(px: number): number {
  return Math.round(Math.min(sidebarMax(), Math.max(SIDEBAR_MIN, px)));
}

export function loadSidebarWidth(): number | null {
  try {
    const v = Number(localStorage.getItem(KEY));
    return Number.isFinite(v) && v > 0 ? v : null;
  } catch {
    return null;
  }
}

export function saveSidebarWidth(px: number | null): void {
  try {
    if (px === null) localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, String(Math.round(px)));
  } catch {
    // Storage unavailable: the width just isn't remembered.
  }
}
