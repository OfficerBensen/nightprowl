/**
 * Keyboard focus for modal dialogs: Tab and Shift+Tab cycle inside the dialog instead of reaching the page behind
 * its overlay, focus moves into the dialog when it opens (if autoFocus did not already put it there), and goes back
 * to where it was when the dialog closes.
 *
 * Usage: `const trap = useModalFocus();` then `<div role="dialog" aria-modal="true" ref={trap}>`.
 */
import { useCallback, useState } from "react";

const FOCUSABLE = [
  "a[href]",
  "button:not([disabled])",
  'input:not([disabled]):not([type="hidden"])',
  "select:not([disabled])",
  "textarea:not([disabled])",
  '[tabindex]:not([tabindex="-1"])',
].join(",");

function focusables(root: HTMLElement): HTMLElement[] {
  return [...root.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(
    (el) => el.tabIndex >= 0 && el.getClientRects().length > 0 && !el.closest("[inert]"),
  );
}

/** `restore`: put focus back on close. Off where the caller restores focus itself. */
export function useModalFocus(restore = true) {
  // Where focus was before the dialog opened, taken while rendering: by the time a ref is attached, a child's
  // autoFocus has already moved focus into the dialog.
  const [before] = useState(() => (document.activeElement instanceof HTMLElement ? document.activeElement : null));
  return useCallback(
    (el: HTMLElement | null) => {
      if (!el) return;

      const onKeyDown = (e: KeyboardEvent) => {
        // A dialog nested inside this one has already handled it.
        if (e.key !== "Tab" || e.defaultPrevented) return;
        const list = focusables(el);
        const first = list[0];
        const last = list[list.length - 1];
        if (!first || !last) {
          e.preventDefault();
          return;
        }
        const active = document.activeElement;
        if (e.shiftKey && (active === first || !el.contains(active))) {
          e.preventDefault();
          last.focus();
        } else if (!e.shiftKey && (active === last || !el.contains(active))) {
          e.preventDefault();
          first.focus();
        }
      };
      el.addEventListener("keydown", onKeyDown);

      const opening = requestAnimationFrame(() => {
        if (!el.contains(document.activeElement)) focusables(el)[0]?.focus();
      });

      return () => {
        cancelAnimationFrame(opening);
        el.removeEventListener("keydown", onKeyDown);
        if (!restore || !before || el.contains(before)) return;
        const active = document.activeElement;
        if (active && active !== document.body && !el.contains(active)) return;
        // After the dialog has left the page, unless something else has taken focus meanwhile.
        requestAnimationFrame(() => {
          const now = document.activeElement;
          if ((!now || now === document.body) && before.isConnected) before.focus();
        });
      };
    },
    [restore, before],
  );
}
