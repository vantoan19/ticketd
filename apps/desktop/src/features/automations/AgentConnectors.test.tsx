// @vitest-environment jsdom
import { invoke } from "@tauri-apps/api/core";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { WorkspaceChangeProvider } from "@/lib/workspace-change";
import { AgentConnectors } from "./AgentConnectors";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

test("synced choices ask here before reading or making a change", async () => {
  const key = {
    connector: "linear",
    tool: "create_comment",
    kind: "send",
    revision: "local-review",
  };
  const tool = {
    ...key,
    description: "Add a comment",
    enabled: false,
    requested: true,
    blocked: false,
    can_read_back: true,
  };
  const linear = {
    id: "linear",
    name: "Linear",
    status: "connected",
    selected: true,
    allowed_here: false,
    unavailable_tools: [],
    tools: [tool],
  };
  const missing = {
    id: "custom-tickets",
    name: "custom-tickets",
    status: "unavailable",
    selected: true,
    allowed_here: false,
    unavailable_tools: ["create_ticket"],
    tools: [],
  };
  const withReads = { ...linear, allowed_here: true };
  vi.mocked(invoke)
    .mockResolvedValueOnce([linear, missing])
    .mockResolvedValueOnce([withReads, missing])
    .mockResolvedValueOnce([
      { ...withReads, tools: [{ ...tool, enabled: true }] },
      missing,
    ])
    .mockResolvedValueOnce([
      { ...withReads, tools: [{ ...tool, requested: false }] },
      missing,
    ]);

  const editor = (revision: number) => (
    <WorkspaceChangeProvider value={revision}>
      <AgentConnectors agentId="agent-id" />
    </WorkspaceChangeProvider>
  );
  const view = render(editor(0));
  expect(await screen.findByText("Not allowed on this computer")).toBeTruthy();
  expect(screen.getByText("custom-tickets")).toBeTruthy();
  expect(screen.getByText("create_ticket")).toBeTruthy();
  expect(
    screen.queryByRole("button", {
      name: "Allow here for custom-tickets reads",
    }),
  ).toBeNull();
  const allowComment = () =>
    screen.getByRole<HTMLButtonElement>("button", {
      name: "Allow here for Add a comment",
    });
  expect(allowComment().disabled).toBe(true);

  fireEvent.click(
    screen.getByRole("button", { name: "Allow here for Linear reads" }),
  );
  expect(await screen.findByText("Reading is on")).toBeTruthy();
  expect(allowComment().disabled).toBe(false);
  expect(invoke).toHaveBeenLastCalledWith("automation_agent_choose_connector", {
    id: "agent-id",
    connector: "linear",
    enabled: true,
    hereOnly: true,
  });

  fireEvent.click(allowComment());
  expect(await screen.findByText("Runs without asking.")).toBeTruthy();
  expect(invoke).toHaveBeenLastCalledWith("automation_agent_choose_connector", {
    id: "agent-id",
    connector: "linear",
    enabled: true,
    hereOnly: true,
    tool: key,
  });

  view.rerender(editor(1));
  expect(await screen.findByText("Blocked.")).toBeTruthy();
  expect(
    screen
      .getByRole("switch", { name: "Add a comment" })
      .getAttribute("aria-checked"),
  ).toBe("false");
});
