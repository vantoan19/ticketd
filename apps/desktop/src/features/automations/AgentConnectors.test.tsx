// @vitest-environment jsdom
import { invoke } from "@tauri-apps/api/core";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { TestReads } from "@/lib/workspace-reads/testing";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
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
function renderEditor() {
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <AgentConnectors agentId="agent-id" />
    </TestReads>,
  );
  return signal;
}

function connectorBridge(initial: unknown, ...writes: unknown[]) {
  let current = initial;
  vi.mocked(invoke).mockImplementation((command) => {
    if (command === "automation_agent_connectors")
      return Promise.resolve(current);
    if (command === "automation_agent_choose_connector") {
      current = writes.shift();
      return Promise.resolve(current);
    }
    throw new Error(`Unexpected command: ${command}`);
  });
  return (next: unknown) => {
    current = next;
  };
}

test("synced choices ask here before reading or making a change", async () => {
  const withReads = { ...linear, allowed_here: true };
  const change = connectorBridge(
    [linear, missing],
    [withReads, missing],
    [{ ...withReads, tools: [{ ...tool, enabled: true }] }, missing],
  );

  const signal = renderEditor();
  expect(await screen.findByText("Not allowed on this computer")).toBeTruthy();
  expect(screen.getByText("custom-tickets")).toBeTruthy();
  expect(screen.getByText("create_ticket")).toBeTruthy();
  expect(
    screen.getByText(
      "Anything off is blocked. A step that needs it fails without asking.",
    ),
  ).toBeTruthy();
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
  expect(invoke).toHaveBeenCalledWith("automation_agent_choose_connector", {
    id: "agent-id",
    connector: "linear",
    enabled: true,
    hereOnly: true,
  });

  fireEvent.click(allowComment());
  expect(await screen.findByText("Runs without asking.")).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("automation_agent_choose_connector", {
    id: "agent-id",
    connector: "linear",
    enabled: true,
    hereOnly: true,
    tool: key,
  });

  change([{ ...withReads, tools: [{ ...tool, requested: false }] }, missing]);
  await act(async () => signal.change());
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
  let readStarted = false;
  let late = false;
  let saved = [enabled];
  vi.mocked(invoke).mockImplementation((command) => {
    if (command === "automation_agent_connectors") {
      if (!late) return Promise.resolve(saved);
      late = false;
      readStarted = true;
      return new Promise((resolve) => {
        resolveRead = resolve;
      });
    }
    if (command === "automation_agent_choose_connector") {
      saved = [{ ...enabled, tools: [{ ...tool, requested: false }] }];
      return Promise.resolve(saved);
    }
    throw new Error(`Unexpected command: ${command}`);
  });

  const signal = renderEditor();
  await screen.findByText("Runs without asking.");
  late = true;
  await act(async () => signal.change());
  expect(readStarted).toBe(true);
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
  const signal = renderEditor();
  await screen.findByText(/another ticketd operation/i);
  await act(async () => signal.change());
  await screen.findByText("Linear");
  expect(screen.queryByText(/another ticketd operation/i)).toBeNull();
});

test("turning off a blocked tool keeps it off when the block is lifted", async () => {
  const ready = { ...linear, allowed_here: true };
  const disabled = { ...ready, tools: [{ ...tool, requested: false }] };
  const change = connectorBridge(
    [{ ...ready, tools: [{ ...tool, enabled: true, blocked: true }] }, missing],
    [
      { ...ready, tools: [{ ...tool, requested: false, blocked: true }] },
      missing,
    ],
    [disabled, { ...missing, unavailable_tools: [] }],
  );

  const signal = renderEditor();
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

  change([disabled, missing]);
  await act(async () => signal.change());
  await screen.findByText("Blocked.");
  expect(
    screen
      .getByRole("switch", { name: "Add a comment" })
      .getAttribute("aria-checked"),
  ).toBe("false");

  fireEvent.click(
    screen.getByRole("button", { name: "Turn off create_ticket" }),
  );
  await waitFor(() => expect(screen.queryByText("create_ticket")).toBeNull());
  expect(invoke).toHaveBeenCalledWith("automation_agent_choose_connector", {
    id: "agent-id",
    connector: "custom-tickets",
    enabled: false,
    hereOnly: false,
    removeTool: "create_ticket",
  });
});

test("local-only approval refreshes both editors even when an older save response arrives last", async () => {
  const withReads = { ...linear, allowed_here: true };
  const withComment = {
    ...withReads,
    tools: [{ ...tool, enabled: true }],
  };
  const signal = fakeChangeSignal();
  let saved = linear;
  let failRead = false;
  let respond: (value: unknown) => void = () => {};
  vi.mocked(invoke).mockImplementation((command) => {
    if (command === "automation_agent_connectors") {
      if (failRead)
        return Promise.reject({ code: "workspace_locked", message: "fixture" });
      return Promise.resolve([saved]);
    }
    if (command === "automation_agent_choose_connector") {
      saved = withReads;
      return new Promise((resolve) => {
        respond = resolve;
      });
    }
    throw new Error(`Unexpected command: ${command}`);
  });
  render(
    <TestReads signal={signal}>
      <div role="group" aria-label="First editor">
        <AgentConnectors agentId="agent-id" />
      </div>
      <div role="group" aria-label="Second editor">
        <AgentConnectors agentId="agent-id" />
      </div>
    </TestReads>,
  );
  const first = within(screen.getByRole("group", { name: "First editor" }));
  const second = within(screen.getByRole("group", { name: "Second editor" }));
  const allow = await first.findByRole("button", {
    name: "Allow here for Linear reads",
  });
  fireEvent.click(allow);
  await act(async () => respond([withReads]));
  expect(await second.findByText("Reading is on")).toBeTruthy();

  fireEvent.click(
    first.getByRole("button", { name: "Allow here for Add a comment" }),
  );
  saved = withComment;
  await act(async () => signal.change());
  expect(await second.findByText("Runs without asking.")).toBeTruthy();
  failRead = true;
  await act(async () => respond([withReads]));
  await first.findByText(/another ticketd operation/i);
  expect(first.getByText("Runs without asking.")).toBeTruthy();
  expect(await second.findByText("Runs without asking.")).toBeTruthy();
  expect(signal.catchUps).toBe(2);
});
