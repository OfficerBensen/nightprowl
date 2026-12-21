import { useCallback, useEffect, useRef, useState } from "react";

/** How far the pointer moves, in px, before a press becomes a drag; less is a click. */
const THRESHOLD = 5;
/** Distance from the list's top or bottom edge, in px, where a drag scrolls it. */
const SCROLL_EDGE = 28;

export interface RowDrag<T> {
  id: string;
  /** Where it would land; null when it would stay where it is or cannot go there. */
  drop: T | null;
  /** The pointer, for the label that follows it. */
  x: number;
  y: number;
}

/**
 * Drags a list row with pointer events. HTML5 drag and drop would depend on the webview: Tauri takes over file drops on
 * Windows, and Esc and the drag image differ per platform.
 *
 * `placeAt` maps the pointer to a drop place, `onDrop` gets the last one. Esc, or the window losing focus, cancels.
 */
export function useRowDrag<T>(
  scroller: React.RefObject<HTMLElement | null>,
  placeAt: (id: string, x: number, y: number) => T | null,
  onDrop: (id: string, place: T) => void,
) {
  const [drag, setDrag] = useState<RowDrag<T> | null>(null);
  /** The click that the browser sends after a drag must not open the editor. */
  const swallowClick = useRef(false);
  const stop = useRef<(() => void) | null>(null);
  const latest = useRef({ placeAt, onDrop });
  useEffect(() => {
    latest.current = { placeAt, onDrop };
  });
  useEffect(() => () => stop.current?.(), []);

  const start = useCallback(
    (e: React.PointerEvent<HTMLElement>, id: string) => {
      swallowClick.current = false;
      // Touch scrolls the list.
      if (e.button !== 0 || e.pointerType === "touch") return;
      stop.current?.();
      const row = e.currentTarget;
      const { pointerId, clientX: startX, clientY: startY } = e;
      let x = startX;
      let y = startY;
      let state: "pressed" | "dragging" | "cancelled" = "pressed";
      let place: T | null = null;
      let frame = 0;

      const update = () => {
        place = latest.current.placeAt(id, x, y);
        setDrag({ id, drop: place, x, y });
      };
      const scroll = () => {
        const el = scroller.current;
        if (el) {
          const box = el.getBoundingClientRect();
          const by = y < box.top + SCROLL_EDGE ? -8 : y > box.bottom - SCROLL_EDGE ? 8 : 0;
          const before = el.scrollTop;
          if (by && x >= box.left && x <= box.right) el.scrollTop += by;
          if (el.scrollTop !== before) update();
        }
        frame = requestAnimationFrame(scroll);
      };
      const end = () => {
        cancelAnimationFrame(frame);
        document.body.classList.remove("dragging-row");
        setDrag(null);
      };
      const cancel = () => {
        if (state !== "dragging") return;
        // Stays attached until the button is released, so that release is not taken for a click.
        state = "cancelled";
        end();
      };
      const move = (ev: PointerEvent) => {
        if (ev.pointerId !== pointerId || state === "cancelled") return;
        x = ev.clientX;
        y = ev.clientY;
        if (state === "pressed") {
          if (Math.hypot(x - startX, y - startY) < THRESHOLD) return;
          state = "dragging";
          swallowClick.current = true;
          // Keeps the moves and the release coming when the pointer leaves the window.
          row.setPointerCapture(pointerId);
          document.body.classList.add("dragging-row");
          frame = requestAnimationFrame(scroll);
        }
        update();
      };
      const up = (ev: PointerEvent) => {
        if (ev.pointerId !== pointerId) return;
        const dropped = state === "dragging" && ev.type === "pointerup" ? place : null;
        stop.current?.();
        // The click, if there is one, comes right after the release.
        setTimeout(() => (swallowClick.current = false));
        if (dropped !== null) latest.current.onDrop(id, dropped);
      };
      const key = (ev: KeyboardEvent) => {
        if (state !== "dragging") return;
        // No other shortcut runs in the middle of a drag.
        ev.preventDefault();
        ev.stopPropagation();
        if (ev.key === "Escape") cancel();
      };

      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up);
      window.addEventListener("pointercancel", up);
      window.addEventListener("keydown", key, true);
      window.addEventListener("blur", cancel);
      stop.current = () => {
        stop.current = null;
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", up);
        window.removeEventListener("pointercancel", up);
        window.removeEventListener("keydown", key, true);
        window.removeEventListener("blur", cancel);
        if (state === "dragging") end();
      };
    },
    [scroller],
  );

  /** True for the click that ends a drag. */
  const clickIsDrag = useCallback(() => swallowClick.current, []);

  return { drag, start, clickIsDrag };
}
