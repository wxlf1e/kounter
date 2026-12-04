/**
 * WAI-ARIA APG keyboard focus trap action for modals & drawers.
 * - Saves previously focused element on open.
 * - Moves focus to `[data-autofocus]`, `[autofocus]`, or the first focusable control.
 * - Traps Tab / Shift+Tab inside the container.
 * - Restores focus to the opener when deactivated or destroyed.
 */

const FOCUSABLE_SELECTOR = [
  'a[href]',
  'area[href]',
  'button:not([disabled]):not([tabindex="-1"])',
  'input:not([disabled]):not([type="hidden"]):not([tabindex="-1"])',
  'select:not([disabled]):not([tabindex="-1"])',
  'textarea:not([disabled]):not([tabindex="-1"])',
  'summary:not([tabindex="-1"])',
  '[tabindex]:not([tabindex="-1"])',
  '[contenteditable="true"]',
].join(',');

function getFocusable(node: HTMLElement): HTMLElement[] {
  return Array.from(node.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
    (el) => el.offsetParent !== null || el === document.activeElement,
  );
}

export function focusTrap(node: HTMLElement, active = true) {
  let enabled = active;
  let previouslyFocused: Element | null = null;

  function onKeydown(e: KeyboardEvent): void {
    if (!enabled || e.key !== 'Tab') return;
    const items = getFocusable(node);
    if (items.length === 0) {
      e.preventDefault();
      node.focus();
      return;
    }
    const first = items[0];
    const last = items[items.length - 1];
    const cur = document.activeElement;

    if (e.shiftKey) {
      if (cur === first || !node.contains(cur)) {
        e.preventDefault();
        last.focus();
      }
    } else if (cur === last || !node.contains(cur)) {
      e.preventDefault();
      first.focus();
    }
  }

  function activate(): void {
    previouslyFocused = document.activeElement;
    node.addEventListener('keydown', onKeydown);
    queueMicrotask(() => {
      if (!enabled) return;
      if (node.contains(document.activeElement)) return;
      const explicit = node.querySelector<HTMLElement>('[data-autofocus], [autofocus]');
      const target = explicit ?? getFocusable(node)[0] ?? node;
      target.focus();
    });
  }

  function deactivate(): void {
    node.removeEventListener('keydown', onKeydown);
    if (previouslyFocused instanceof HTMLElement && previouslyFocused.isConnected) {
      previouslyFocused.focus();
    }
    previouslyFocused = null;
  }

  if (enabled) activate();

  return {
    update(nextActive: boolean): void {
      if (nextActive === enabled) return;
      enabled = nextActive;
      if (enabled) activate();
      else deactivate();
    },
    destroy(): void {
      if (enabled) deactivate();
    },
  };
}
