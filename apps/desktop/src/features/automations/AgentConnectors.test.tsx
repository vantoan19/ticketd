// @vitest-environment jsdom
import { invoke } from "@tauri-apps/api/core";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { WorkspaceChangeProvider } from "@/lib/workspace-change";
import { AgentConnectors } from "./AgentConnectors";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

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
const editor = (revision: number) => (
  <WorkspaceChangeProvider value={revision}>
    <AgentConnectors agentId="agent-id" />
  </WorkspaceChangeProvider>
);

test("synced choices ask here before reading or making a change", async () => {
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

test("a save supersedes a read that started before it", async () => {
  const enabled = {
    ...linear,
    allowed_here: true,
    tools: [{ ...tool, enabled: true }],
  };
  let resolveRead: (result: unknown) => void = () => {};
  vi.mocked(invoke)
    .mockResolvedValueOnce([enabled])
    .mockReturnValueOnce(
      new Promise((resolve) => {
        resolveRead = resolve;
      }),
    )
    .mockResolvedValueOnce([
      { ...enabled, tools: [{ ...tool, requested: false }] },
    ]);

  const view = render(editor(0));
  await screen.findByText("Runs without asking.");
  view.rerender(editor(1));
  fireEvent.click(screen.getByRole("switch", { name: "Add a comment" }));
  await screen.findByText("Blocked.");
  await act(async () => resolveRead([enabled]));

  expect(
    screen
      .getByRole("switch", { name: "Add a comment" })
      .getAttribute("aria-checked"),
  ).toBe("false");
});

test("a successful refresh clears a load failure", async () => {
  vi.mocked(invoke)
    .mockRejectedValueOnce({ code: "workspace_locked", message: "fixture" })
    .mockResolvedValueOnce([linear]);
  const view = render(editor(0));
  await screen.findByText(/another ticketd operation/i);
  view.rerender(editor(1));
  await screen.findByText("Linear");
  expect(screen.queryByText(/another ticketd operation/i)).toBeNull();
});

test("turning off a blocked tool keeps it off when the block is lifted", async () => {
  const ready = { ...linear, allowed_here: true };
  vi.mocked(invoke)
    .mockResolvedValueOnce([
      { ...ready, tools: [{ ...tool, enabled: true, blocked: true }] },
      missing,
    ])
    .mockResolvedValueOnce([
      { ...ready, tools: [{ ...tool, requested: false, blocked: true }] },
      missing,
    ])
    .mockResolvedValueOnce([
      { ...ready, tools: [{ ...tool, requested: false }] },
      missing,
    ])
    .mockResolvedValueOnce([
      { ...ready, tools: [{ ...tool, requested: false }] },
      { ...missing, unavailable_tools: [] },
    ]);

  const view = render(editor(0));
  const toggle = await screen.findByRole("switch", { name: "Add a comment" });
  expect(toggle.getAttribute("aria-checked")).toBe("true");
  fireEvent.click(toggle);
  await screen.findByText("Blocked in Settings → Plugins.");
  expect(invoke).toHaveBeenCalledWith("automation_agent_choose_connector", {
    id: "agent-id",
    connector: "linear",
    enabled: false,
    hereOnly: false,
    tool: key,
  });

  view.rerender(editor(1));
  await screen.findByText("Blocked.");
  expect(
    screen
      .getByRole("switch", { name: "Add a comment" })
      .getAttribute("aria-checked"),
  ).toBe("false");

  fireEvent.click(
    screen.getByRole("button", { name: "Turn off create_ticket" }),
  );
  await act(async () => {});
  expect(screen.queryByText("create_ticket")).toBeNull();
  expect(invoke).toHaveBeenCalledWith("automation_agent_choose_connector", {
    id: "agent-id",
    connector: "custom-tickets",
    enabled: false,
    hereOnly: false,
    removeTool: "create_ticket",
  });
});
