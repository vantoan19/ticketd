// Radix moves focus synchronously after onOpenAutoFocus. Only that focus
// transfer may reveal clipped text from an activating click.
const overlayAutoFocus = new WeakMap<HTMLElement, boolean>();

export function setTooltipAutoFocusIntent(
  overlay: HTMLElement,
  fromKeyboard: boolean,
) {
  overlayAutoFocus.set(overlay, fromKeyboard);
  queueMicrotask(() => overlayAutoFocus.delete(overlay));
}

export function tooltipAutoFocusIntent(overlay: HTMLElement | null) {
  return overlay ? overlayAutoFocus.get(overlay) : undefined;
}
