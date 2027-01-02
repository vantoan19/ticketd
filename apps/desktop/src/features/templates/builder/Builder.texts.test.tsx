// @vitest-environment jsdom
/** Opening a template and leaving it must not change any of its text. */
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";
import { TemplatesPage } from "../TemplatesPage";

const bridge = vi.hoisted(() => ({ saves: [] as string[], file: "" }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string, args: Record<string, unknown>) => {
    if (command === "template_drafts")
      return [{ id: "d1", revision: 1, file: bridge.file, missing: [] }];
    if (command === "template_library" || command === "saved_templates")
      return [];
    if (command === "workflow_setup")
      return { ticket_types: [], workflows: [], follows: [] };
    if (command === "workspace_change_token") return 1;
    if (command === "save_template_draft") bridge.saves.push(String(args.file));
    return bridgeDefault(command, args as never);
  },
}));

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.scrollIntoView ??= () => {};

// Markdown an editor would write differently if it wrote it at all.
const odd =
  "Title\n=====\n\n* one\n*   two\n\n1) first\n\n<!-- kept -->\n\n| a |\n|:--|\n| b |  \n\n\nA [link][x].\n\n[x]: https://example.invalid\n";

bridge.file = JSON.stringify({
  ticketd: "template",
  format: 1,
  name: "Odd texts",
  version: 1,
  author: "Mika",
  types: [{ name: "Bug", workflow: "Bug Fixing" }],
  workflows: [
    {
      name: "Bug Fixing",
      steps: [
        {
          name: "Triage",
          kind: "Todo",
          start: true,
          who: { agent: "Folio", starts: "manual", access: "read" },
        },
      ],
    },
  ],
  instructions: [{ name: "Agent guide", read_for: "every ticket", body: odd }],
  agents: [
    { name: "Folio", role: "Fixes", runs_with: "codex", instructions: odd },
  ],
});

afterEach(cleanup);
// The editor loads lazily, and a cold load can outlast a query on a busy machine.
beforeAll(async () => {
  await import("@/features/markdown/MarkdownEditor");
}, 60_000);

test("opening the texts of a draft and leaving them saves nothing", async () => {
  const user = userEvent.setup();
  render(
    <TestReads>
      <StatusLineRegion>
        <TemplatesPage projects={[]} />
      </StatusLineRegion>
    </TestReads>,
  );
  await user.click(await screen.findByRole("button", { name: /^Odd texts/ }));

  for (const [row, panelName, box] of [
    [/Agent guide/, "Agent guide", "What they read"],
    [/Folio/, "Folio", "Instructions"],
  ] as const) {
    await user.click(screen.getByRole("button", { name: row }));
    const panel = screen.getByRole("complementary", { name: panelName });
    await user.click(
      await within(panel).findByRole(
        "textbox",
        { name: box },
        { timeout: 5000 },
      ),
    );
    await user.tab();
    await user.click(
      within(panel).getByRole("button", { name: "Close panel" }),
    );
  }
  await user.click(screen.getByRole("button", { name: "Back to Templates" }));

  expect(bridge.saves).toEqual([]);
});
