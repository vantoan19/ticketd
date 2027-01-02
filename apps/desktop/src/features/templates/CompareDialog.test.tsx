// @vitest-environment jsdom
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";

import { CompareDialog } from "./CompareDialog";
import { readTemplate } from "./template-file";

afterEach(cleanup);

const template = (name: string, proof: string) =>
  readTemplate(
    JSON.stringify({
      name,
      author: "A",
      for: `${name} work.`,
      types: [{ name: "Bug", workflow: "Fixing" }],
      workflows: [
        {
          name: "Fixing",
          steps: [
            { name: "Open", kind: "Todo", who: { agent: "Tess" } },
            {
              name: "Review",
              kind: "In review",
              who: "you",
              about: "Look at the evidence and decide.",
            },
          ],
        },
      ],
      agents: [{ name: "Tess", role: "Fixes", instructions: "Fix." }],
      examples: [
        {
          type: "Bug",
          title: `${name} example`,
          result: { lead: "Done", text: "Text", proof },
        },
      ],
    }),
  );

it("says what two templates bring side by side, and opens one by keyboard", async () => {
  const user = userEvent.setup();
  const opened = vi.fn();
  render(
    <CompareDialog
      templates={[
        template("Engineer", "a regression check"),
        template("QA", "12 passed"),
      ]}
      onClose={() => {}}
      onOpen={opened}
    />,
  );

  const dialog = screen.getByRole("dialog", { name: "Compare templates" });
  const said = within(dialog);
  expect(said.getByText("Engineer work.")).toBeTruthy();
  expect(said.getByText("QA work.")).toBeTruthy();
  expect(said.getAllByText("Fixing · 2 steps")).toHaveLength(2);
  expect(said.getByText("You see: 12 passed")).toBeTruthy();
  expect(said.getAllByText(/1\sworkflow · 1\sAgent/)).toHaveLength(2);
  expect(
    said.getByRole("combobox", { name: "First template" }).textContent,
  ).toContain("Engineer");

  said.getByRole("button", { name: "Open QA" }).focus();
  await user.keyboard("{Enter}");
  expect(opened).toHaveBeenCalledWith("qa");
});
