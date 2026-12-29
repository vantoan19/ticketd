/** Arrow navigation starts at Allow once in a split approval. Number keys use the request's supplied order. */
export function requestChoices(root: HTMLElement) {
  const choices = [
    ...root.querySelectorAll<HTMLButtonElement>("[data-choice]"),
  ];
  const primary = choices.find((choice) =>
    choice.hasAttribute("data-approval-primary"),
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
