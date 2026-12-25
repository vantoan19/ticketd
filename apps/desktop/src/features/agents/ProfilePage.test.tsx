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
import type { Agent } from "@/features/agents/client";
import { ProfilePage } from "@/features/agents/ProfilePage";
import { TestReads } from "@/lib/workspace-reads/testing";

const bridge = vi.hoisted(() => ({
  refusal: null as string | null,
  calls: [] as [string, unknown][],
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string, args: never) => {
    bridge.calls.push([command, args]);
    if (command === "workspace_change_token") return 1;
    if (command === "automation_agent_delete") {
      if (bridge.refusal) throw bridge.refusal;
      return null;
    }
    return [];
  },
}));

// Menus, dialogs and segmented controls measure themselves.
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

const agent: Agent = {
  id: "a1",
  name: "Reviewer",
  handle: "reviewer",
  handle_ambiguous: false,
  avatar: "owl",
  description: "",
  instructions: "Review changes.",
  preferences: "",
  runs_with: { harness: "codex", model: null },
  advisers: [],
};

beforeEach(() => {
  bridge.refusal = null;
  bridge.calls = [];
});
afterEach(cleanup);

const go = vi.fn();
const askToDelete = async () => {
  render(
    <TestReads>
      <ProfilePage agent={agent} agents={[agent]} tab="profile" go={go} />
    </TestReads>,
  );
  fireEvent.keyDown(screen.getByRole("button", { name: "Agent actions" }), {
    key: "Enter",
  });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Delete Agent…" }),
  );
  return within(
    await screen.findByRole("dialog", { name: "Delete Reviewer?" }),
  );
};

test("deleting says what goes and what stays, then opens the directory", async () => {
  const dialog = await askToDelete();
  expect(
    dialog.getByText(
      "Everything Reviewer remembers is deleted too. Chats and answers stay.",
    ),
  ).toBeTruthy();

  fireEvent.click(dialog.getByRole("button", { name: "Delete Agent" }));

  await waitFor(() => expect(go).toHaveBeenCalledWith({ page: "directory" }));
  expect(bridge.calls).toContainEqual([
    "automation_agent_delete",
    { id: "a1" },
  ]);
});

test("an Agent an Automation uses stays, and the dialog says why", async () => {
  bridge.refusal =
    "This agent is used by Morning triage. Change that step first.";
  go.mockClear();
  const dialog = await askToDelete();

  fireEvent.click(dialog.getByRole("button", { name: "Delete Agent" }));

  expect(await dialog.findByText(bridge.refusal)).toBeTruthy();
  expect(go).not.toHaveBeenCalled();
});

test("arrow keys move between tabs, and unsaved edits are asked about first", async () => {
  go.mockClear();
  render(
    <TestReads>
      <ProfilePage agent={agent} agents={[agent]} tab="profile" go={go} />
    </TestReads>,
  );
  const tabs = screen.getByRole("tablist", { name: "Agent settings" });

  fireEvent.keyDown(tabs, { key: "ArrowRight" });
  expect(go).toHaveBeenLastCalledWith({
    page: "profile",
    agentId: "a1",
    tab: "access",
  });

  fireEvent.change(screen.getByLabelText("Instructions"), {
    target: { value: "Check totals." },
  });
  go.mockClear();
  fireEvent.click(screen.getByRole("tab", { name: "Memory" }));
  const dialog = within(
    await screen.findByRole("dialog", { name: "Discard profile changes?" }),
  );
  expect(go).not.toHaveBeenCalled();

  fireEvent.click(dialog.getByRole("button", { name: "Discard changes" }));
  expect(go).toHaveBeenCalledWith({
    page: "profile",
    agentId: "a1",
    tab: "memory",
  });
});

test("preferences for one's own Chats are saved from the More menu", async () => {
  render(
    <TestReads>
      <ProfilePage agent={agent} agents={[agent]} tab="profile" go={go} />
    </TestReads>,
  );
  fireEvent.keyDown(screen.getByRole("button", { name: "Agent actions" }), {
    key: "Enter",
  });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Preferences…" }),
  );
  const dialog = within(
    await screen.findByRole("dialog", { name: "Preferences for Reviewer" }),
  );
  fireEvent.change(dialog.getByLabelText("Preferences"), {
    target: { value: "Be brief." },
  });
  fireEvent.click(dialog.getByRole("button", { name: "Save preferences" }));

  await waitFor(() =>
    expect(JSON.stringify(bridge.calls)).toContain('"preferences":"Be brief."'),
  );
});
