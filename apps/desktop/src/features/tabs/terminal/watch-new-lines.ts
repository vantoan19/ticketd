import type { Terminal } from "@xterm/xterm";

/**
 * Tells how many lines came in below since the person scrolled up. It counts
 * line feeds: `baseY` stops growing once the scrollback is full.
 */
export function watchNewLines(
  terminal: Pick<Terminal, "buffer" | "element" | "onScroll"> &
    Pick<Terminal, "onLineFeed" | "onWriteParsed">,
  listener: (lines: number) => void,
): () => void {
  let added = 0;
  let told = 0;
  const atBottom = () =>
    terminal.buffer.active.viewportY >= terminal.buffer.active.baseY;
  const check = () => {
    if (atBottom()) added = 0;
    if (added !== told) listener((told = added));
  };
  const disposables = [
    terminal.onLineFeed(() => {
      if (!atBottom()) added += 1;
    }),
    terminal.onScroll(check),
    terminal.onWriteParsed(check),
  ];
  // A wheel or scrollbar scroll does not reach `onScroll`.
  const viewport = terminal.element?.querySelector(".xterm-viewport");
  const later = () => requestAnimationFrame(check);
  viewport?.addEventListener("scroll", later);
  terminal.element?.addEventListener("wheel", later);
  return () => {
    disposables.forEach((item) => item.dispose());
    viewport?.removeEventListener("scroll", later);
    terminal.element?.removeEventListener("wheel", later);
  };
}
