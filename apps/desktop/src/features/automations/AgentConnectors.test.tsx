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
import userEvent from "@testing-library/user-event";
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
  id: "plugin:local-print-shop:print-queue",
  name: "print-queue",
  plugin: "local-print-shop",
  status: "unavailable",
  selected: true,
  allowed_here: false,
  unavailable_tools: ["add_job"],
  tools: [],
};
function renderEditor() {
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <AgentConnectors agentId="agent-id" agentName="Triage" />
    </TestReads>,
  );
  return signal;
}

const openLinear = async () =>
  fireEvent.click(
    await screen.findByRole("button", {
      name: "What Triage can do in Linear",
    }),
  );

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
  expect(
    screen.getByText("Triage can’t use a connector on this computer yet."),
  ).toBeTruthy();
  expect(
    screen.getByText("local-print-shop isn’t on this computer"),
  ).toBeTruthy();
  expect(
    screen.getByText(
      "Anything off is blocked. A step that needs it fails; it never asks.",
    ),
  ).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Allow here for print-queue reads" }),
  ).toBeNull();
  const allowComment = "Allow here for Add a comment in Linear";
  expect(screen.queryByRole("button", { name: allowComment })).toBeNull();

  fireEvent.click(
    screen.getByRole("button", { name: "Allow here for Linear reads" }),
  );
  // Reading is allowed, and the row opens for the change that still waits.
  const allow = await screen.findByRole("button", { name: allowComment });
  expect(invoke).toHaveBeenCalledWith("automation_agent_choose_connector", {
    id: "agent-id",
    connector: "linear",
    enabled: true,
    hereOnly: true,
  });

  fireEvent.click(allow);
  expect(await screen.findByText("Runs without asking")).toBeTruthy();
  expect(screen.getByText("Triage can add a comment in Linear.")).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("automation_agent_choose_connector", {
    id: "agent-id",
    connector: "linear",
    enabled: true,
    hereOnly: true,
    tool: key,
  });

  change([{ ...withReads, tools: [{ ...tool, requested: false }] }, missing]);
  await act(async () => signal.change());
  expect(await screen.findByText("Blocked")).toBeTruthy();
  expect(
    screen
      .getByRole("switch", { name: "Add a comment in Linear" })
      .getAttribute("aria-checked"),
  ).toBe("false");
});

test("turning Read off removes the connector and moves focus to Add connector", async () => {
  const search = {
    connector: "linear",
    tool: "list_issues",
    kind: "read",
    revision: "local-review",
    description: "Search issues",
    enabled: true,
    requested: true,
    blocked: false,
    can_read_back: false,
  };
  connectorBridge(
    [{ ...linear, allowed_here: true, tools: [search] }],
    [{ ...linear, selected: false, tools: [search] }],
  );

  renderEditor();
  expect(
    await screen.findByText(
      "Triage can read Linear. It can’t change anything there.",
    ),
  ).toBeTruthy();
  const user = userEvent.setup();
  await user.click(
    screen.getByRole("button", { name: "What Triage can do in Linear" }),
  );
  await user.click(screen.getByRole("switch", { name: "Read in Linear" }));

  expect(await screen.findByText("Triage has no connectors yet.")).toBeTruthy();
  expect(screen.queryByRole("group", { name: "Linear" })).toBeNull();
  expect(invoke).toHaveBeenCalledWith("automation_agent_choose_connector", {
    id: "agent-id",
    connector: "linear",
    enabled: false,
    hereOnly: false,
  });
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Add connector" }),
  );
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
  await openLinear();
  await screen.findByText("Runs without asking");
  late = true;
  await act(async () => signal.change());
  expect(readStarted).toBe(true);
  fireEvent.click(
    screen.getByRole("switch", { name: "Add a comment in Linear" }),
  );
  await screen.findByText("Blocked");
  await act(async () => resolveRead([enabled]));

  expect(
    screen
      .getByRole("switch", { name: "Add a comment in Linear" })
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
  const ready = {
    ...linear,
    allowed_here: true,
    unavailable_tools: ["archive_issue"],
  };
  const disabled = { ...ready, tools: [{ ...tool, requested: false }] };
  const change = connectorBridge(
    [{ ...ready, tools: [{ ...tool, enabled: true, blocked: true }] }],
    [{ ...ready, tools: [{ ...tool, requested: false, blocked: true }] }],
    [{ ...disabled, unavailable_tools: [] }],
  );

  const signal = renderEditor();
  const toggle = await screen.findByRole("switch", {
    name: "Add a comment in Linear",
  });
  expect(toggle.getAttribute("aria-checked")).toBe("true");
  fireEvent.click(toggle);
  await waitFor(() =>
    expect(toggle.getAttribute("aria-checked")).toBe("false"),
  );
  expect(screen.getByText("Blocked in Settings → Plugins")).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("automation_agent_choose_connector", {
    id: "agent-id",
    connector: "linear",
    enabled: false,
    hereOnly: false,
    tool: key,
  });

  change([disabled]);
  await act(async () => signal.change());
  await screen.findByText("Blocked");
  expect(toggle.getAttribute("aria-checked")).toBe("false");

  fireEvent.click(
    screen.getByRole("button", { name: "Turn off archive_issue" }),
  );
  await waitFor(() => expect(screen.queryByText("archive_issue")).toBeNull());
  expect(invoke).toHaveBeenCalledWith("automation_agent_choose_connector", {
    id: "agent-id",
    connector: "linear",
    enabled: false,
    hereOnly: false,
    removeTool: "archive_issue",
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
        <AgentConnectors agentId="agent-id" agentName="Triage" />
      </div>
      <div role="group" aria-label="Second editor">
        <AgentConnectors agentId="agent-id" agentName="Triage" />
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
  const allowComment = {
    name: "Allow here for Add a comment in Linear",
  };
  expect(await second.findByRole("button", allowComment)).toBeTruthy();

  fireEvent.click(await first.findByRole("button", allowComment));
  saved = withComment;
  await act(async () => signal.change());
  expect(await second.findByText("Runs without asking")).toBeTruthy();
  failRead = true;
  await act(async () => respond([withReads]));
  await first.findByText(/another ticketd operation/i);
  expect(first.getByText("Runs without asking")).toBeTruthy();
  expect(await second.findByText("Runs without asking")).toBeTruthy();
  expect(signal.catchUps).toBe(2);
});
