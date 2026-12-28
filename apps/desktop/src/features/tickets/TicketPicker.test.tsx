// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { TicketPicker } from "@/features/tickets/TicketPicker";
import type { Ticket } from "@/lib/api/client";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView = () => {};
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.clearAllMocks();
});

function ticket(reference: string, title: string): Ticket {
  return {
    id: reference,
    reference,
    title,
    body: "",
    status: "Todo",
    trashed: false,
    tags: [],
    project_id: null,
    plan_id: null,
    availability: null,
    parent: null,
    children: [],
    prerequisites: [],
  };
}

test("an exact reference leads the results and a pick returns the ticket", async () => {
  // Search matches the text "t-kq12" inside another ticket; the exact
  // reference must still come first (list F-07, chat CH-47).
  vi.mocked(invoke).mockImplementation(async (command: string) =>
    command === "show_ticket"
      ? ticket("T-KQ12", "Export CSV")
      : [ticket("T-KQ3", "Mentions T-KQ12 in passing")],
  );
  const onPick = vi.fn();
  render(<TicketPicker onPick={onPick} />);
  fireEvent.change(
    screen.getByLabelText("Search tickets by title or reference"),
    { target: { value: "t-kq12" } },
  );
  expect(screen.queryByRole("option", { name: /T-KQ12/i })).toBeNull();
  await screen.findByRole("option", { name: /Export CSV/ });
  const rows = screen.getAllByRole("option");
  expect(rows.map((row) => row.textContent)).toEqual([
    "T-KQ12Export CSV",
    "T-KQ3Mentions T-KQ12 in passing",
  ]);
  fireEvent.click(rows[0]!);
  expect(onPick).toHaveBeenCalledWith(
    expect.objectContaining({ reference: "T-KQ12" }),
  );
});

test("partial reference without a prefix uses the same global search as the palette", async () => {
  vi.mocked(invoke).mockResolvedValue([ticket("T-FV11", "Older ticket")]);
  render(<TicketPicker onPick={() => {}} />);
  fireEvent.change(
    screen.getByLabelText("Search tickets by title or reference"),
    { target: { value: "fv1" } },
  );
  expect(await screen.findByRole("option", { name: /T-FV11/ })).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("search_tickets", {
    query: "fv1",
    project: null,
    unlinked: false,
    limit: 50,
    offset: 0,
  });
});

test("waits 300 ms before showing Searching tickets", async () => {
  vi.useFakeTimers();
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  render(<TicketPicker onPick={() => {}} />);

  fireEvent.change(
    screen.getByLabelText("Search tickets by title or reference"),
    { target: { value: "slow" } },
  );

  act(() => void vi.advanceTimersByTime(299));
  expect(screen.queryByText("Searching tickets…")).toBeNull();
  expect(screen.queryByText(/No tickets match/)).toBeNull();

  act(() => void vi.advanceTimersByTime(1));
  expect(screen.getByText("Searching tickets…")).toBeTruthy();
});

test("a previous Ticket cannot be selected while a new search is pending or has failed", async () => {
  vi.useFakeTimers();
  const alpha = ticket("T-KQ12", "Alpha result");
  const bravo = ticket("T-KQ13", "Bravo result");
  const failedSearch = new Promise<Ticket[]>((_, reject) => {
    setTimeout(() => reject(new Error("Synthetic search failure")), 1000);
  });
  vi.mocked(invoke)
    .mockResolvedValueOnce([alpha])
    .mockReturnValueOnce(failedSearch)
    .mockResolvedValueOnce([bravo]);
  const onPick = vi.fn();
  render(<TicketPicker onPick={onPick} />);
  const input = screen.getByRole("combobox", { name: "Tickets" });
  const search = async (value: string) => {
    fireEvent.change(input, { target: { value } });
    await act(() => vi.advanceTimersByTimeAsync(300));
  };
  const pressEnter = () => fireEvent.keyDown(input, { key: "Enter" });
  const expectNoPreviousPick = () => {
    expect(screen.queryByRole("option", { name: /Alpha result/ })).toBeNull();
    pressEnter();
    expect(onPick).not.toHaveBeenCalled();
  };

  await search("Alpha");
  expect(screen.getByRole("option", { name: /Alpha result/ })).toBeTruthy();

  await search("Bravo");
  expect(screen.getByText("Searching tickets…")).toBeTruthy();
  expectNoPreviousPick();

  await act(() => vi.advanceTimersByTimeAsync(1000));
  expect(screen.getByText(/^Couldn't search tickets\./)).toBeTruthy();
  expectNoPreviousPick();

  await search("Bravo result");
  expect(screen.getByRole("option", { name: /Bravo result/ })).toBeTruthy();
  fireEvent.keyDown(input, { key: "ArrowDown" });
  pressEnter();
  expect(onPick).toHaveBeenCalledExactlyOnceWith(bravo);
});
