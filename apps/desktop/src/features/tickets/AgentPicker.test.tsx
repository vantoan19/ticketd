// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  renderHook,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import type { Ticket } from "@/lib/api/client";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";
import {
  openAgentPicker,
  stopPickingAgent,
  useAgentPicking,
} from "./agent-picking";
import { AgentPicker, AgentPickerHost } from "./AgentPicker";

window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

const bridge = vi.hoisted(() => ({
  calls: [] as [string, Record<string, unknown>][],
  agents: [] as object[],
  assigned: undefined as Ticket["assigned_agent"],
  trashed: false,
}));

const agent = (id: string, name: string) => ({
  id,
  name,
  handle: name.toLowerCase(),
  handle_ambiguous: false,
  avatar: "",
  description: `${name} helps.`,
  instructions: "",
  preferences: "",
  runs_with: { harness: "claude-code", model: null },
  advisers: [],
});

vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string, args: Record<string, unknown>) => {
    bridge.calls.push([command, args]);
    const ticket = {
      id: "t1",
      reference: "T-KQ1",
      title: "Film the reel",
      body: "",
      status: "Todo",
      trashed: bridge.trashed,
      tags: [],
      project_id: "p1",
      plan_id: null,
      availability: null,
      parent: null,
      children: [],
      prerequisites: [],
      assigned_agent: bridge.assigned,
    } satisfies Ticket;
    if (command === "agent_list") return bridge.agents;
    // Answers after the Agents do, as a slower read can.
    if (command === "project_agents") {
      await new Promise((done) => setTimeout(done, 50));
      return ["folio"];
    }
    if (command === "show_ticket" || command === "change_ticket") return ticket;
    return command === "workspace_change_token"
      ? 1
      : bridgeDefault(command, args);
  },
}));

beforeEach(() => {
  bridge.calls = [];
  bridge.agents = [agent("designer", "Designer"), agent("folio", "Folio")];
  bridge.assigned = undefined;
  bridge.trashed = false;
  stopPickingAgent();
});
afterEach(cleanup);

const writes = () =>
  bridge.calls
    .filter(([command]) => command === "change_ticket")
    .map(([, args]) => args.patch);

async function open(newAgent = vi.fn()) {
  const card = document.body.appendChild(document.createElement("div"));
  render(
    <TestReads>
      <StatusLineRegion>
        <AgentPickerHost newAgent={newAgent} refresh={async () => {}} />
      </StatusLineRegion>
    </TestReads>,
  );
  act(() => openAgentPicker("T-KQ1", card));
  return screen.findByRole("dialog", { name: "Agent" });
}

test("the Project's Agents come first and ↵ on the picked one assigns it, with Undo", async () => {
  const picker = await open();
  await within(picker).findAllByRole("option");
  await act(() => new Promise<void>((done) => setTimeout(done, 100)));
  const rows = within(picker).getAllByRole("option");
  expect(rows.map((row) => row.textContent)).toEqual([
    expect.stringContaining("Folio · @folio"),
    expect.stringContaining("Designer · @designer"),
  ]);
  // The highlight starts on the first row, not on the first by name.
  expect(rows[0]!.getAttribute("aria-selected")).toBe("true");
  expect(within(picker).queryByText("No Agent")).toBeNull();
  const assign = within(picker).getByRole("button", { name: "Assign" });
  expect(assign).toHaveProperty("disabled", true);

  const search = within(picker).getByRole("combobox");
  fireEvent.keyDown(search, { key: "Enter" });
  expect(writes()).toEqual([]);
  expect(assign).toHaveProperty("disabled", false);
  await act(async () => {
    fireEvent.keyDown(search, { key: "Enter" });
  });
  expect(writes()).toEqual([
    { assigned_agent: "folio", expected_assigned_agent: null },
  ]);
  expect(
    await screen.findByText("Assigned T-KQ1 to Folio. No work has started."),
  ).toBeTruthy();

  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  });
  expect(writes()[1]).toEqual({
    assigned_agent: null,
    expected_assigned_agent: "folio",
  });
});

test("a removed Agent is named until another is picked, and No Agent clears it", async () => {
  bridge.agents = [agent("designer", "Designer")];
  bridge.assigned = {
    id: "folio",
    name: "Folio",
    handle: "folio",
    avatar: "",
    available: false,
  };
  const picker = await open();
  expect(
    await within(picker).findByText("Folio was removed. Pick another Agent."),
  ).toBeTruthy();
  await act(async () => {
    fireEvent.click(within(picker).getByRole("option", { name: "No Agent" }));
  });
  expect(writes()).toEqual([
    { assigned_agent: null, expected_assigned_agent: "folio" },
  ]);
  expect(await screen.findByText("T-KQ1 has no Agent now")).toBeTruthy();
});

test("with no saved Agents it offers New Agent…", async () => {
  bridge.agents = [];
  const newAgent = vi.fn();
  const picker = await open(newAgent);
  expect(await within(picker).findByText("No Agents yet")).toBeTruthy();
  expect(within(picker).queryByRole("button", { name: "Assign" })).toBeNull();
  fireEvent.click(within(picker).getByRole("button", { name: "New Agent…" }));
  expect(newAgent).toHaveBeenCalled();
});

test("New Agent… in a ticket's own picker reaches the host", async () => {
  bridge.agents = [];
  const newAgent = vi.fn();
  render(
    <TestReads>
      <StatusLineRegion>
        <AgentPicker
          ticket={{ id: "t1", reference: "T-KQ1", project_id: "p1" }}
          refresh={async () => {}}
          open
          onOpenChange={() => {}}
          trigger={<button>Agent</button>}
        />
        <AgentPickerHost newAgent={newAgent} refresh={async () => {}} />
      </StatusLineRegion>
    </TestReads>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "New Agent…" }));
  expect(newAgent).toHaveBeenCalledOnce();
});

test("a ticket in Trash does not keep the request for its return", async () => {
  bridge.trashed = true;
  const asked = renderHook(() => useAgentPicking());
  render(
    <TestReads>
      <StatusLineRegion>
        <AgentPickerHost newAgent={() => {}} refresh={async () => {}} />
      </StatusLineRegion>
    </TestReads>,
  );
  await act(async () => {
    openAgentPicker("T-KQ1", document.body);
  });
  expect(asked.result.current).toBeNull();
  expect(screen.queryByRole("dialog", { name: "Agent" })).toBeNull();
});
