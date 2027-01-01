export type DiffPart = { text: string; changed: boolean };

/** Maximum number of token pairs in a longest common subsequence table. */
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

export type LineRun =
  | { kind: "same"; count: number }
  | { kind: "changed"; before: string[]; after: string[] };

/** Match equal records in order, bounding the work for a large rewrite. */
export function alignLines(a: string[], b: string[]): LineRun[] {
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) {
    endA--;
    endB--;
  }
  const rows = endA - start;
  const columns = endB - start;
  const width = columns + 1;
  // Above the table limit, compare lines at the same offset only.
  const table =
    rows > 0 && columns > 0 && rows * columns <= MAX_CELLS
      ? new Uint32Array((rows + 1) * width)
      : undefined;
  if (table)
    for (let i = rows - 1; i >= 0; i--)
      for (let j = columns - 1; j >= 0; j--)
        table[i * width + j] =
          a[start + i] === b[start + j]
            ? (table[(i + 1) * width + j + 1] ?? 0) + 1
            : Math.max(
                table[(i + 1) * width + j] ?? 0,
                table[i * width + j + 1] ?? 0,
              );
  /** How much stays equal from these two lines on. */
  const shared = (i: number, j: number) =>
    table?.[(i - start) * width + j - start] ?? 0;
  const runs: LineRun[] = [];
  let removed: string[] = [];
  let added: string[] = [];
  let same = start;
  const flushChanged = () => {
    if (!removed.length && !added.length) return;
    runs.push({ kind: "changed", before: removed, after: added });
    removed = [];
    added = [];
  };
  const flushSame = () => {
    if (!same) return;
    runs.push({ kind: "same", count: same });
    same = 0;
  };
  let i = start;
  let j = start;
  while (i < endA || j < endB) {
    if (i < endA && j < endB && a[i] === b[j]) {
      flushChanged();
      same++;
      i++;
      j++;
    } else {
      flushSame();
      if (!table) {
        if (i < endA) removed.push(a[i++] ?? "");
        if (j < endB) added.push(b[j++] ?? "");
      } else if (
        j >= endB ||
        (i < endA && shared(i + 1, j) >= shared(i, j + 1))
      )
        removed.push(a[i++] ?? "");
      else added.push(b[j++] ?? "");
    }
  }
  flushChanged();
  same += a.length - endA;
  flushSame();
  return runs;
}

/**
 * Unchanged lines become a count and a changed line marks the passage that
 * differs. File previews use literal lines to preserve punctuation and spaces.
 */
export function diffLines(
  before: string,
  after: string,
  options?: { literal?: boolean },
): { before: DiffLine[]; after: DiffLine[] } {
  const literal = options?.literal ?? false;
  const lines = (text: string) =>
    literal
      ? text
        ? text.split(/\r\n|\n|\r/)
        : []
      : text.split("\n").filter(Boolean);
  const sides: { before: DiffLine[]; after: DiffLine[] } = {
    before: [],
    after: [],
  };
  const addLine = (side: DiffLine[], parts: DiffPart[]) =>
    side.push({ kind: "line", parts: parts.filter((part) => part.text) });
  const wholeLine = (text: string): DiffPart[] => [{ text, changed: true }];
  const append = (side: DiffLine[], changed: string[], others: string[]) =>
    changed.forEach((line, index) => {
      const other = others[index];
      const plain = plainLine(line);
      const against = other === undefined ? other : plainLine(other);
      // A line whose only change is its Markdown is marked whole, or nothing
      // on it would be.
      const parts =
        against === undefined || (against === plain && other !== line)
          ? wholeLine(plain)
          : passage(plain, against);
      addLine(side, parts);
    });
  for (const run of alignLines(lines(before), lines(after))) {
    if (run.kind === "same") {
      sides.before.push(run);
      sides.after.push(run);
    } else if (literal) {
      const length = Math.max(run.before.length, run.after.length);
      for (let index = 0; index < length; index++) {
        const oldLine = run.before[index];
        const newLine = run.after[index];
        if (oldLine !== undefined && newLine !== undefined) {
          const aligned = diffWords(oldLine, newLine);
          addLine(sides.before, aligned.before);
          addLine(sides.after, aligned.after);
        } else if (oldLine !== undefined) {
          addLine(sides.before, wholeLine(oldLine));
        } else if (newLine !== undefined) {
          addLine(sides.after, wholeLine(newLine));
        }
      }
    } else {
      append(sides.before, run.before, run.after);
      append(sides.after, run.after, run.before);
    }
  }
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
    } else {
      for (const parts of same) out.push({ kind: "line", parts });
    }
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
