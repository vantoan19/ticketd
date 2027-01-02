import { expect, it } from "vitest";

import type { TemplatePreview } from "./api";
import { dialogRows } from "./choice";
import type { Template } from "./template-file";

it("says which topic keeps the words already written here", () => {
  const preview = {
    added: [],
    existing: [],
    unavailable: [
      {
        part: "instructions",
        name: "Evidence",
        detail: { topic: "evidence", title: "Instructions for evidence" },
      },
    ],
  } as unknown as TemplatePreview;
  const template = {
    data: { types: [], workflows: [], agents: [] },
  } as unknown as Template;

  expect(dialogRows(preview, template)).toEqual([
    {
      part: "instructions",
      label: "Instructions",
      added: "",
      names: [],
      notes: ["Your instructions for evidence keep their own text."],
    },
  ]);
});
