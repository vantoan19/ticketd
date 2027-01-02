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
import { TestReads } from "@/lib/workspace-reads/testing";
import { StepWhoSettings } from "./StepWhoSettings";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string) => {
    if (command === "workspace_change_token") return 1;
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
      <Editor />
    </TestReads>,
  );
  const author = screen.getByRole("group", { name: "Saved result" });
  await waitFor(() =>
    expect(author.querySelector('[data-face="fox"]')).not.toBeNull(),
  );

  fireEvent.keyDown(screen.getByRole("combobox", { name: "Who has it?" }), {
    key: "Enter",
  });
  await user.click(
    await screen.findByRole("option", { name: "Folio · @folio-review" }),
  );
  expect(save).toHaveBeenLastCalledWith({
    who: {
      kind: "agent",
      agent: "folio-review",
      starts: "by_hand",
      access: "read",
    },
  });
  await user.type(
    screen.getByRole("textbox", { name: "What the Agent is told" }),
    "Check the export.",
  );
  await user.click(screen.getByRole("button", { name: "Save instructions" }));
  expect(save).toHaveBeenLastCalledWith({ says: "Check the export." });

  const choice = screen.getByRole("combobox", { name: "Who has it?" });
  expect(within(choice).queryByText("Folio · @folio-review")).not.toBeNull();
});
