// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import type { ComponentProps } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { ChangeHistory } from "@/features/agents/ChangeHistory";
import { useRevisions } from "@/features/agents/revisions";
import { Suggestions } from "@/features/agents/Suggestions";
import type { Proposal } from "@/features/agents/proposals-client";
import type { Project } from "@/lib/api/client";

const bridge = vi.hoisted(() => ({
  review: {} as unknown,
  revisions: [] as unknown[],
  refuse: null as string | null,
  agents: [] as unknown[],
  calls: [] as [string, unknown][],
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string, args: unknown) => {
    if (command === "workspace_change_token") return 1;
    bridge.calls.push([command, args]);
    if (command === "proposal_review") return bridge.review;
    if (command === "revision_list") return bridge.revisions;
    if (command === "automation_agent_list") return bridge.agents;
    if (command === "proposal_accept" && bridge.refuse) throw bridge.refuse;
    return { target_id: "a1", unattended_kept: null };
  },
}));

// Menus, dialogs and segmented controls measure themselves.
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

const names = { agent: (id: string) => (id === "a1" ? "Scout" : id) };
const profile = (instructions: string) => ({
  kind: "agent" as const,
  agent_id: "a1",
  changes: { instructions },
});
const proposal: Proposal = {
  id: "p1",
  change: profile("Look for duplicate charges."),
  note: "You asked twice.",
  proposed_by: "claude",
  state: "pending",
  created_at: "2026-12-22T10:00:00.000Z",
};

beforeEach(() => {
  bridge.review = {
    proposal,
    current: profile("Look for gaps."),
    automations: [{ id: "m1", name: "Morning triage", enabled: true }],
    switches_off: false,
    changed_since: false,
    seen: "seen-1",
  };
  bridge.revisions = [];
  bridge.refuse = null;
  bridge.agents = [];
  bridge.calls = [];
});
afterEach(cleanup);

const onDecided = vi.fn();
const show = (item: Proposal = proposal) =>
  render(
    <Suggestions proposals={[item]} names={names} onDecided={onDecided} />,
  );
const sent = (command: string) =>
  bridge.calls.filter(([name]) => name === command).map(([, args]) => args);

test("a suggestion shows now, suggested and the Automations it reaches, and accepts what was shown", async () => {
  show();

  expect(await screen.findByText("Look for gaps.")).toBeTruthy();
  expect(screen.getByText("Look for duplicate charges.")).toBeTruthy();
  expect(screen.getByText("You asked twice.")).toBeTruthy();
  expect(
    screen.getByText("Applies to new Chats and Morning triage."),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Apply change" }));

  await waitFor(() => expect(onDecided).toHaveBeenCalled());
  expect(sent("proposal_accept")).toEqual([{ id: "p1", seen: "seen-1" }]);
});

test("declining sends only the decline", async () => {
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Decline" }));

  await waitFor(() => expect(sent("proposal_decline")).toEqual([{ id: "p1" }]));
  expect(sent("proposal_accept")).toEqual([]);
});

test("a suggested schedule says it arrives switched off", async () => {
  const change = {
    kind: "automation" as const,
    automation_id: null,
    definition: {
      name: "Weekly summary",
      trigger: {
        kind: "schedule" as const,
        schedule: { kind: "every_hours" as const, hours: 2 },
      },
      conditions: [],
      steps: [
        {
          id: "s",
          kind: "run_agent" as const,
          agent_id: "a1",
          execution_folder: "/work",
        },
      ],
    },
  };
  const item = { ...proposal, change };
  bridge.review = {
    proposal: item,
    current: null,
    automations: [],
    switches_off: false,
    changed_since: false,
    seen: "seen-2",
  };
  show(item);

  expect(await screen.findByText("Every 2 hours")).toBeTruthy();
  expect(screen.getByText("Run Scout in /work")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Add switched off" })).toBeTruthy();
});

test("a suggestion names a Project's own status, not only its kind", async () => {
  const change = {
    kind: "automation" as const,
    automation_id: null,
    definition: {
      name: "Edit drafts",
      trigger: {
        kind: "status_changed" as const,
        from: null,
        to: "In progress" as const,
        to_project_status: "status-Drafting",
      },
      conditions: [],
      steps: [],
    },
  };
  const item = { ...proposal, change };
  bridge.review = {
    proposal: item,
    current: null,
    automations: [],
    switches_off: false,
    changed_since: false,
    seen: "seen-3",
  };
  const suggestion = (projects?: Project[]) => (
    <Suggestions
      proposals={[item]}
      names={{ ...names, projects }}
      onDecided={onDecided}
    />
  );
  const view = render(suggestion());
  expect(
    await screen.findByText("Status changes to a Project status"),
  ).toBeTruthy();

  view.rerender(
    suggestion([
      {
        id: "p1",
        name: "web-app",
        statuses: [
          { id: "status-Drafting", name: "Drafting", kind: "In progress" },
        ],
      } as Project,
    ]),
  );
  expect(screen.getByText("Status changes to Drafting")).toBeTruthy();
});

function History({
  current = profile("Look for duplicate charges."),
  onReview,
}: Partial<
  Pick<ComponentProps<typeof ChangeHistory>, "current" | "onReview">
>) {
  const history = useRevisions("a1");
  return (
    <ChangeHistory
      open
      onOpenChange={() => {}}
      targetId="a1"
      history={history}
      current={current}
      names={names}
      {...(onReview && { onReview })}
    />
  );
}

test("history restores the chosen earlier version", async () => {
  bridge.revisions = [
    {
      id: "r1",
      configuration: profile("Look for gaps."),
      cause: "proposal",
      replaced_at: "2026-12-22T10:00:00.000Z",
    },
  ];
  bridge.agents = [
    {
      id: "a1",
      name: "Scout",
      harness: "claude-code",
      model: null,
      instructions: "",
      tools: {
        read_files: true,
        edit_files: false,
        run_commands: false,
        any_command: false,
        allowed_commands: [],
        use_web: false,
      },
      turn_limit: 1,
      time_limit_minutes: 1,
      used_by: ["Morning triage"],
    },
  ];
  render(<History />);

  // The version in use is the only one until the kept ones are read.
  await screen.findByRole("button", { name: /Changed instructions/ });
  fireEvent.click(
    screen.getByRole("button", { name: /Earliest kept version/ }),
  );
  expect(
    await screen.findByText(/Also used by Morning triage, from the next run\./),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Restore this version" }));

  await waitFor(() => expect(sent("revision_restore")).toEqual([{ id: "r1" }]));
});

test("a single earlier version names the settings it differs in", async () => {
  const runsWith = (model: string) => ({
    kind: "agent" as const,
    agent_id: "a1",
    changes: {
      name: "Scout",
      instructions: "Look for gaps.",
      runs_with: { harness: "claude-code", model },
    },
  });
  bridge.revisions = [
    {
      id: "r1",
      configuration: runsWith("haiku"),
      cause: "edit",
      replaced_at: "2026-12-22T10:00:00.000Z",
    },
  ];
  render(<History current={runsWith("sonnet")} onReview={vi.fn()} />);

  expect(
    await screen.findByText("Runs with: claude-code · haiku"),
  ).toBeTruthy();
  expect(screen.getByText("Runs with: claude-code · sonnet")).toBeTruthy();
});
