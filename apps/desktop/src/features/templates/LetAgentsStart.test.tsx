// @vitest-environment jsdom

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TestReads } from "@/lib/workspace-reads/testing";
import { LetAgentsStart } from "./LetAgentsStart";
import { agentNeedsLine } from "./choice";
import { TemplateNeeds } from "./TemplateNeeds";

const bridge = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({
  invoke: bridge,
  convertFileSrc: (path: string) => path,
}));

const questions = [
  {
    workflow_id: "build",
    workflow: "Build",
    agents: [
      { agent_id: "iris", name: "Iris", access: "check", by_itself: true },
      { agent_id: "rae", name: "Rae", access: "edit", by_itself: false },
    ],
  },
  {
    workflow_id: "docs",
    workflow: "Docs",
    agents: [
      { agent_id: "tess", name: "Tess", access: "read", by_itself: true },
    ],
  },
];

beforeEach(() => {
  Element.prototype.scrollIntoView = vi.fn();
  Element.prototype.getAnimations = vi.fn().mockReturnValue([]);
  bridge.mockImplementation((command: string) =>
    Promise.resolve(
      command === "agents_questions"
        ? questions
        : command === "let_agents_start"
          ? { id: "yes", workflows: [questions[0]] }
          : [],
    ),
  );
});
afterEach(() => {
  cleanup();
  bridge.mockReset();
});

test("one yes says who gets what and answers only the chosen workflows", async () => {
  const onClose = vi.fn();
  render(
    <TestReads>
      <StatusLineRegion>
        <LetAgentsStart onClose={onClose} />
      </StatusLineRegion>
    </TestReads>,
  );

  expect(
    await screen.findByText(
      "Iris runs checks. You start Rae, who edits files and runs commands.",
    ),
  ).toBeTruthy();
  expect(screen.getByText("Tess reads.")).toBeTruthy();

  fireEvent.click(screen.getByRole("checkbox", { name: "Docs" }));
  fireEvent.click(screen.getByRole("button", { name: "Let them start" }));

  await waitFor(() => expect(onClose).toHaveBeenCalled());
  expect(bridge).toHaveBeenCalledWith("let_agents_start", {
    requestId: expect.any(String),
    workflows: ["build"],
  });
  expect(await screen.findByText("Switched on Iris and Rae")).toBeTruthy();
});

test("a need names the Agents that cannot work until it is there", () => {
  render(
    <TemplateNeeds
      needs={[
        { kind: "app", name: "codex", agents: ["Iris"], checked: true },
        { kind: "service", name: "Notion", agents: [], checked: true },
      ]}
    />,
  );

  expect(document.body.textContent).toContain(
    "Works with Codex, which isn’t set up on this computer. Iris can’t use it until then. Everything else works.",
  );
  expect(document.body.textContent).toContain(
    "Works with Notion, which isn’t connected yet. Everything else works.",
  );
});

test("the add dialog says in one line who can't work yet", () => {
  expect(
    agentNeedsLine([
      { kind: "app", name: "codex", agents: ["Iris"], checked: true },
      { kind: "service", name: "Notion", agents: ["Pip"], checked: true },
    ]),
  ).toBe(
    "Iris can’t work until Codex is set up here. Pip can’t use Notion until it’s connected.",
  );
  expect(
    agentNeedsLine([
      { kind: "service", name: "GitHub", agents: ["Pip"], checked: false },
    ]),
  ).toBeNull();
});
