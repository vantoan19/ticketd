/** The request choices in keyboard and numbered-shortcut order. */
export const requestChoices = (root: HTMLElement) => [
  ...root.querySelectorAll<HTMLButtonElement>("[data-choice]"),
];

/**
 * Focuses the first choice of the request in the dock, the safe default (Allow
 * once before Deny); ↓ moves on through the rest. False when there is none.
 */
export function focusFirstChoice(dock: HTMLElement | null) {
  const first =
    dock?.querySelector<HTMLButtonElement>("[data-approval-primary]") ??
    (dock ? requestChoices(dock)[0] : undefined);
  first?.focus();
  return Boolean(first);
}
