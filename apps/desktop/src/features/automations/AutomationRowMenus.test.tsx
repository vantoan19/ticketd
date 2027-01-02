// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { AutomationsView } from "@/features/automations/AutomationsView";
import type { Automation, ListedRun } from "@/features/automations/client";
import { ChatClientContext } from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import { selectAutomationView } from "@/test/automation-navigation";
import { renderWithReads } from "@/test/render-with-reads";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
window.DOMMatrixReadOnly = class {
  m22 = 1;
} as unknown as typeof DOMMatrixReadOnly;

const TRIAGE: Automation = {
  id: "automation-1",
  name: "Triage new tickets",
  trigger: { kind: "tag_added", tag: "ready-for-triage" },
  conditions: [],
  steps: [],
  enabled: true,
  arrived_off: false,
  problems: [],
  has_ticket: true,
};
const RUN: ListedRun = {
  id: "run-1",
  automation_id: TRIAGE.id,
  automation_name: TRIAGE.name,
  status: "completed",
  reason: null,
  needs_you: false,
  answer: null,
  automation_deleted: false,
  ticket: { id: "t1", reference: "T-AB1", title: "Fix it" },
  created_at: new Date().toISOString(),
};
let automations: Automation[];
let runs: ListedRun[];
const sent: [string, unknown][] = [];
const writeText = vi.fn(async () => undefined);

beforeEach(() => {
  automations = [TRIAGE];
  runs = [RUN];
  sent.length = 0;
  Object.assign(navigator, { clipboard: { writeText } });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    sent.push([command, args]);
    const { id } = (args ?? {}) as { id?: string };
    switch (command) {
      case "list_projects":
      case "automation_agent_list":
        return [];
      case "automation_list":
        return automations;
      case "automation_run_list_all":
        return runs;
      case "automation_run_list":
        return [];
      case "automation_duplicate":
        return { ...TRIAGE, id: "copy-1", name: "Triage new tickets copy" };
      case "automation_set_enabled":
        return { ...TRIAGE, enabled: false };
      case "automation_delete":
        automations = automations.filter((item) => item.id !== id);
        return null;
      default:
        throw new Error(`unexpected command ${command}`);
    }
  });
});
afterEach(() => {
  cleanup();
  writeText.mockClear();
});

const show = () =>
  renderWithReads(
    <ChatClientContext value={createMockChatClient()}>
      <AutomationsView />
    </ChatClientContext>,
  );

test("Automation and Run rows keep the shared two-line row layout", async () => {
  show();
  const row = await screen.findByRole("button", { name: /Triage new tickets/ });
  expect(row.getAttribute("data-slot")).toBe("item");
  await selectAutomationView("Runs");
  const run = await screen.findByRole("button", { name: /T-AB1/ });
  expect(run.getAttribute("data-slot")).toBe("item");
});

