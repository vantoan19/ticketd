// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { AgentMemory } from "@/features/agents/memory";
import { HomeSuggestions, MemoryList } from "@/features/agents/MemoryList";
import { TestReads } from "@/lib/workspace-reads/testing";

const bridge = vi.hoisted(() => ({
  memories: [] as unknown[],
  isolated: [] as string[],
  calls: [] as [string, unknown][],
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string, args: never) => {
    bridge.calls.push([command, args]);
    if (command === "agent_memory_list") return bridge.memories;
    if (command === "workspace_change_token") return 1;
    if (command === "agent_memory_isolated")
      return bridge.isolated.includes((args as { harness: string }).harness);
    if (command === "agent_memory_forget") {
      const found = (bridge.memories as AgentMemory[]).find(
        (memory) => memory.id === (args as { id: string }).id,
      );
      bridge.memories = bridge.memories.filter((memory) => memory !== found);
      return found;
    }
    return command === "agent_memory_decline" ? null : saved;
  },
}));

const saved: AgentMemory = {
  id: "m1",
  agent_id: "a1",
  scope: { kind: "project", project_id: "p1" },
  text: "Payment examples use USD.",
  status: "saved",
  source: null,
  created_at: "2026-12-22T00:00:00.000Z",
  revision: "r1",
  alternatives: [],
};
const projects = [
  {
    id: "p1",
    name: "Checkout",
    path: "/tmp/checkout",
    paths: [],
    remote: null,
    archived: false,
  },
];

beforeEach(() => {
  bridge.memories = [saved];
  bridge.calls = [];
  bridge.isolated = ["codex"];
});
afterEach(cleanup);

const scout = {
  id: "a1",
  name: "Scout",
  handle: "scout",
  avatar: "owl",
  runs_with: { harness: "codex", model: null },
};
const show = () =>
  render(
    <TestReads>
      <MemoryList agent={scout} projects={projects} onTeach={() => {}} />
    </TestReads>,
  );
/** Opens a saved memory and answers its dialog. */
const open = async () => {
  fireEvent.click(
    await screen.findByRole("button", { name: /Payment examples use USD/ }),
  );
  return within(screen.getByRole("dialog", { name: "Edit memory" }));
};

test("a memory shows where it applies, and Forget can be undone", async () => {
  show();
  expect(
    (await screen.findByRole("button", { name: /Payment examples/ }))
      .textContent,
  ).toContain("Checkout");
  fireEvent.click((await open()).getByRole("button", { name: "Forget" }));

  fireEvent.click(await screen.findByRole("button", { name: "Undo" }));

  await waitFor(() =>
    expect(bridge.calls).toContainEqual([
      "agent_memory_save",
      {
        agentId: "a1",
        memory: { text: saved.text, scope: saved.scope, source: null },
      },
    ]),
  );
});

test("editing saves the new text and keeps the scope", async () => {
  show();
  const dialog = await open();
  fireEvent.change(dialog.getByLabelText("Memory"), {
    target: { value: "Payment examples use EUR." },
  });
  fireEvent.click(dialog.getByRole("button", { name: "Save memory" }));

  await waitFor(() =>
    expect(bridge.calls).toContainEqual([
      "agent_memory_edit",
      { id: "m1", text: "Payment examples use EUR.", scope: saved.scope },
    ]),
  );
});

test("an added memory is saved for all Projects by default", async () => {
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Add memory" }));
  fireEvent.change(screen.getByLabelText("Memory"), {
    target: { value: "Be brief." },
  });
  fireEvent.click(screen.getByRole("button", { name: "Save memory" }));

  await waitFor(() =>
    expect(bridge.calls).toContainEqual([
      "agent_memory_save",
      {
        agentId: "a1",
        memory: {
          text: "Be brief.",
          scope: { kind: "all_projects" },
          source: null,
        },
      },
    ]),
  );
});

test("pressing Save twice saves one memory", async () => {
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Add memory" }));
  fireEvent.change(screen.getByLabelText("Memory"), {
    target: { value: "Be brief." },
  });
  const save = screen.getByRole("button", { name: "Save memory" });
  fireEvent.click(save);
  fireEvent.click(save);

  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(
    bridge.calls.filter(([command]) => command === "agent_memory_save"),
  ).toHaveLength(1);
});

test("a memory changed on two desktops offers both versions", async () => {
  bridge.memories = [
    {
      ...saved,
      status: "conflicted",
      alternatives: [
        { text: "Use GBP.", scope: { kind: "all_projects" } },
        { text: "Use EUR.", scope: saved.scope },
      ],
    },
  ];
  show();
  expect(await screen.findByText(/Changed on two desktops/)).toBeTruthy();
  fireEvent.click(
    await screen.findByRole("button", { name: "Keep “Use GBP.”" }),
  );

  await waitFor(() =>
    expect(bridge.calls).toContainEqual([
      "agent_memory_edit",
      { id: "m1", text: "Use GBP.", scope: { kind: "all_projects" } },
    ]),
  );
});

test("a suggestion is saved only when accepted", async () => {
  bridge.memories = [{ ...saved, id: "s1", status: "suggested" }];
  render(
    <TestReads>
      <HomeSuggestions agentId="a1" name="Scout" projects={projects} />
    </TestReads>,
  );
  expect(await screen.findByText(/Scout suggests remembering/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await waitFor(() =>
    expect(bridge.calls).toContainEqual(["agent_memory_accept", { id: "s1" }]),
  );
});

test("says so when the core will not give the app its saved memory", async () => {
  bridge.isolated = [];
  show();
  expect(await screen.findByText(/Not used with this app/)).toBeTruthy();
});
