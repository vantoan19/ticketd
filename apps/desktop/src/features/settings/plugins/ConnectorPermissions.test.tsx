// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render as renderScreen,
  screen,
  within,
} from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, expect, test, vi } from "vitest";
import { ConnectorPermissions } from "./ConnectorPermissions";

import type { ReactElement } from "react";
import { TestReads } from "@/lib/workspace-reads/testing";
import { deferred } from "@/lib/workspace-reads/test-support";

function render(view: ReactElement) {
  return renderScreen(view, { wrapper: TestReads });
}

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

test("a remembered choice is dated and can be taken back for one tool", async () => {
  const key = {
    connector: "linear",
    tool: "list_issues",
    kind: "read",
    revision: "f4beea9b-038b-4cd0-a3b6-3591f68b0001",
  };
  const remembered = {
    ...key,
    description: "Read issues",
    choice: "allow",
    review: null,
    always_at: "2026-12-24T09:00:00Z",
  };
  const added = {
    ...remembered,
    tool: "get_project",
    choice: "block",
    review: "new",
    always_at: null,
  };
  vi.mocked(invoke)
    .mockResolvedValueOnce([remembered, added])
    .mockResolvedValueOnce([
      { ...remembered, choice: "ask", always_at: null },
      added,
    ])
    .mockResolvedValue([
      { ...remembered, choice: "ask", always_at: null },
      added,
    ]);
  render(<ConnectorPermissions connectorId="linear" />);
  fireEvent.click(await screen.findByRole("button", { name: "Read" }));
  expect(screen.getByText(/You chose Always allow in a Chat/)).toBeTruthy();
  expect(screen.getByText("New tool. Blocked until you choose.")).toBeTruthy();

  const row = within(screen.getByRole("radiogroup", { name: "List issues" }));
  fireEvent.click(row.getByRole("radio", { name: "Ask" }));
  expect(
    await screen.findByText(
      "In your Chats, 1 asks first and 1 is blocked out of 2 tools.",
    ),
  ).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("choose_connector_tool_settings", {
    connectorId: "linear",
    kind: "read",
    choice: "ask",
    tool: key,
  });
  expect(screen.queryByText(/You chose Always allow in a Chat/)).toBeNull();
});

test("the summary uses singular wording as a single tool changes permission", async () => {
  const tool = {
    connector: "linear",
    tool: "list_issues",
    kind: "read",
    revision: "f4beea9b-038b-4cd0-a3b6-3591f68b0001",
    description: "Read issues",
    choice: "allow",
    review: null,
    always_at: null,
  };
  vi.mocked(invoke)
    .mockResolvedValueOnce([tool])
    .mockResolvedValueOnce([{ ...tool, choice: "ask" }])
    .mockResolvedValue([{ ...tool, choice: "block" }]);

  render(<ConnectorPermissions connectorId="linear" />);
  expect(
    await screen.findByText(
      "In your Chats, 1 runs without asking out of 1 tool.",
    ),
  ).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Read" }));
  const row = within(screen.getByRole("radiogroup", { name: "List issues" }));
  fireEvent.click(row.getByRole("radio", { name: "Ask" }));
  expect(
    await screen.findByText("In your Chats, 1 asks first out of 1 tool."),
  ).toBeTruthy();

  fireEvent.click(row.getByRole("radio", { name: "Block" }));
  expect(
    await screen.findByText("In your Chats, 1 is blocked out of 1 tool."),
  ).toBeTruthy();
});

test("a permission save keeps its focused choice and submits only once while pending", async () => {
  const tool = {
    connector: "linear",
    tool: "list_issues",
    kind: "read",
    revision: "f4beea9b-038b-4cd0-a3b6-3591f68b0001",
    description: "Read issues",
    choice: "allow",
    review: null,
    always_at: null,
  };
  const { promise: pending, resolve: finishSave } = deferred<void>();
  let settings = [tool];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "choose_connector_tool_settings") {
      const { choice } = args as { choice: string };
      if (choice === "ask") await pending;
      settings = [{ ...tool, choice }];
    }
    return settings;
  });
  const writes = () =>
    vi
      .mocked(invoke)
      .mock.calls.filter(
        ([command]) => command === "choose_connector_tool_settings",
      );

  render(
    <>
      <ConnectorPermissions connectorId="linear" />
      <button type="button">Another control</button>
    </>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Read" }));
  const group = within(screen.getByRole("radiogroup", { name: "List issues" }));
  const ask = group.getByRole("radio", { name: "Ask" });
  const block = group.getByRole("radio", { name: "Block" });
  ask.focus();
  fireEvent.click(ask);
  expect(document.activeElement).toBe(ask);
  expect(ask.hasAttribute("disabled")).toBe(false);
  expect(screen.getByRole("status").textContent).toBe("Saving tool settings…");

  fireEvent.click(block);
  expect(writes()).toHaveLength(1);
  const other = screen.getByRole("button", { name: "Another control" });
  other.focus();
  await act(async () => finishSave());
  expect(ask.getAttribute("aria-checked")).toBe("true");
  expect(document.activeElement).toBe(other);
  expect(screen.getByRole("status").textContent).toBe("");

  fireEvent.click(block);
  expect(
    await screen.findByText("In your Chats, 1 is blocked out of 1 tool."),
  ).toBeTruthy();
  expect(writes()).toHaveLength(2);
});
