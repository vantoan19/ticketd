// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { RecordAgentFace } from "@/features/agents/RecordAgentFace";
import type { StepOwnerEntries } from "@/lib/api/workflow-contract";
import { ChatClientContext } from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import { TestReads } from "@/lib/workspace-reads/testing";
import { StepWhoSettings } from "./StepWhoSettings";

const bridge = vi.hoisted(() => ({
  steps: [] as unknown[],
  switched: [] as unknown[],
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string, args?: unknown) => {
    if (command === "workspace_change_token") return 1;
    if (command === "step_automations") return bridge.steps;
    if (command === "switch_steps") return void bridge.switched.push(args);
    if (command === "workflow_setup")
      return { ticket_types: [], workflows: [] };
    if (command !== "agent_list") return undefined;
    return [
      ["folio", "owl"],
      ["folio-review", "fox"],
    ].map(([id, avatar]) => ({
      id,
      name: "Folio",
      handle: id,
      handle_ambiguous: false,
      avatar,
      description: "",
      instructions: "",
      preferences: "",
      runs_with: { harness: "codex", model: null },
      advisers: [],
    }));
  },
}));

window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.scrollIntoView ??= () => {};
afterEach(cleanup);

test("choosing a saved Agent keeps its identity and starts with manual access", async () => {
  const user = userEvent.setup();
  const save = vi.fn();
  function Editor() {
    const [step, setStep] = useState<StepOwnerEntries>({});
    return (
      <>
        <StepWhoSettings
          step={step}
          busy={false}
          save={(entries, saved) => {
            save(entries);
            setStep({ ...step, ...entries });
            saved();
          }}
        />
        <div aria-label="Saved result" role="group">
          <RecordAgentFace id="folio-review" />
        </div>
      </>
    );
  }
  render(
    <TestReads>
      <ChatClientContext value={createMockChatClient()}>
        <Editor />
      </ChatClientContext>
    </TestReads>,
  );
  const author = screen.getByRole("group", { name: "Saved result" });
  await waitFor(() =>
    expect(author.querySelector('[data-face="fox"]')).not.toBeNull(),
  );

  fireEvent.keyDown(screen.getByRole("combobox", { name: "Who" }), {
    key: "Enter",
  });
  const [, reviewer] = await screen.findAllByRole("option", { name: /Folio/ });
  await user.click(reviewer!);
  // Manual, Read only, and able to say that it needs something.
  expect(save).toHaveBeenLastCalledWith({
    who: {
      kind: "agent",
      agent: "folio-review",
      starts: "by_hand",
      access: "read",
    },
    outcomes: [
      {
        id: expect.any(String),
        name: "Missing info",
        to: { kind: "needs_info" },
      },
    ],
  });
  expect(
    screen.getByText("Changes no files. It can write on its ticket."),
  ).toBeTruthy();
  await user.type(
    screen.getByRole("textbox", { name: "Instructions for this step" }),
    "Check the export.",
  );
  await user.tab();
  expect(save).toHaveBeenLastCalledWith(
    { says: "Check the export." },
    expect.any(Function),
  );

  const choice = screen.getByRole("combobox", { name: "Who" });
  expect(within(choice).queryByText("Folio")).not.toBeNull();

  fireEvent.keyDown(choice, { key: "Enter" });
  await user.click(await screen.findByRole("option", { name: /Nobody/ }));
  expect(save).toHaveBeenLastCalledWith({ who: { kind: "nobody" } });
});

const automatic = {
  id: "s-1",
  kind: "In progress" as const,
  who: {
    kind: "agent" as const,
    agent: "folio",
    starts: "by_hand" as const,
    access: "read" as const,
    asks_for: "edit" as const,
  },
};
const show = (
  step: Parameters<typeof StepWhoSettings>[0]["step"],
  save = vi.fn(),
) => {
  render(
    <TestReads>
      <ChatClientContext value={createMockChatClient()}>
        <StepWhoSettings step={step} busy={false} save={save} />
      </ChatClientContext>
    </TestReads>,
  );
  return save;
};

test("choosing Automatic asks first for the access the step's work needs", async () => {
  const user = userEvent.setup();
  const save = show(automatic);
  await user.click(screen.getByRole("radio", { name: "Automatic" }));
  expect(save).not.toHaveBeenCalled();
  await user.click(
    await screen.findByRole("button", { name: "Allow and switch on" }),
  );
  expect(save).toHaveBeenCalledWith(
    { who: { ...automatic.who, starts: "by_itself", access: "edit" } },
    expect.any(Function),
  );
});

test("an Automatic step that is off on this computer says so and switches on", async () => {
  bridge.steps = [
    {
      step_id: "s-1",
      step: "Check",
      workflow_id: "w-1",
      workflow: "Bug Fixing",
      agent: "folio",
      access: "read",
      on: false,
      others: [],
    },
  ];
  show({
    ...automatic,
    who: { ...automatic.who, starts: "by_itself", asks_for: undefined },
  });
  expect(
    await screen.findByText(/is switched off for this step on this computer/),
  ).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: "Switch on" }));
  await waitFor(() =>
    expect(bridge.switched).toEqual([{ steps: ["s-1"], on: true }]),
  );
});

test("instructions are kept when the person leaves the box", async () => {
  const user = userEvent.setup();
  const save = show(automatic);
  const box = screen.getByRole("textbox", {
    name: "Instructions for this step",
  });
  await user.type(box, "Check the export.{Escape}");
  expect(save).toHaveBeenLastCalledWith(
    { says: "Check the export." },
    expect.any(Function),
  );
  save.mockClear();
  await user.type(box, " Twice.");
  await user.tab();
  expect(save).toHaveBeenCalledWith(
    { says: "Check the export. Twice." },
    expect.any(Function),
  );
});
