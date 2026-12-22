import { composeStories } from "@storybook/react-vite";
import { cleanup, render, screen, within } from "@testing-library/react";
import { userEvent } from "storybook/test";
import { afterEach, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { selectAutomationView } from "@/test/automation-navigation";
import * as stories from "./Automations.stories";

vi.mock("@/features/attachments/pdf-document", () => ({}));
const { InspectCompletedRun } = composeStories(stories);

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it(
  "inspects the completed run with the keyboard and returns to its row",
  { timeout: 30_000 },
  async () => {
    vi.stubGlobal(
      "DOMMatrixReadOnly",
      class {
        m22 = 1;
      },
    );
    const user = userEvent.setup();
    render(
      <TooltipProvider>
        <InspectCompletedRun />
      </TooltipProvider>,
    );
    await selectAutomationView("Runs");
    const list = screen.getByRole("region", { name: "Run list" });
    const row = await within(list).findByRole("button", {
      name: /T-HL1\b.*Completed/,
    });
    row.focus();
    await user.keyboard("{Enter}");
    expect(row.getAttribute("aria-current")).toBe("true");
    const run = await screen.findByRole("region", { name: /Run on T-HL1/ });
    expect(within(run).getByRole("status").textContent).toBe("Completed");
    const timeline = within(run).getByRole("list", {
      name: "Execution timeline",
    });
    const failed = within(timeline).getByRole("button", {
      name: /Release tester.*Failed/,
    });
    failed.focus();
    await user.keyboard("{Enter}");
    const step = within(run).getByRole("complementary", { name: "Run agent" });
    expect(
      within(step).getByText("The run went on down this step’s failure path."),
    ).toBeDefined();
    expect(
      within(step).queryByRole("button", { name: "Open Chat" }),
    ).toBeNull();
    await user.keyboard("{Escape}");
    expect(document.activeElement).toBe(failed);
    await user.keyboard("{ArrowDown}{Enter}");
    expect(
      within(run).getByRole("complementary", { name: "Notify me" }),
    ).toBeDefined();
    await user.keyboard("{Escape}");
    const rerun = within(run).getByRole("button", { name: "Run again" });
    rerun.focus();
    await user.keyboard("{Enter}");
    expect(
      await within(run).findByText(/Only run inspection is available/),
    ).toBeDefined();
    const back = within(run).getByRole("button", { name: "Back to runs" });
    back.focus();
    await user.keyboard("{Enter}");
    expect(document.activeElement).toBe(row);
  },
);
