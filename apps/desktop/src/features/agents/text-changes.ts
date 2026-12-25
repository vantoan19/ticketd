export type TextPiece = { kind: "same" | "removed" | "added"; text: string };

/** Lines, and the sentences on a line: the smallest piece shown as changed. */
function pieces(text: string) {
  // The separators are captured, so a passage keeps its lines and paragraphs.
  const parts = text.trim().split(/([ \t]*\n\s*|(?<=[.!?])[ \t]+)/);
  const found: { text: string; gap: string }[] = [];
  for (let at = 0; at < parts.length; at += 2) {
    const piece = parts[at];
    const gap = parts[at - 1] ?? "";
    if (piece)
      found.push({
        text: piece,
        gap: "\n".repeat(Math.min(gap.split("\n").length - 1, 2)) || " ",
      });
  }
  return found;
}

/** Cells above which a rewrite is shown as one removal and one addition. */
const MAX_CELLS = 250_000;

/** What two texts share, lose and gain, in reading order. */
export function textChanges(before: string, after: string): TextPiece[] {
  const a = pieces(before);
  const b = pieces(after);
  const width = b.length + 1;
  const table =
    a.length * b.length <= MAX_CELLS
      ? new Uint32Array((a.length + 1) * width)
      : null;
  const shared = (i: number, j: number) => table?.[i * width + j] ?? 0;
  if (table)
    for (let i = a.length - 1; i >= 0; i--)
      for (let j = b.length - 1; j >= 0; j--)
        table[i * width + j] =
          a[i]?.text === b[j]?.text
            ? shared(i + 1, j + 1) + 1
            : Math.max(shared(i + 1, j), shared(i, j + 1));
  const found: (TextPiece & { gap: string })[] = [];
  const take = (kind: TextPiece["kind"], piece = { text: "", gap: "" }) =>
    found.push({ kind, ...piece });
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    if (table && i < a.length && j < b.length && a[i]?.text === b[j]?.text) {
      i++;
      take("same", b[j++]);
    } else if (
      j >= b.length ||
      (i < a.length && shared(i + 1, j) >= shared(i, j + 1))
    )
      take("removed", a[i++]);
    else take("added", b[j++]);
  }
  // Neighbours of one kind read as one passage.
  return found.reduce<TextPiece[]>((merged, { kind, text, gap }) => {
    const last = merged.at(-1);
    if (last?.kind === kind) last.text += `${gap}${text}`;
    else merged.push({ kind, text });
    return merged;
  }, []);
}
