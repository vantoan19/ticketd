import { expect, test } from "vitest";
import type { ArtifactOlderGroup } from "@/lib/api/artifact-organize";
import {
  choiceOf,
  currentFiles,
  draftOf,
  moveRow,
  ready,
  versionLabel,
} from "./older-draft";
import { olderGroup } from "./test-fixtures";

const group: ArtifactOlderGroup = olderGroup();

test("an uncertain File stays out until it is chosen", () => {
  const draft = draftOf(group);
  expect(draft.rows.map((row) => versionLabel(draft, row))).toEqual([
    "v1",
    "v2 · Current",
    "Keep separate",
  ]);
  expect(choiceOf(group, draft).added).toEqual([]);
});

test("the order and the chosen Files are the person's", () => {
  const moved = moveRow(draftOf(group), 1, -1);
  const rows = moved.rows.map((row) => ({ ...row, chosen: true }));
  const choice = choiceOf(group, { ...moved, rows });
  expect(choice.steps.map((step) => step.filename)).toEqual([
    "checkout-v2.html",
    "checkout-v1.html",
    "receipt.html",
  ]);
  expect(choice.added).toEqual([group.uncertain[0]?.proposal]);
});

test("one File is not a group", () => {
  const draft = draftOf(group);
  draft.rows[1]!.chosen = false;
  expect(ready(draft)).toBe(false);
});

test("current holds the newest File of every member", () => {
  const steps = ["report.pdf", "report.pptx", "report.pdf"].map(
    (name, index) => ({
      filename: `${index} ${name}`,
      member: {
        name,
        role: "file",
        file_id: `file-${index}`,
        revision_id: `revision-${index}`,
      },
    }),
  );
  const many = { ...group, steps };
  expect(currentFiles(many, draftOf(many))).toEqual([
    "2 report.pdf",
    "1 report.pptx",
  ]);
});
