import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { checkDocs, slugifyHeading } from "./check-docs.mjs";

function withFixture(files, fn) {
  const dir = mkdtempSync(path.join(tmpdir(), "check-docs-test-"));
  try {
    for (const [rel, content] of Object.entries(files)) {
      const full = path.join(dir, rel);
      mkdirSync(path.dirname(full), { recursive: true });
      writeFileSync(full, content);
    }
    return fn(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test("slugifyHeading matches GitHub heading anchor rules", () => {
  assert.equal(
    slugifyHeading("Use `ticketd` & friends"),
    "use-ticketd--friends",
  );
  assert.equal(
    slugifyHeading("Set the project context [#project-context]"),
    "set-the-project-context",
  );
  assert.equal(
    slugifyHeading('<a id="7-ticket-detail"></a>Ticket detail'),
    "ticket-detail",
  );
  assert.equal(slugifyHeading("request_id"), "request_id");
  assert.equal(slugifyHeading("_Helpful_ and __bold__"), "helpful-and-bold");
});

test("passes on valid relative links, anchors, balanced parens, encoded paths, and unique ADRs", () => {
  withFixture(
    {
      "README.md": [
        "# Root",
        "See [Guide](docs/guide.md#getting-started), [Custom](docs/guide.md#custom-id), [HTML](docs/guide.md#legacy-id), [Duplicate](docs/guide.md#notes-1), [Underscore](docs/guide.md#request_id), [Parens](docs/guide(v2).md), [Space](docs/my%20guide.md), [Ref][valid-ref], [External](https://example.com), and [Site](/docs/install).",
        "```md",
        "[Ignored in code fence](docs/does-not-exist.md#nope)",
        "```",
        "<!--",
        "[Ignored in multiline comment](docs/commented-out.md)",
        "-->",
        "Inline `[ignored](missing.md)` is skipped.",
        "",
        "[valid-ref]: docs/guide.md#getting-started",
      ].join("\n"),
      "docs/guide.md": [
        "# Guide",
        "Literal `<!-- marker` inside inline code does not swallow headings.",
        "## Getting started",
        "## Custom heading [#custom-id]",
        '<a id="legacy-id"></a>',
        "## `request_id`",
        "## Notes",
        "## Notes",
      ].join("\n"),
      "docs/guide(v2).md": "# Version 2\n",
      "docs/my guide.md": "# Spaced\n",
      "docs/adr/README.md": "# ADRs\n",
      "docs/adr/0001-first-decision.md": "# First\n",
      "docs/adr/0002-second-decision.md": "# Second\n",
    },
    (dir) => {
      const res = checkDocs(dir);
      assert.deepEqual(res.errors, []);
      assert.equal(res.checkedMarkdownFiles, 7);
      assert.equal(res.checkedAdrs, 2);
    },
  );
});

test("reports broken inline/reference links, missing anchors, and inline-code fake HTML anchors", () => {
  withFixture(
    {
      "README.md": [
        "See [Missing](docs/missing.md), [Bad anchor](docs/guide.md#nope), [Ghost](docs/guide.md#ghost), [Bad %](docs/bad%ZZ.md), and [Ref][broken-ref].",
        "",
        "[broken-ref]: docs/missing-ref.md",
      ].join("\n"),
      "docs/guide.md": [
        "# Guide",
        "## Real section",
        'Inline example `<a id="ghost"></a>` is not a real anchor.',
      ].join("\n"),
    },
    (dir) => {
      const res = checkDocs(dir);
      assert.equal(res.errors.length, 5);
      assert.match(res.errors[0], /broken link \(docs\/missing\.md\)/);
      assert.match(res.errors[1], /broken anchor \(docs\/guide\.md#nope\)/);
      assert.match(res.errors[2], /broken anchor \(docs\/guide\.md#ghost\)/);
      assert.match(res.errors[3], /broken link \(docs\/bad%ZZ\.md\)/);
      assert.match(res.errors[4], /broken link \(docs\/missing-ref\.md\)/);
    },
  );
});

test("reports duplicate and malformed ADR filenames", () => {
  withFixture(
    {
      "docs/adr/0001-alpha.md": "# Alpha\n",
      "docs/adr/0001-beta.md": "# Beta\n",
      "docs/adr/bad-name.md": "# Bad\n",
    },
    (dir) => {
      const res = checkDocs(dir);
      assert.equal(res.errors.length, 2);
      assert.match(res.errors[0], /duplicate ADR number 0001/);
      assert.match(res.errors[1], /ADR filename must match NNNN-slug\.md/);
    },
  );
});

test("enforces size cap on root and docs files while honoring allowlist", () => {
  withFixture(
    {
      "docs/exports/huge.pdf": "x".repeat(200),
      "docs/allowed.bin": "x".repeat(200),
      "crates/ok.txt": "x".repeat(200),
    },
    (dir) => {
      const res = checkDocs(dir, {
        maxBytes: 100,
        sizeAllowlist: new Set(["docs/allowed.bin"]),
      });
      assert.equal(res.errors.length, 1);
      assert.match(res.errors[0], /docs\/exports\/huge\.pdf.*exceeds 100-byte/);
    },
  );
});
