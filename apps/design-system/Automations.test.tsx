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
    const run = await screen.findByRole("region", { name: /›\s*T-HL1$/ });
    expect(within(run).getByRole("status").textContent).toBe("Completed");
    const cards = within(run).getByRole("application", { name: "Steps" });
    const failed = within(cards).getByRole("button", {
      name: /Release tester.*Failed/,
    });
    const panel = () =>
      within(run).getByRole("complementary", { name: "Timeline" });
    const timeline = panel();
    failed.focus();
    await user.keyboard("{Enter}");
    expect(
      within(timeline).getByText(
        "The failure path ran and the automation completed.",
      ),
    ).toBeDefined();
    expect(
      within(timeline).queryByRole("button", { name: "Open Chat" }),
    ).toBeNull();
    // Escape in the Timeline closes it and leaves focus on the button for it.
    within(timeline)
      .getByRole("button", { name: /Release tester.*Failed/ })
      .focus();
    await user.keyboard("{Escape}");
    expect(document.activeElement).toBe(
      within(run).getByRole("button", { name: "Show timeline" }),
    );
    failed.focus();
    await user.keyboard("{ArrowDown}{Enter}");
    expect(
      within(panel()).getByRole("button", { current: "step" }).textContent,
    ).toContain("Check the failed run");
    const rerun = within(run).getByRole("button", { name: "Run again" });
    rerun.focus();
    await user.keyboard("{Enter}");
    const failure = within(await within(run).findByRole("alert"));
    expect(
      failure.getByText("Couldn't run this Automation again."),
    ).toBeDefined();
    failure.getByRole("button", { name: "Details" }).focus();
    await user.keyboard("{Enter}");
    expect(failure.getByText(/Only run inspection is available/)).toBeDefined();
    const back = within(run).getByRole("button", { name: "Back to runs" });
    back.focus();
    await user.keyboard("{Enter}");
    expect(document.activeElement).toBe(row);
  },
);
