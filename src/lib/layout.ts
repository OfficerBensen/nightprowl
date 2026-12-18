/** Split-pane layouts: a tab holds a tree of panes, each split in two side by side ("row") or one above the other
 * ("column"). Pure functions; the sessions themselves stay in one flat list so splitting never remounts a terminal. */

export type SplitDirection = "row" | "column";

export type Layout =
  | { kind: "pane"; id: string }
  | { kind: "split"; direction: SplitDirection; /** Share of the first side, 0–1. */ ratio: number; a: Layout; b: Layout };

/** A rectangle as fractions (0–1) of the tab's area. */
export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface Divider {
  /** Which split, as the "a"/"b" steps from the root. */
  path: string;
  direction: SplitDirection;
  /** The split's whole area; the divider sits at `ratio` across it. */
  box: Box;
  ratio: number;
}

/** At most this many panes in one tab. */
export const MAX_PANES = 8;
const MIN_RATIO = 0.1;

export function panes(l: Layout): string[] {
  return l.kind === "pane" ? [l.id] : [...panes(l.a), ...panes(l.b)];
}

/** Replaces pane `target` with a split of it and `added` (after it). */
export function splitPane(l: Layout, target: string, added: string, direction: SplitDirection): Layout {
  if (l.kind === "pane") {
    return l.id === target ? { kind: "split", direction, ratio: 0.5, a: l, b: { kind: "pane", id: added } } : l;
  }
  return { ...l, a: splitPane(l.a, target, added, direction), b: splitPane(l.b, target, added, direction) };
}

/** Takes pane `target` out; its sibling takes the split's place. Null when the layout was only that pane. */
export function removePane(l: Layout, target: string): Layout | null {
  if (l.kind === "pane") return l.id === target ? null : l;
  const a = removePane(l.a, target);
  const b = removePane(l.b, target);
  if (!a) return b;
  if (!b) return a;
  return a === l.a && b === l.b ? l : { ...l, a, b };
}

export function setRatio(l: Layout, path: string, ratio: number): Layout {
  if (l.kind === "pane") return l;
  if (path === "") return { ...l, ratio: Math.min(1 - MIN_RATIO, Math.max(MIN_RATIO, ratio)) };
  const rest = path.slice(1);
  return path[0] === "a" ? { ...l, a: setRatio(l.a, rest, ratio) } : { ...l, b: setRatio(l.b, rest, ratio) };
}

/** Each pane's rectangle and each split's divider. */
export function arrange(l: Layout): { boxes: Map<string, Box>; dividers: Divider[] } {
  const boxes = new Map<string, Box>();
  const dividers: Divider[] = [];
  const walk = (node: Layout, box: Box, path: string) => {
    if (node.kind === "pane") {
      boxes.set(node.id, box);
      return;
    }
    dividers.push({ path, direction: node.direction, box, ratio: node.ratio });
    if (node.direction === "row") {
      const w = box.w * node.ratio;
      walk(node.a, { ...box, w }, `${path}a`);
      walk(node.b, { ...box, x: box.x + w, w: box.w - w }, `${path}b`);
    } else {
      const h = box.h * node.ratio;
      walk(node.a, { ...box, h }, `${path}a`);
      walk(node.b, { ...box, y: box.y + h, h: box.h - h }, `${path}b`);
    }
  };
  walk(l, { x: 0, y: 0, w: 1, h: 1 }, "");
  return { boxes, dividers };
}

/** CSS for a box inside its tab's area. */
export function boxStyle(b: Box): { left: string; top: string; width: string; height: string } {
  const pct = (v: number) => `${(v * 100).toFixed(4)}%`;
  return { left: pct(b.x), top: pct(b.y), width: pct(b.w), height: pct(b.h) };
}
