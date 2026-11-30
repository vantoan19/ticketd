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

/** A review can display a plain Open checks section as status labels. */
export function reviewCheckSummary(markdown: string) {
  const found = section(markdown, (title) => title === "open checks");
  const checks: string[] = [];
  if (!found) return { checks, summary: markdown };

  visit({ type: "root", children: found.children }, "listItem", (item) => {
    const label = item.children[0];
    if (item.checked !== false || label?.type !== "paragraph") return;
    const text = toString(label).replace(/\s+/g, " ").trim();
    if (text) checks.push(text);
  });

  // Rich labels, checked items and other authored blocks stay in the report.
  const plain = found.children.every(
    (block) =>
      block.type === "list" &&
      block.children.every((item) => {
        const label = item.children[0];
        return (
          item.checked === false &&
          item.children.length === 1 &&
          label?.type === "paragraph" &&
          label.children.every((part) => part.type === "text")
        );
      }),
  );
  const summary =
    plain && checks.length
      ? markdown.slice(0, found.start) + markdown.slice(found.end)
      : markdown;
  return { checks, summary };
}
