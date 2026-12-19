// @vitest-environment jsdom
import { vi } from "vitest";

vi.mock(
  "@/lib/feature-availability",
  async () => (await import("./app-test-mocks")).graphAvailability,
);
vi.mock(
  "@tauri-apps/api/core",
  async () => (await import("./app-test-mocks")).tauriCoreMock,
);
vi.mock("@/lib/sync-api", async (original) => ({
  ...(await original<typeof import("@/lib/sync-api")>()),
  onSyncStatus: (await import("./app-test-mocks")).onSyncStatusMock,
}));
vi.mock("@/features/tickets/DependencyGraph", () => ({ default: () => null }));
vi.mock(
  "@/components/layout/launch",
  async () => (await import("./app-test-mocks")).launchMock,
);
vi.mock(
  "@uiw/react-codemirror",
  async () => (await import("./app-test-mocks")).codeMirrorMock,
);

import { act, fireEvent, render, screen } from "@testing-library/react";
import { expect, test } from "vitest";
import { App } from "@/app/App";
import { bridgeDefault } from "@/test/bridge-defaults";
import { bridge, bulkTicket, setupAppTestLifecycle } from "./app-test-harness";

setupAppTestLifecycle();

// A confirmed Todo to Done edit, from each entry point, with the next List read
// held: the loaded row and the open ticket agree before that read returns.
function serve() {
  let current = bulkTicket(1, { reference: "T-FV1", title: "Edit target" });
  let held: Promise<unknown> | null = null;
  let release: () => void = () => {};
  bridge.invoke.mockImplementation(
    (command: string, args?: { patch?: { status?: string } }) => {
      if (command === "find_tickets") {
        const answer = [current];
        return held ? held.then(() => answer) : Promise.resolve(answer);
      }
      // Held with the List, so only the write report can show the open ticket.
      if (command === "show_ticket")
        return held ? held.then(() => current) : current;
      if (command === "change_ticket") {
        current = { ...current, status: args?.patch?.status ?? current.status };
        held = new Promise<void>((resolve) => {
          release = resolve;
        });
        return current;
      }
      return bridgeDefault(command);
    },
  );
  return { release: () => release() };
}
const turn = () =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
const rowStatus = () =>
  screen
    .getByRole("button", { name: /Edit target/ })
    .getAttribute("data-status");

test("a palette edit shows Done on the row and the matching Open Ticket while the next List read is held, and stays after it returns", async () => {
  vi.useFakeTimers();
  const server = serve();
  render(<App />);
  await turn();
  // The same Ticket is open beside the List.
  fireEvent.click(screen.getByRole("button", { name: /Edit target/ }));
  await turn();
  expect(screen.getByRole("button", { name: "Status: Todo" })).toBeTruthy();
  const row = screen.getByRole("button", { name: /Edit target/ });
  row.focus();
  fireEvent.keyDown(row, { key: "s" });
  await turn();
  fireEvent.keyDown(
    screen.getByRole("combobox", { name: "Search tickets and destinations" }),
    { key: "4" },
  );
  for (let i = 0; i < 4; i += 1) await turn();
  expect(screen.getByText("Moved T-FV1 to Done")).toBeTruthy();
  expect(rowStatus()).toBe("Done");
  expect(screen.getByRole("button", { name: "Status: Done" })).toBeTruthy();
  server.release();
  for (let i = 0; i < 4; i += 1) await turn();
  expect(rowStatus()).toBe("Done");
  expect(screen.getByRole("button", { name: "Status: Done" })).toBeTruthy();
});

test("an Open Ticket edit shows Done on the row and the open ticket while the next List read is held, and stays after it returns", async () => {
  vi.useFakeTimers();
  const server = serve();
  render(<App />);
  await turn();
  fireEvent.click(screen.getByRole("button", { name: /Edit target/ }));
  await turn();
  fireEvent.click(screen.getByRole("button", { name: "Status: Todo" }));
  await turn();
  fireEvent.click(screen.getByRole("option", { name: "Done" }));
  for (let i = 0; i < 4; i += 1) await turn();
  expect(rowStatus()).toBe("Done");
  expect(screen.getByRole("button", { name: "Status: Done" })).toBeTruthy();
  server.release();
  for (let i = 0; i < 4; i += 1) await turn();
  expect(rowStatus()).toBe("Done");
  expect(screen.getByRole("button", { name: "Status: Done" })).toBeTruthy();
});
