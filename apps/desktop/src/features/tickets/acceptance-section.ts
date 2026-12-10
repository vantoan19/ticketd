import { toString } from "mdast-util-to-string";
import remarkGfm from "remark-gfm";
import remarkParse from "remark-parse";
import { unified } from "unified";
import { visit } from "unist-util-visit";

const parser = unified().use(remarkParse).use(remarkGfm);

function section(markdown: string, matches: (title: string) => boolean) {
  const tree = parser.parse(markdown);
  const sectionIndex = tree.children.findIndex((block) => {
    if (block.type !== "heading") return false;
    const title = toString(block).trim().replace(/\s+/g, " ").toLowerCase();
    return matches(title);
  });
  const heading = tree.children[sectionIndex];
  if (heading?.type !== "heading") return null;
  const start = heading.position?.start.offset;
  if (start === undefined) return null;

  const following = tree.children.slice(sectionIndex + 1);
  const nextSection = following.findIndex(
    (block) => block.type === "heading" && block.depth <= heading.depth,
  );
  const end = following[nextSection]?.position?.start.offset ?? markdown.length;

  const children =
    nextSection === -1 ? following : following.slice(0, nextSection);
  return { start, end, children };
}

/**
 * The first top-level acceptance section, with an inclusive start and exclusive
 * end in the Markdown string. A section with no checklist items still has a range.
 */
export function acceptanceSection(markdown: string) {
  const found = section(
    markdown,
    (title) =>
      title.startsWith("acceptance") ||
      title === "how would you know it worked?",
  );
  if (!found) return null;
  const { start, end, children } = found;
  let done = 0;
  let total = 0;
  visit({ type: "root", children }, "listItem", (item) => {
    if (typeof item.checked !== "boolean") return;
    total += 1;
    if (item.checked) done += 1;
  });
  return { start, end, done, total };
}

type ParsedRoot = ReturnType<typeof parser.parse>;
type BlockNode = ParsedRoot["children"][number];
type ListNode = Extract<BlockNode, { type: "list" }>;
type ListItemNode = ListNode["children"][number];
type ParagraphNode = Extract<
  ListItemNode["children"][number],
  { type: "paragraph" }
>;
type PhrasingNode = ParagraphNode["children"][number];

function isPlainPhrasing(node: PhrasingNode): boolean {
  if (
    node.type === "text" ||
    node.type === "inlineCode" ||
    node.type === "break"
  ) {
    return true;
  }
  if (
    node.type === "strong" ||
    node.type === "emphasis" ||
    node.type === "delete"
  ) {
    return node.children.every((child) =>
      isPlainPhrasing(child as PhrasingNode),
    );
  }
  return false;
}

function isStripSafeCheckItem(item: ListItemNode): boolean {
  const label = item.children[0];
  return (
    item.checked === false &&
    item.children.length === 1 &&
    label?.type === "paragraph" &&
    label.children.every(isPlainPhrasing)
  );
}

function removeRanges(
  text: string,
  ranges: Array<{ start: number; end: number }>,
): string {
  if (!ranges.length) return text;
  const sorted = [...ranges].sort((a, b) => a.start - b.start);
  let cursor = 0;
  let result = "";
  for (const range of sorted) {
    const start = Math.max(cursor, range.start);
    const end = Math.max(start, range.end);
    result += text.slice(cursor, start);
    cursor = end;
  }
  return result + text.slice(cursor);
}

function lineRemovalEnd(markdown: string, offset: number): number {
  if (markdown.startsWith("\r\n", offset)) return offset + 2;
  if (markdown[offset] === "\n") return offset + 1;
  return offset;
}

/** A review can display Open checks as compact status labels without repeating prose. */
export function reviewCheckSummary(markdown: string) {
  const tree = parser.parse(markdown);
  const checks: string[] = [];
  const seenChecks = new Set<string>();
  const removals: Array<{ start: number; end: number }> = [];

  for (let index = 0; index < tree.children.length; index += 1) {
    const heading = tree.children[index];
    if (heading?.type !== "heading") continue;
    const title = toString(heading).trim().replace(/\s+/g, " ").toLowerCase();
    if (title !== "open checks") continue;
    const start = heading.position?.start.offset;
    if (start === undefined) continue;

    const following = tree.children.slice(index + 1);
    const nextSection = following.findIndex(
      (block) => block.type === "heading" && block.depth <= heading.depth,
    );
    const end =
      following[nextSection]?.position?.start.offset ?? markdown.length;
    const children =
      nextSection === -1 ? following : following.slice(0, nextSection);

    let extractedInSection = 0;
    visit({ type: "root", children }, "listItem", (item) => {
      const label = item.children[0];
      if (item.checked !== false || label?.type !== "paragraph") return;
      const text = toString(label).replace(/\s+/g, " ").trim();
      if (!text) return;
      extractedInSection += 1;
      if (!seenChecks.has(text)) {
        seenChecks.add(text);
        checks.push(text);
      }
    });

    // Rich labels (links/images), checked items, and authored prose stay in the report.
    const allStripSafe = children.every(
      (block) =>
        block.type === "list" &&
        block.children.every((item) => isStripSafeCheckItem(item)),
    );
    if (allStripSafe && extractedInSection > 0) {
      removals.push({ start, end });
      continue;
    }

    for (const block of children) {
      if (block.type !== "list") continue;
      for (const item of block.children) {
        if (!isStripSafeCheckItem(item)) continue;
        const itemStart = item.position?.start.offset;
        const itemEnd = item.position?.end.offset;
        if (itemStart === undefined || itemEnd === undefined) continue;
        removals.push({
          start: itemStart,
          end: lineRemovalEnd(markdown, itemEnd),
        });
      }
    }
  }

  return {
    checks,
    summary: removeRanges(markdown, removals),
  };
}
