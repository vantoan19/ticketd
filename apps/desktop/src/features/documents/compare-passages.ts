/**
 * A three-way comparison of Markdown, block by block: what the Document said when the
 * edit began, the person's draft, and what was saved since. Changes that do not touch
 * each other are both kept; where both sides changed a passage, the draft wins.
 */
export type Passage = {
  side: "both" | "saved" | "draft";
  /** The headings above the passage, and the nearest one. */
  trail: string[];
  name: string;
  saved: string;
  draft: string;
  /** Paragraphs of a whole new part; its own heading is the passage's name. */
  added?: number;
};

export type Comparison = {
  passages: Passage[];
  merged: string;
  /** Headings of the merged text that no passage is under. */
  same: number;
};

/** Paragraphs, lists, tables and fenced code, each with the text it was written as. */
function blocks(markdown: string): string[] {
  const out: string[] = [];
  let lines: string[] = [];
  let fence = "";
  const close = () => {
    if (lines.length) out.push(lines.join("\n"));
    lines = [];
  };
  for (const line of markdown.split("\n")) {
    const mark = /^\s*(```|~~~)/.exec(line)?.[1];
    if (mark && (!fence || mark === fence)) fence = fence ? "" : mark;
    if (!fence && !line.trim()) close();
    else if (!fence && /^#{1,6} /.test(line)) {
      close();
      out.push(line);
    } else lines.push(line);
  }
  close();
  return out;
}

/** For each block of `from` that `to` keeps, where it is in `to` (longest common run). */
function matches(from: string[], to: string[]): Map<number, number> {
  const width = to.length + 1;
  const length = new Uint32Array((from.length + 1) * width);
  for (let i = from.length - 1; i >= 0; i--)
    for (let j = to.length - 1; j >= 0; j--)
      length[i * width + j] =
        from[i] === to[j]
          ? length[(i + 1) * width + j + 1]! + 1
          : Math.max(length[(i + 1) * width + j]!, length[i * width + j + 1]!);
  const kept = new Map<number, number>();
  for (let i = 0, j = 0; i < from.length && j < to.length;) {
    if (from[i] === to[j]) kept.set(i++, j++);
    else if (length[(i + 1) * width + j]! >= length[i * width + j + 1]!) i++;
    else j++;
  }
  return kept;
}

const HEADING = /^(#{2,6}) +(.*)$/;

const SIDES = { both: 0, draft: 1, saved: 2 };
/** Passages both changed lead, then the draft's: the first ones keep the person's text. */
export const bySide = (one: Passage, other: Passage) =>
  SIDES[one.side] - SIDES[other.side];

/** Where `after` says something `before` did not: the offset of every new block,
 * and how many places they make (blocks next to each other under one heading are one change). */
export function changedBlocks(
  before: string,
  after: string,
): { offsets: number[]; changes: number } {
  const now = blocks(after);
  const kept = new Set(matches(blocks(before), now).values());
  const offsets: number[] = [];
  let changes = 0;
  let from = 0;
  now.forEach((block, index) => {
    const at = after.indexOf(block, from);
    from = at + block.length;
    if (kept.has(index)) return;
    offsets.push(at + block.search(/\S/));
    // A new heading starts a change of its own, even below other new text.
    if (index === 0 || kept.has(index - 1) || /^#{1,6} /.test(block)) changes++;
  });
  return { offsets, changes };
}

export function compareMarkdown(
  base: string,
  draft: string,
  saved: string,
  /** One block in its canonical form: the editor may respell what nobody changed. */
  key: (block: string) => string = (block) => block,
): Comparison {
  const was = blocks(base);
  const mine = blocks(draft);
  const theirs = blocks(saved);
  const keys = [was.map(key), mine.map(key), theirs.map(key)] as const;
  const inMine = matches(keys[0], keys[1]);
  const inTheirs = matches(keys[0], keys[2]);
  const merged: string[] = [];
  const passages: Passage[] = [];
  const open: { level: number; text: string }[] = [];
  const under = new Set<string>();
  const enter = (block: string) => {
    const heading = HEADING.exec(block);
    if (!heading) return;
    const level = heading[1]!.length;
    while (open.length && open.at(-1)!.level >= level) open.pop();
    open.push({ level, text: heading[2]! });
  };
  type Range = [number, number];
  const region = (inBase: Range, inDraft: Range, inSaved: Range) => {
    const [before, aKey, cKey] = [
      keys[0].slice(...inBase),
      keys[1].slice(...inDraft),
      keys[2].slice(...inSaved),
    ].map((part) => part.join("\n\n"));
    const a = mine.slice(...inDraft);
    const c = theirs.slice(...inSaved);
    if (aKey === cKey) {
      c.forEach(enter);
      merged.push(...c);
      return;
    }
    const side = aKey === before ? "saved" : cKey === before ? "draft" : "both";
    const taken = side === "saved" ? c : a;
    const shown = side === "draft" ? a : c;
    const whole = HEADING.test(shown[0] ?? "") && !before;
    shown.slice(0, 1).forEach(enter);
    const name = open.at(-1)?.text ?? "Opening text";
    under.add(name);
    // A heading both sides have is the passage's place; a renamed one is its change.
    const text = (part: string[], other: string[]) =>
      part
        .filter(
          (block) => !HEADING.test(block) || (!whole && !other.includes(block)),
        )
        .map((block) => HEADING.exec(block)?.[2] ?? block)
        .join("\n\n");
    passages.push({
      side,
      trail: open.slice(0, -1).map((heading) => heading.text),
      name,
      saved: text(c, a),
      draft: text(a, c),
      ...(whole && { added: shown.length - 1 }),
    });
    taken.forEach(enter);
    merged.push(...taken);
  };
  let b = 0;
  let m = 0;
  let t = 0;
  while (b <= was.length) {
    // The next block all three still have.
    let next = b;
    while (next < was.length && !(inMine.has(next) && inTheirs.has(next)))
      next++;
    const mEnd = next < was.length ? inMine.get(next)! : mine.length;
    const tEnd = next < was.length ? inTheirs.get(next)! : theirs.length;
    // A part the saved text adds under its own new heading is a passage of its
    // own, even where it follows a passage both sides changed.
    let cut = t + 1;
    while (
      cut < tEnd &&
      !(HEADING.test(theirs[cut]!) && !keys[0].includes(keys[2][cut]!))
    )
      cut++;
    region([b, next], [m, mEnd], [t, Math.min(cut, tEnd)]);
    if (cut < tEnd) region([next, next], [mEnd, mEnd], [cut, tEnd]);
    if (next >= was.length) break;
    const kept = theirs[tEnd]!;
    enter(kept);
    merged.push(kept);
    b = next + 1;
    m = mEnd + 1;
    t = tEnd + 1;
  }
  passages.sort(bySide);
  return {
    passages,
    merged: merged.join("\n\n") + (saved.endsWith("\n") ? "\n" : ""),
    same: merged.filter((block) => {
      const heading = HEADING.exec(block);
      return heading && !under.has(heading[2]!);
    }).length,
  };
}
