import "@/test/setup";
import { chooseFilter } from "@/test/filters";
import { composeStories } from "@storybook/react-vite";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeAll, expect, it, vi } from "vitest";
import { preloadAllLazyViews } from "@/app/lazy-view";
import * as stories from "./Tickets.stories";

const { FilteredList } = composeStories(stories);

beforeAll(async () => {
  await preloadAllLazyViews();
}, 30_000);

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

async function openTicket() {
  const observers = new Set<ResizeObserverCallback>();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(private readonly callback: ResizeObserverCallback) {}
      observe(target: Element) {
        if (target.classList.contains("plan-workspace"))
          observers.add(this.callback);
      }
      unobserve() {}
      disconnect() {
        observers.delete(this.callback);
      }
    },
  );
  const resize = (width: number) =>
    act(() => {
      for (const observer of observers) {
        observer(
          [
            {
              target: document.querySelector(".plan-workspace"),
              contentRect: { width },
            } as ResizeObserverEntry,
          ],
          {} as ResizeObserver,
        );
      }
    });
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(1100);
  render(<FilteredList />);
  const row = (await screen.findByText("Review release notes")).closest(
    "button",
  )!;
  const list = document.querySelector(".ticket-scroll")!;
  fireEvent.scroll(list, { target: { scrollTop: 560 } });
  fireEvent.click(row);
  const title = await screen.findByText("Check the published release notes.");
  return { list, row, title, resize };
}

it("returns to the selected Ticket in a scrolled, filtered list", async () => {
  const { list, row, title, resize } = await openTicket();
  resize(480);
  expect(screen.getByLabelText("Back to All tickets")).toBeTruthy();
  resize(1100);
  fireEvent.keyDown(title, { key: "Escape" });
  await waitFor(() => expect(document.activeElement).toBe(row));
  expect(list.scrollTop).toBe(560);
  expect(screen.queryByText("Update account settings")).toBeNull();
}, 30_000);

it("returns focus to the list heading after the open Ticket leaves the filter", async () => {
  const { row } = await openTicket();
  await chooseFilter("Status", "In progress");
  await screen.findByText("Update account settings");
  await waitFor(() => expect(row.isConnected).toBe(false));
  fireEvent.keyDown(screen.getByText("Check the published release notes."), {
    key: "Escape",
  });
  await waitFor(() =>
    expect(document.activeElement?.id).toBe("tickets-heading"),
  );
}, 30_000);

it("opens a long Ticket, expands its notes and returns to the list", async () => {
  const { ReleaseChecklist } = composeStories(stories);
  render(<ReleaseChecklist />);
  const row = (await screen.findByText("Prepare the release handoff")).closest(
    "button",
  )!;
  fireEvent.click(row);
  expect(
    await screen.findByRole("heading", { name: "Acceptance criteria" }),
  ).toBeTruthy();
  const more = screen.getByRole("button", { name: /more sections?/ });
  fireEvent.click(more);
  expect(await screen.findByRole("heading", { name: "Handoff" })).toBeTruthy();
  fireEvent.keyDown(more, { key: "Escape" });
  await waitFor(() => expect(document.activeElement).toBe(row));
}, 30000);

it("shows the filtered Tickets as Board cards", async () => {
  render(<FilteredList />);
  await screen.findByText("Review release notes");
  if (!screen.queryByRole("radio", { name: "Board" }))
    fireEvent.click(screen.getByRole("button", { name: /^Display/ }));
  fireEvent.click(screen.getByRole("radio", { name: "Board" }));
  const todo = await screen.findByRole("region", { name: "Todo column" });
  await waitFor(() =>
    expect(todo.textContent).toContain("Review release notes"),
  );
  expect(todo.textContent).not.toContain("Update account settings");
}, 30000);