test("right-clicking an Automation row opens its menu, rings the row, and keeps the open pane", async () => {
  show();
  const row = await screen.findByRole("button", { name: /Triage new tickets/ });
  fireEvent.contextMenu(row);

  const menu = screen.getByRole("menu", { name: "Triage new tickets actions" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual([
    "Open↵",
    "Turn off on this computer",
    "Rename…",
    "Duplicate",
    "Delete…",
  ]);
  expect(within(menu).getAllByRole("separator")).toHaveLength(2);
  expect(row.getAttribute("data-ctx-target")).toBe("row");
  expect(screen.queryByRole("region", { name: "Triage new tickets" })).toBe(
    null,
  );

  fireEvent.click(within(menu).getByRole("menuitem", { name: /^Duplicate/ }));
  await waitFor(() =>
    expect(sent.some(([command]) => command === "automation_duplicate")).toBe(
      true,
    ),
  );
});

test("Shift+F10 on a focused Automation row opens the menu, and a switched-off one offers Turn on", async () => {
  automations = [{ ...TRIAGE, enabled: false }];
  show();
  const row = await screen.findByRole("button", { name: /Triage new tickets/ });
  row.focus();
  fireEvent.keyDown(row, { key: "F10", shiftKey: true });
  const menu = await screen.findByRole("menu");
  fireEvent.click(
    within(menu).getByRole("menuitem", { name: "Turn on on this computer" }),
  );
  await waitFor(() =>
    expect(sent).toContainEqual([
      "automation_set_enabled",
      { id: TRIAGE.id, enabled: true },
    ]),
  );
});

test("Delete… from a row asks before it deletes and stays open on failure", async () => {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    sent.push([command, args]);
    switch (command) {
      case "list_projects":
      case "automation_agent_list":
        return [];
      case "automation_list":
        return automations;
      case "automation_run_list_all":
        return runs;
      case "automation_run_list":
        return [];
      case "automation_delete":
        throw new Error("delete blocked");
      default:
        throw new Error(`unexpected command ${command}`);
    }
  });
  show();
  fireEvent.contextMenu(
    await screen.findByRole("button", { name: /Triage new tickets/ }),
  );
  fireEvent.click(screen.getByRole("menuitem", { name: /^Delete…/ }));
  const dialog = await screen.findByRole("dialog", {
    name: "Delete Automation?",
  });
  expect(sent.some(([command]) => command === "automation_delete")).toBe(false);
  fireEvent.click(within(dialog).getByRole("button", { name: /^Delete/ }));
  expect(await within(dialog).findByRole("alert")).toBeTruthy();
  expect(
    screen.getByRole("dialog", { name: "Delete Automation?" }),
  ).toBeTruthy();
});

test("Rename… from a row labels Name and sends the updated name on submit", async () => {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    sent.push([command, args]);
    switch (command) {
      case "list_projects":
      case "automation_agent_list":
        return [];
      case "automation_list":
        return automations;
      case "automation_run_list_all":
        return runs;
      case "automation_update":
        return { ...TRIAGE, name: "Renamed flow" };
      default:
        throw new Error(`unexpected command ${command}`);
    }
  });
  show();
  fireEvent.contextMenu(
    await screen.findByRole("button", { name: /Triage new tickets/ }),
  );
  fireEvent.click(screen.getByRole("menuitem", { name: /^Rename…/ }));
  const dialog = await screen.findByRole("dialog", {
    name: "Rename Automation",
  });
  const input = within(dialog).getByLabelText("Name");
  fireEvent.change(input, { target: { value: "Renamed flow" } });
  fireEvent.click(within(dialog).getByRole("button", { name: "Rename" }));
  await waitFor(() =>
    expect(sent.some(([command]) => command === "automation_update")).toBe(
      true,
    ),
  );
});

test("Delete… from a row asks before it deletes", async () => {
  show();
  fireEvent.contextMenu(
    await screen.findByRole("button", { name: /Triage new tickets/ }),
  );
  fireEvent.click(screen.getByRole("menuitem", { name: /^Delete…/ }));
  const dialog = await screen.findByRole("dialog", {
    name: "Delete Automation?",
  });
  expect(sent.some(([command]) => command === "automation_delete")).toBe(false);
  fireEvent.click(within(dialog).getByRole("button", { name: /^Delete/ }));
  await waitFor(() =>
    expect(sent).toContainEqual(["automation_delete", { id: TRIAGE.id }]),
  );
});

test("a Run row's menu opens the run and copies its ID", async () => {
  show();
  await screen.findByRole("button", { name: /Triage new tickets/ });
  await selectAutomationView("Runs");
  const row = await screen.findByRole("button", { name: /T-AB1/ });
  fireEvent.contextMenu(row);
  const menu = screen.getByRole("menu", { name: "Run on T-AB1 actions" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual(["Open run↵", "Copy run ID"]);
  fireEvent.click(within(menu).getByRole("menuitem", { name: "Copy run ID" }));
  await waitFor(() => expect(writeText).toHaveBeenCalledWith("run-1"));
});
