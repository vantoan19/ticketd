export type DiffPart = { text: string; changed: boolean };

/** Cells of the comparison table above which the differing middle is marked whole. */
const MAX_CELLS = 1_000_000;

function parts(tokens: string[], changed: boolean[]): DiffPart[] {
  const out: DiffPart[] = [];
  tokens.forEach((text, index) => {
    const flag = changed[index] ?? false;
    const last = out[out.length - 1];
    if (last && last.changed === flag) last.text += text;
    else if (text) out.push({ text, changed: flag });
  });
  return out;
}

/**
 * Word-level comparison of two texts: each side's words the other lacks are
 * marked changed. Joining a side's parts gives that side's text back.
 */
export function diffWords(
  before: string,
  after: string,
): { before: DiffPart[]; after: DiffPart[] } {
  const a = before.split(/(\s+)/);
  const b = after.split(/(\s+)/);
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) {
    endA--;
    endB--;
  }
  const changedA = a.map((_, index) => index >= start && index < endA);
  const changedB = b.map((_, index) => index >= start && index < endB);
  const rows = endA - start;
  const columns = endB - start;
  // ponytail: a very large rewrite is marked whole instead of word by word;
  // switch to a linear-space diff (Myers) if that ever reads badly.
  if (rows > 0 && columns > 0 && rows * columns <= MAX_CELLS) {
    // Longest common subsequence of the differing middle, filled from the end.
    const width = columns + 1;
    const table = new Uint32Array((rows + 1) * width);
    for (let i = rows - 1; i >= 0; i--)
      for (let j = columns - 1; j >= 0; j--)
        table[i * width + j] =
          a[start + i] === b[start + j]
            ? (table[(i + 1) * width + j + 1] ?? 0) + 1
            : Math.max(
                table[(i + 1) * width + j] ?? 0,
                table[i * width + j + 1] ?? 0,
              );
    let i = 0;
    let j = 0;
    while (i < rows && j < columns) {
      if (a[start + i] === b[start + j]) {
        changedA[start + i++] = false;
        changedB[start + j++] = false;
      } else if (
        (table[(i + 1) * width + j] ?? 0) >= (table[i * width + j + 1] ?? 0)
      )
        i++;
      else j++;
    }
  }
  return { before: parts(a, changedA), after: parts(b, changedB) };
}

export type DiffLine =
  { kind: "same"; count: number } | { kind: "line"; parts: DiffPart[] };

/** The marks that open a list item, heading, quote or table row, and the ones
 *  that only set text bold or as code. A changed line is read as words. */
function plainLine(line: string): string {
  return line
    .replace(/^[-#>| ]+|\*\*|`/g, "")
    .replace(/ {2,}/g, " ")
    .replace(/ \| /g, " · ")
    .replace(/ \|$/, "");
}

/** What two lines share at both ends, and the one passage between that differs. */
function passage(line: string, other: string): DiffPart[] {
  const a = line.split(" ");
  const b = other.split(" ");
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let end = 0;
  while (
    end < a.length - start &&
    end < b.length - start &&
    a[a.length - 1 - end] === b[b.length - 1 - end]
  )
    end++;
  const head = a.slice(0, start).join(" ");
  const tail = a.slice(a.length - end).join(" ");
  return [
    { text: head && `${head} `, changed: false },
    { text: a.slice(start, a.length - end).join(" "), changed: true },
    { text: end ? ` ${tail}` : "", changed: false },
  ];
}

/**
 * Line-by-line comparison of two long texts: unchanged runs become a count,
 * and a changed line marks the passage that differs from the line replacing it.
 */
export function diffLines(
  before: string,
  after: string,
): { before: DiffLine[]; after: DiffLine[] } {
  const a = before.split("\n").filter(Boolean);
  const b = after.split("\n").filter(Boolean);
  const width = b.length + 1;
  // ponytail: quadratic in lines; a Description is a few hundred at most.
  const table = new Uint32Array((a.length + 1) * width);
  for (let i = a.length - 1; i >= 0; i--)
    for (let j = b.length - 1; j >= 0; j--)
      table[i * width + j] =
        a[i] === b[j]
          ? (table[(i + 1) * width + j + 1] ?? 0) + 1
          : Math.max(
              table[(i + 1) * width + j] ?? 0,
              table[i * width + j + 1] ?? 0,
            );
  const sides: { before: DiffLine[]; after: DiffLine[] } = {
    before: [],
    after: [],
  };
  let removed: string[] = [];
  let added: string[] = [];
  let same = 0;
  const changed = (parts: DiffPart[]): DiffLine => ({
    kind: "line",
    parts: parts.filter((part) => part.text),
  });
  const read = (lines: string[], others: string[]) =>
    lines.map((line, index) => {
      const other = others[index];
      return changed(
        other === undefined
          ? [{ text: plainLine(line), changed: true }]
          : passage(plainLine(line), plainLine(other)),
      );
    });
  const flushChanged = () => {
    sides.before.push(...read(removed, added));
    sides.after.push(...read(added, removed));
    removed = [];
    added = [];
  };
  const flushSame = () => {
    if (!same) return;
    sides.before.push({ kind: "same", count: same });
    sides.after.push({ kind: "same", count: same });
    same = 0;
  };
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      flushChanged();
      same++;
      i++;
      j++;
    } else {
      flushSame();
      if (
        j >= b.length ||
        (i < a.length &&
          (table[(i + 1) * width + j] ?? 0) >= (table[i * width + j + 1] ?? 0))
      )
        removed.push(a[i++] ?? "");
      else added.push(b[j++] ?? "");
    }
  }
  flushChanged();
  flushSame();
  return sides;
}

/** A marked line, or a run of equal lines that is folded to its count. */
export type FoldedLine =
  { kind: "folded"; count: number } | { kind: "line"; parts: DiffPart[] };

/**
 * One side of a comparison, line by line: three or more unmarked lines in a row
 * become their count. Null where there is nothing to fold.
 */
export function foldLines(value: string, against: string): FoldedLine[] | null {
  const lines: DiffPart[][] = [[]];
  for (const { text, changed } of diffWords(value, against).before)
    text.split("\n").forEach((piece, index) => {
      if (index) lines.push([]);
      if (piece) lines.at(-1)!.push({ text: piece, changed });
    });
  const out: FoldedLine[] = [];
  let same: DiffPart[][] = [];
  let folded = false;
  const flush = () => {
    const count = same.filter((line) => line.length).length;
    if (count >= 3) {
      out.push({ kind: "folded", count });
      folded = true;
    } else out.push(...same.map((parts) => ({ kind: "line" as const, parts })));
    same = [];
  };
  for (const parts of lines) {
    if (parts.some((part) => part.changed && part.text.trim())) {
      flush();
      out.push({ kind: "line", parts });
    } else same.push(parts);
  }
  flush();
  return folded ? out : null;
}
