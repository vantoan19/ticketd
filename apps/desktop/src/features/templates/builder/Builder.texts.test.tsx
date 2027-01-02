// @vitest-environment jsdom
/** Opening a template and leaving it must not change any of its text. */
import {
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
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
      return [
        {
          id: "d1",
          revision: 1,
          file: bridge.file,
          missing: [],
          chat_id: null,
          before: null,
        },
      ];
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

// Markdown an editor would write differently if it wrote it at all. The rich
// editor takes the first; the second has what it only shows as source.
const loose = "Title\n=====\n\n* one\n*   two\n\n1) first\n\n\nlast  \n";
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
    { name: "Folio", role: "Fixes", runs_with: "codex", instructions: loose },
  ],
});

afterEach(cleanup);
// The editor loads lazily, and a cold load can outlast a query on a busy machine.
beforeAll(async () => {
  await import("@/features/markdown/MarkdownEditor");
}, 60_000);

test(
  "opening the texts of a draft and leaving them saves nothing",
  { timeout: 30_000 },
  async () => {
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
      const text = await waitFor(
        () => {
          const found = within(panel)
            .getAllByLabelText(new RegExp(`^${box}( source)?$`))[0]!
            .querySelector<HTMLElement>('[contenteditable="true"]');
          expect(found).not.toBeNull();
          return found!;
        },
        { timeout: 10_000 },
      );
      await user.click(text);
      // No Tab: in the source editor Tab is a person indenting a line.
      await user.click(
        within(panel).getByRole("button", { name: "Close panel" }),
      );
    }
    await user.click(screen.getByRole("button", { name: "Back to Templates" }));

    expect(bridge.saves).toEqual([]);
  },
);
