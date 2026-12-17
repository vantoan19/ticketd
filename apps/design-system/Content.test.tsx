import { TooltipProvider } from "@/components/ui/tooltip";
import * as canvas from "./Canvas.stories";
import * as board from "./Board.stories";
import { composeStories } from "@storybook/react-vite";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { userEvent } from "storybook/test";
import { afterEach, expect, it } from "vitest";
import * as reading from "./Reading.stories";

afterEach(cleanup);

it(
  "recovers an unavailable reader and refreshes without replacing the scroll host",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    const { Unavailable } = composeStories(reading);
    render(<Unavailable />);
    const retry = screen.getByRole("button", { name: /Retry/ });
    retry.focus();
    await user.keyboard("{Enter}");
    const article = screen.getByRole("article", { name: "Release checklist" });
    const refresh = screen.getByRole("button", { name: "Refresh" });
    expect(document.activeElement).toBe(refresh);
    await user.keyboard("{Enter}");
    expect(screen.getByText("Refreshing…")).toBeDefined();
    expect(screen.getByRole("article")).toBe(article);
    await user.keyboard("{Enter}");
    expect(screen.getByText("Up to date")).toBeDefined();
    expect(screen.getByRole("article")).toBe(article);
  },
);

it(
  "reorders by keyboard, then cancels a move across columns without losing focus",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    const { Rearrange } = composeStories(board);
    render(<Rearrange />);
    const todo = screen.getByRole("list", { name: "Todo" });
    const card = screen.getByRole("button", { name: "Review notes" });
    card.focus();
    await user.keyboard(" {ArrowDown} ");
    expect(within(todo).getAllByRole("button")[1]).toBe(card);
    await user.keyboard(" {ArrowRight}");
    expect(within(todo).queryByText("Review notes")).toBeNull();
    await user.keyboard("{Escape}");
    const restored = within(todo).getByRole("button", { name: "Review notes" });
    expect(document.activeElement).toBe(restored);
    expect(within(todo).getAllByRole("button")[1]).toBe(restored);
  },
);

it(
  "clears a canvas filter and keeps the selected node during refresh",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    const { Filtered } = composeStories(canvas);
    render(
      <TooltipProvider>
        <Filtered />
      </TooltipProvider>,
    );
    await user.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(
      screen.getByRole("separator", { name: "Resize canvas" }),
    ).toBeDefined();
    const choose = within(
      screen.getByRole("region", { name: "Selection" }),
    ).getByRole("button", { name: /Verify build/ });
    choose.focus();
    await user.keyboard("{Enter}");
    const details = screen.getByRole("region", { name: "Selection" });
    expect(within(details).getByText("Selected · Verify build")).toBeDefined();
    await user.click(screen.getByRole("button", { name: "Refresh" }));
    expect(within(details).getByText("Selected · Verify build")).toBeDefined();
  },
);

it("drops a card into a different lane and leaves interrupted drags in place", () => {
  const { Rearrange } = composeStories(board);
  render(<Rearrange />);
  const todo = screen.getByRole("list", { name: "Todo" });
  const target = screen.getByRole("list", { name: "In progress" });
  const card = within(todo).getByRole("button", { name: "Review notes" });
  const dataTransfer = { setData: () => {} };
  fireEvent.dragStart(card, { dataTransfer });
  fireEvent.dragEnd(card);
  expect(within(todo).getByRole("button", { name: "Review notes" })).toBe(card);
  fireEvent.dragStart(card, { dataTransfer });
  fireEvent.dragOver(target, { dataTransfer });
  fireEvent.drop(target, { dataTransfer, clientY: 100 });
  expect(within(todo).queryByText("Review notes")).toBeNull();
  expect(document.activeElement).toBe(
    within(target).getByRole("button", { name: "Review notes" }),
  );
});
