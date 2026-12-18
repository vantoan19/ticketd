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
import { DocumentPicker } from "./DocumentPicker";
import { RecordPicker } from "./RecordPicker";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

afterEach(() => {
  vi.useRealTimers();
  cleanup();
  vi.mocked(invoke).mockReset();
});

test("refreshing the same query hides stale choices and waits for the new result", async () => {
  const match = {
    groups: [
      { records: [{ kind: "project" as const, key: "p1", title: "API" }] },
    ],
  };
  let finish!: (result: typeof match) => void;
  const search = vi
    .fn()
    .mockResolvedValueOnce({ groups: [] })
    .mockResolvedValueOnce(match)
    .mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    );
  const onPick = vi.fn();
  const picker = (revision: number) => (
    <RecordPicker
      things="Projects"
      revision={revision}
      search={search}
      onPick={onPick}
    />
  );
  const { rerender } = render(picker(0));
  await screen.findByText("No Projects yet");
  const input = screen.getByRole("combobox");
  fireEvent.change(input, { target: { value: "API" } });
  await screen.findByRole("option", { name: "API" });

  vi.useFakeTimers();
  rerender(picker(1));
  expect(screen.queryByRole("status")).toBeNull();
  act(() => vi.advanceTimersByTime(299));
  expect(search).toHaveBeenCalledTimes(3);
  expect(screen.queryByRole("status")).toBeNull();
  expect(screen.queryByRole("option", { name: "API" })).toBeNull();
  expect(screen.queryByText("No Projects match “API”")).toBeNull();
  fireEvent.keyDown(input, { key: "Enter" });
  expect(onPick).not.toHaveBeenCalled();

  act(() => vi.advanceTimersByTime(1));
  expect(screen.getByRole("status").textContent).toBe("Searching…");

  await act(async () => finish(match));
  fireEvent.click(screen.getByRole("option", { name: "API" }));
  expect(onPick).toHaveBeenCalledWith(match.groups[0]?.records[0]);
  expect(screen.queryByRole("status")).toBeNull();
});

test("a failed Document search reports the failure and reserves empty copy for a later successful search", async () => {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "recent_documents")
      return [{ id: "doc", heading: "Proposal" }];
    if (
      command === "search_documents" &&
      Reflect.get(args ?? {}, "query") === "P"
    )
      throw { code: "failed", message: "Read failed" };
    return [];
  });
  render(<DocumentPicker onPick={vi.fn()} />);
  await screen.findByRole("option", { name: "Proposal" });

  const input = screen.getByRole("combobox");
  fireEvent.change(input, { target: { value: "P" } });
  expect((await screen.findByRole("alert")).textContent).toContain(
    "Couldn't search Documents",
  );
  expect(screen.queryByRole("option", { name: "Proposal" })).toBeNull();
  expect(screen.queryByText("No Documents match “P”")).toBeNull();

  fireEvent.change(input, { target: { value: "Missing" } });
  expect(screen.queryByRole("alert")).toBeNull();
  expect(await screen.findByText("No Documents match “Missing”")).toBeTruthy();
});

test("grouped RecordPicker separates titled groups with hairlines and aligns ticket references", async () => {
  const search = vi.fn().mockResolvedValue({
    groups: [
      {
        heading: "Linked to this ticket",
        records: [
          {
            kind: "ticket" as const,
            key: "ticket:T-KQ1",
            reference: "T-KQ1",
            title: "Ship unified pickers",
            status: "In progress",
          },
        ],
      },
      {
        heading: "Recent",
        records: [
          {
            kind: "document" as const,
            key: "doc:1",
            title: "Design spec",
          },
        ],
      },
    ],
  });
  render(
    <RecordPicker
      things="tickets and Documents"
      search={search}
      onPick={vi.fn()}
    />,
  );

  await screen.findByRole("option", { name: /T-KQ1/ });
  expect(screen.getByText("Linked to this ticket")).toBeTruthy();
  expect(screen.getByText("Recent")).toBeTruthy();
  expect(screen.getByText("T-KQ1").dataset.slot).toBe("reference");
  expect(screen.getAllByRole("separator")).toHaveLength(1);
});
