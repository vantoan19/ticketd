// A single observer serves the measured lanes of a list or board.
let lines: ResizeObserver | null = null;
const refits = new Map<Element, () => void>();
export function observeTagLine(line: Element, fit: () => void) {
  lines ??= new ResizeObserver((entries) => {
    for (const entry of entries) refits.get(entry.target)?.();
  });
  refits.set(line, fit);
  lines.observe(line);
  return () => {
    refits.delete(line);
    lines?.unobserve(line);
  };
}
