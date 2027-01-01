/**
 * For a control that is about to leave, such as a ready answer: its focus goes to
 * the nearest field, and not to the page.
 */
export function keepFocusInField() {
  const from = document.activeElement;
  if (!from || from === document.body) return;
  for (let around = from.parentElement; around; around = around.parentElement) {
    const field = around.querySelector("textarea");
    if (field) return field.focus({ preventScroll: true });
  }
}
