// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, expect, test, vi } from "vitest";
import { ConnectorPermissions } from "./ConnectorPermissions";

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
    ]);
  render(<ConnectorPermissions connectorId="linear" />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Read", exact: true }),
  );
  expect(screen.getByText(/You chose Always allow in a Chat/)).toBeTruthy();
  expect(screen.getByText("New tool. Blocked until you choose.")).toBeTruthy();

  const row = within(screen.getByRole("radiogroup", { name: "List issues" }));
  fireEvent.click(row.getByRole("radio", { name: "Ask" }));
  expect(await screen.findByText(/1 ask first/)).toBeTruthy();
  expect(invoke).toHaveBeenLastCalledWith("choose_connector_tool_settings", {
    connectorId: "linear",
    kind: "read",
    choice: "ask",
    tool: key,
  });
  expect(screen.queryByText(/You chose Always allow in a Chat/)).toBeNull();
});
