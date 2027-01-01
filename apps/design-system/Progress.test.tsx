import * as evidence from "@/features/tickets/Evidence.stories";
import { TooltipProvider } from "@/components/ui/tooltip";
import * as activity from "@/features/tickets/Activity.stories";
import * as plans from "@/features/plans/PlanProgress.stories";
import { composeStories } from "@storybook/react-vite";
import {
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { userEvent } from "storybook/test";
import { afterEach, expect, it } from "vitest";
import * as status from "@/features/tickets/StatusIcon.stories";

afterEach(cleanup);
it("names each status once and keeps canceled and duplicate distinct from Done", () => {
  const { Comparison, Standalone } = composeStories(status);
  const { unmount } = render(<Comparison />);
  for (const label of [
    "Todo",
    "In progress",
    "In review",
    "Done",
    "Canceled",
    "Duplicate",
  ]) {
    expect(screen.getByText(label)).toBeDefined();
  }
  expect(screen.queryByRole("img")).toBeNull();
  unmount();
  render(<Standalone />);
  expect(screen.getByRole("img", { name: "In review" })).toBeDefined();
});
it("names and colors the standalone icon with the Project status", () => {
  const { NamedStatus } = composeStories(status);
  render(<NamedStatus />);
  const icon = screen.getByRole("img", { name: "Fixing" });
  expect(icon.getAttribute("data-status")).toBe("In progress");
  expect(icon.getAttribute("data-color")).toBe("teal");
});
it("counts only active and completed work and describes the split in words", () => {
  const { UnderReview, NoCountableWork } = composeStories(plans);
  const { unmount } = render(<UnderReview />);
  expect(
    screen.getByRole("img", {
      name: "Release readiness, 3 of 7 done, 2 moving",
    }),
  ).toBeDefined();
  expect(
    screen.getByText("3 done · 1 in review · 1 in progress · 2 todo"),
  ).toBeDefined();
  unmount();
  render(<NoCountableWork />);
  expect(
    screen.getByRole("img", {
      name: "Release readiness, 0 of 0 done, 0 moving",
    }),
  ).toBeDefined();
  expect(screen.getByText("No countable tickets")).toBeDefined();
});
it(
  "opens the linked Activity document with Enter and returns focus after Escape",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    const { ReviewUpdate } = composeStories(activity);
    render(<ReviewUpdate />);
    const open = screen.getByRole("button", {
      name: "Attached: Release checklist",
    });
    open.focus();
    await user.keyboard("{Enter}");
    expect(
      await screen.findByRole("dialog", { name: "Release checklist" }),
    ).toBeDefined();
    await user.keyboard("{Escape}");
    await waitFor(() => expect(document.activeElement).toBe(open));
  },
);
it(
  "compares verification outcomes with the current result first",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    const { Verification } = composeStories(evidence);
    render(
      <TooltipProvider>
        <Verification />
      </TooltipProvider>,
    );
    const trigger = screen.getByRole("button", { name: "2 versions" });
    trigger.focus();
    await user.keyboard("{Enter}");
    const timeline = screen.getByRole("list", {
      name: "Versions of Keyboard checks",
    });
    const [current, previous] = within(timeline).getAllByRole("listitem");
    expect(current?.textContent).toContain("Passed");
    expect(current?.textContent).toContain("Current");
    expect(previous?.textContent).toContain("Failed");
    await user.keyboard(" ");
    expect(trigger.getAttribute("aria-expanded")).toBe("false");
    expect(
      screen.queryByRole("list", { name: "Versions of Keyboard checks" }),
    ).toBeNull();
  },
);

it("names the Activity strip with the visible document action and describes its trash status", () => {
  const { DocumentInTrash } = composeStories(activity);
  render(<DocumentInTrash />);
  expect(
    screen.getByRole("button", {
      name: "Details: Release checklist · Document Open",
      description: "In Trash",
    }),
  ).toBeDefined();
});
