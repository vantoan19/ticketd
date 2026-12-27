import type { Processor } from "unified";
import { expect, test, vi } from "vitest";
import { acceptanceSection, reviewCheckSummary } from "./acceptance-section";
import { describeTicketMarkdown } from "./description-folds";

const parseMarkdown = vi.hoisted(() => vi.fn());

vi.mock(import("remark-parse"), async (importOriginal) => {
  const { default: remarkParse } = await importOriginal();
  return {
    default(this: Processor, ...options: Parameters<typeof remarkParse>) {
      remarkParse.apply(this, options);
      const parse = this.parser!;
      this.parser = (source, file) => {
        parseMarkdown(source);
        return parse(source, file);
      };
    },
  };
});

test("the description reader analyzes acceptance and folds with one parse", () => {
  const before = "## Repeated\r\n\r\n```md\r\n## Acceptance example\r\n```";
  const acceptance =
    "## Acceptance criteria\r\n\r\n- [x] Reviewed 😀\r\n  - [ ] Nested check";
  const after = `## Repeated\r\n\r\n${"Long prose. ".repeat(170).trimEnd()}`;
  const source = [
    "Opening 😀 ".repeat(125).trimEnd(),
    before,
    acceptance,
    after,
  ].join("\r\n\r\n");
  parseMarkdown.mockClear();

  const result = describeTicketMarkdown(source);

  expect(result.acceptance).toEqual({
    start: source.indexOf(acceptance),
    end: source.indexOf(after),
    done: 1,
    total: 2,
  });
  expect(
    result.folds.map(({ id, start, end, label }) => ({
      id,
      text: source.slice(start, end),
      label,
    })),
  ).toEqual([
    {
      id: "before-acceptance",
      text: before,
      label: "1 more section: Repeated",
    },
    { id: "after-acceptance", text: after, label: "1 more section: Repeated" },
  ]);
  expect(parseMarkdown).toHaveBeenCalledTimes(1);
});

test("counts the Acceptance criteria checklist up to the next peer heading", () => {
  const acceptance =
    "## Acceptance criteria\n\n- [x] Ship it\n- [ ] Verify it\n\n";
  const prefix = "# Summary\n\n- [x] Before the section\n\n";
  const markdown =
    prefix + acceptance + "## Related work\n\n- [x] After the section";
  const section = acceptanceSection(markdown);

  expect(section).toEqual({
    start: prefix.length,
    end: markdown.indexOf("## Related work"),
    done: 1,
    total: 2,
  });
});

test("recognizes How would you know it worked? in a Setext heading", () => {
  const markdown =
    "How would you *know* it worked?\n--------\n\n1. [X] Verified";
  expect(acceptanceSection(markdown)).toEqual({
    start: 0,
    end: markdown.length,
    done: 1,
    total: 1,
  });
});

test("includes deeper headings and nested checklist items until a higher-level heading", () => {
  const markdown = [
    "### Acceptance",
    "",
    "- [x] Confirmed",
    "  - [ ] Nested check",
    "",
    "#### On a second device",
    "",
    "* [X] Also confirmed",
    "* An ordinary list item",
    "",
    "## Notes",
    "",
    "- [x] Outside the section",
  ].join("\n");

  expect(acceptanceSection(markdown)).toEqual({
    start: 0,
    end: markdown.indexOf("## Notes"),
    done: 2,
    total: 3,
  });
});

test("keeps the first acceptance section even when it has no checklist items", () => {
  const markdown = [
    "## Acceptance notes",
    "",
    "Verify that the ticket opens.",
    "",
    "## Acceptance criteria",
    "",
    "- [x] It opens",
  ].join("\n");

  expect(acceptanceSection(markdown)).toEqual({
    start: 0,
    end: markdown.indexOf("## Acceptance criteria"),
    done: 0,
    total: 0,
  });
});

test("returns no section when only examples contain an acceptance heading", () => {
  const markdown = [
    "# Summary",
    "",
    "- [x] Reviewed",
    "",
    "```markdown",
    "## Acceptance criteria",
    "- [ ] Example",
    "```",
    "",
    "> ## How would you know it worked?",
    "> - [ ] Quoted example",
  ].join("\n");

  expect(acceptanceSection(markdown)).toBeNull();
});

test("reviewCheckSummary extracts Open checks with inline formatting and strips them from summary", () => {
  const markdown = [
    "Implemented the retry loop.",
    "",
    "## Open checks",
    "",
    "- [ ] Run `npm test` on **macOS**",
    "- [ ] Verify *focus* recovery",
  ].join("\n");

  expect(reviewCheckSummary(markdown)).toEqual({
    checks: ["Run npm test on macOS", "Verify focus recovery"],
    summary: "Implemented the retry loop.\n\n",
  });
});

test("reviewCheckSummary deduplicates checks and strips strip-safe unchecked items while keeping checked and linked items", () => {
  const markdown = [
    "Ready for review.",
    "",
    "## Open checks",
    "",
    "- [x] Chromium smoke check",
    "- [ ] Run `cargo test` on Linux",
    "- [ ] Run `cargo test` on Linux",
    "- [ ] Inspect [trace](https://example.com/trace)",
  ].join("\n");

  const result = reviewCheckSummary(markdown);
  expect(result.checks).toEqual(["Run cargo test on Linux", "Inspect trace"]);
  expect(result.summary).toContain("Chromium smoke check");
  expect(result.summary).toContain("[trace](https://example.com/trace)");
  expect(result.summary).not.toContain("Run `cargo test` on Linux");
});
