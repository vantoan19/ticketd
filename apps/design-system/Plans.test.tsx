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
it("opens on the tickets, keeps Plan updates in the Plan record and returns from a selected ticket", async () => {
  open(1200);
  // Design v4: the Plan opens on Tickets under a Plan | Tickets switch.
  const rail = within(
    await screen.findByRole("complementary", { name: "Plan tickets" }),
  );
  expect(rail.queryByText("Release review scheduled.")).toBeNull();
  fireEvent.click(
    (
      await rail.findAllByRole("button", { name: /Review keyboard access/ })
    )[0]!,
  );
  const detail = await screen.findByText(
    "Check the return shortcut in the narrow reader.",
  );
  fireEvent.keyDown(detail, { key: "Escape" });
  expect(
    await screen.findByRole("complementary", { name: "Plan tickets" }),
  ).toBeTruthy();

  fireEvent.click(screen.getByRole("radio", { name: /^Plan/ }));
  const record = within(await screen.findByLabelText("Plan record"));
  expect(
    (await record.findAllByText("Release review scheduled.")).length,
  ).toBeGreaterThan(0);
  // Member files live in Details' "Files from tickets", never in the record.
  expect(record.queryByText("Keyboard checklist")).toBeNull();
}, 30000);

it("switches between the Plan and its members at a narrow width", async () => {
  open(700);
  const tickets = await screen.findByRole("radio", { name: /^Tickets/ });
  const plan = screen.getByRole("radio", { name: /^Plan/ });
  fireEvent.click(tickets);
  expect(tickets.getAttribute("aria-checked")).toBe("true");
  expect(
    await screen.findByRole("complementary", { name: "Plan tickets" }),
  ).toBeTruthy();
  fireEvent.click(plan);
  expect(plan.getAttribute("aria-checked")).toBe("true");
  expect(
    screen.queryByRole("complementary", { name: "Plan tickets" }),
  ).toBeNull();
}, 30000);

it("shows each member in its own Plan Board column", async () => {
  open(1500);
  await screen.findByLabelText("Plan record");
  // With Details open beside it, the Plan header folds its views into a menu.
  fireEvent.keyDown(
    await screen.findByRole("button", { name: /^(Overview|List|Board|Flow)$/ }),
    { key: "Enter" },
  );
  fireEvent.click(await screen.findByRole("menuitemradio", { name: "Board" }));
  const review = within(
    await screen.findByRole("region", { name: "In review column" }),
  );
  expect(await review.findByText("Review keyboard access")).toBeTruthy();
  expect(review.queryByText("Publish the guide")).toBeNull();
}, 30000);
