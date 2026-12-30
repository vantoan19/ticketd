import type { KeyboardEvent } from "react";

/** Arrow navigation starts at Allow once in a split approval. Number keys use the request's supplied order. */
export function requestChoices(root: HTMLElement) {
  const choices = [...root.querySelectorAll<HTMLElement>("[data-choice]")];
  const primary = choices.find((choice) =>
    choice.matches(".chat-approval-grants > [data-approval-primary]"),
  );
  return primary
    ? [primary, ...choices.filter((choice) => choice !== primary)]
    : choices;
}

/** Focus the same choice that ArrowDown from the request heading would reach. */
export function focusFirstChoice(dock: HTMLElement | null) {
  const first = dock ? requestChoices(dock)[0] : undefined;
  first?.focus();
  return Boolean(first);
}

export function requestChoiceIndex(key: string) {
  return /^[1-9]$/.test(key) ? Number(key) - 1 : undefined;
}

export function requestModifierHeld(event: KeyboardEvent) {
  return (
    event.altKey ||
    event.ctrlKey ||
    event.metaKey ||
    event.nativeEvent.isComposing
  );
}

export function moveRequestChoice(
  choices: readonly HTMLElement[],
  index: number,
  direction: 1 | -1,
  onLeave: () => void,
) {
  const next = index + direction;
  if (next >= choices.length) onLeave();
  else choices[Math.max(0, next)]?.focus();
}
