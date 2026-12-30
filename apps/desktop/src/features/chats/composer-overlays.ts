/** Offset a menu from its trigger to the edge of the message box. */
export function composerMenuOffset(
  button: HTMLButtonElement | null,
  side: "top" | "bottom",
) {
  const composer = button?.form;
  if (!button || !composer) return 6;
  const anchor = button.getBoundingClientRect();
  const box = composer.getBoundingClientRect();
  return (
    (side === "top" ? anchor.top - box.top : box.bottom - anchor.bottom) + 6
  );
}
