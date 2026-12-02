/**
 * The choices of the request in `root`, in shortcut order (1–9): what ↑/↓ move
 * through even when visual layout isolates Deny on the leading edge.
 */
export const requestChoices = (root: HTMLElement) =>
  [...root.querySelectorAll<HTMLButtonElement>("[data-choice]")]
    .map((button, domIndex) => {
      const parsed = Number.parseInt(button.dataset.choice ?? "", 10);
      return {
        button,
        order: Number.isNaN(parsed) ? domIndex : parsed,
        domIndex,
      };
    })
    .sort((a, b) => a.order - b.order || a.domIndex - b.domIndex)
    .map(({ button }) => button);

/**
 * Focuses the first choice of the request in the dock, the safe default (Allow
 * once before Deny); ↓ moves on through the rest. False when there is none.
 */
export function focusFirstChoice(dock: HTMLElement | null) {
  const first = dock ? requestChoices(dock)[0] : undefined;
  first?.focus();
  return Boolean(first);
}
