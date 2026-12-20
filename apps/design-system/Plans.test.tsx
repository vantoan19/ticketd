import { composeStories } from "@storybook/react-vite";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import * as stories from "./Plans.stories";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function open(width: number) {
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(width);
  const { Overview } = composeStories(stories);
  render(
    <TooltipProvider>
      <Overview />
    </TooltipProvider>,
  );
}
it("keeps Plan updates apart from member files and returns from a selected ticket", async () => {
  open(1200);
  const record = within(await screen.findByLabelText("Plan record"));
  const rail = within(
    await screen.findByRole("complementary", { name: "Plan tickets" }),
  );
  expect(
    (await record.findAllByText("Release review scheduled.")).length,
  ).toBeGreaterThan(0);
  expect(rail.queryByText("Release review scheduled.")).toBeNull();
  expect(
    await rail.findByRole("button", { name: "Keyboard checklist, TXT" }),
  ).toBeTruthy();
  expect(record.queryByText("Keyboard checklist")).toBeNull();
  fireEvent.click(
    (
      await rail.findAllByRole("button", { name: /Review keyboard access/ })
    )[0]!,
  );
  const detail = await screen.findByText(
    "Check the return shortcut in the narrow reader.",
  );
  expect(screen.queryByLabelText("Plan record")).toBeNull();
  fireEvent.keyDown(detail, { key: "Escape" });
  expect(await screen.findByLabelText("Plan record")).toBeTruthy();
}, 30000);

it("switches between the Plan and its members at a narrow width", async () => {
  open(700);
  const tickets = await screen.findByRole("radio", { name: /^Tickets/ });
  const plan = screen.getByRole("radio", { name: /^Plan/ });
  expect(plan.getAttribute("aria-checked")).toBe("true");
  fireEvent.click(tickets);
  expect(
    await screen.findByRole("complementary", { name: "Plan tickets" }),
  ).toBeTruthy();
  fireEvent.click(plan);
  expect(
    screen.queryByRole("complementary", { name: "Plan tickets" }),
  ).toBeNull();
}, 30000);

it("shows each member in its own Plan Board column", async () => {
  open(1500);
  await screen.findByLabelText("Plan record");
  fireEvent.click(await screen.findByRole("radio", { name: "Board" }));
  const review = within(
    await screen.findByRole("region", { name: "In review column" }),
  );
  expect(await review.findByText("Review keyboard access")).toBeTruthy();
  expect(review.queryByText("Publish the guide")).toBeNull();
}, 30000);
