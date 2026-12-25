export type TextPiece = { kind: "same" | "removed" | "added"; text: string };

/** Lines, and the sentences on a line: the smallest piece shown as changed. */
const pieces = (text: string) =>
  text
    .split(/\n+|(?<=[.!?])[ \t]+/)
    .map((piece) => piece.trim())
    .filter(Boolean);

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
          a[i] === b[j]
            ? shared(i + 1, j + 1) + 1
            : Math.max(shared(i + 1, j), shared(i, j + 1));
  const found: TextPiece[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    if (table && i < a.length && j < b.length && a[i] === b[j]) {
      found.push({ kind: "same", text: a[i] ?? "" });
      i++;
      j++;
    } else if (
      j >= b.length ||
      (i < a.length && shared(i + 1, j) >= shared(i, j + 1))
    )
      found.push({ kind: "removed", text: a[i++] ?? "" });
    else found.push({ kind: "added", text: b[j++] ?? "" });
  }
  // Neighbours of one kind read as one passage.
  return found.reduce<TextPiece[]>((merged, piece) => {
    const last = merged.at(-1);
    if (last?.kind === piece.kind) last.text += ` ${piece.text}`;
    else merged.push({ ...piece });
    return merged;
  }, []);
}
