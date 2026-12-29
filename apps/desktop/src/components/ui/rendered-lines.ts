/**
 * How many lines a clamped box holds once unclamped: its full height over its
 * line height. An inline chip (a mention) that pokes a pixel or two past its
 * line does not count as another line (chat CH-31).
 *
 * Reads computed `lineHeight` and `clientHeight` before mutating `data-clamped`
 * so boxes clearly shorter than their clamp limit avoid DOM writes and forced
 * synchronous layouts.
 */
export function renderedLines(box: HTMLElement, clampLines?: number): number {
  const style = getComputedStyle(box);
  const line = parseFloat(style.lineHeight);
  const clientHeight = box.clientHeight;
  const limit =
    clampLines ??
    Number.parseInt(style.getPropertyValue("-webkit-line-clamp"), 10);
  if (
    line > 0 &&
    Number.isFinite(limit) &&
    limit > 0 &&
    clientHeight > 0 &&
    clientHeight < (limit - 0.5) * line &&
    box.scrollHeight <= clientHeight + 2
  ) {
    return Math.round(clientHeight / line);
  }
  const clamped = box.getAttribute("data-clamped");
  box.removeAttribute("data-clamped");
  const full = box.scrollHeight;
  if (clamped !== null) box.setAttribute("data-clamped", clamped);
  return line > 0
    ? Math.round(full / line)
    : full > clientHeight + 1
      ? Infinity
      : 1;
}
