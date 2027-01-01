/**
 * One invented handoff for each thing the waiting message can say, for tests and for
 * the pictures. `client.patch(chatId, { handover: handoverSituation("stopped") })`.
 */
import {
  handoverStateSchema,
  type HandoverState,
} from "@/features/chats/handover/state";

const CODEX = { id: "codex", name: "Codex" };
const CLAUDE = { id: "claude-code", name: "Claude Code" };
const BUILDER = { id: "mock-builder", name: "Builder" };
export const SITUATION_PARTIES = {
  builder: {
    agent: BUILDER,
    harness: CODEX,
    permission: { id: "own", label: "Codex settings" },
  },
  reviewer: {
    agent: { id: "mock-reviewer", name: "Reviewer" },
    harness: CODEX,
    permission: { id: "own", label: "Codex settings" },
  },
  security: {
    agent: { id: "mock-security", name: "Security Expert" },
    harness: CLAUDE,
    permission: { id: "default", label: "Ask before edits" },
  },
  /** Builder on another Harness: a switch. */
  switched: {
    agent: BUILDER,
    harness: CLAUDE,
    permission: { id: "default", label: "Ask before edits" },
  },
};

const command = {
  id: "bank",
  kind: "background_task" as const,
  title: "npm run bank:fake",
  stoppable: true,
  stopping: false,
};
const checker = {
  id: "refunds",
  kind: "sub_agent" as const,
  title: "Check the refund path",
  stoppable: true,
  stopping: false,
};
const turn = {
  id: "turn",
  kind: "turn" as const,
  title: "The current turn",
  stoppable: true,
  stopping: false,
};

const waiting = (
  why: NonNullable<HandoverState["waits"]>["why"],
  sentence?: string,
): Partial<HandoverState> => ({
  phase: "review",
  running: false,
  outstanding: [],
  would_stop: undefined,
  waits: { why, sentence },
});

const SITUATIONS = {
  queued: {},
  switch: { to: SITUATION_PARTIES.switched },
  halting: {
    timing: "stop",
    outstanding: [{ ...turn, stopping: true }],
  },
  behind: { behind: ["second"] },
  "runs-on": { running: false, outstanding: [command] },
  "runs-many": { running: false, outstanding: [command, checker] },
  "runs-service": {
    running: false,
    outstanding: [
      {
        id: "linear",
        kind: "service_change",
        title: "the comment in Linear",
        stoppable: false,
        stopping: false,
      },
    ],
  },
  starting: { phase: "starting", running: false, outstanding: [] },
  unknown: { phase: "unknown", running: false, outstanding: [] },
  stopped: waiting("stopped"),
  failed: waiting("failed"),
  limit: waiting("limit"),
  reopened: waiting("reopened"),
  sign_in: { ...waiting("sign_in"), to: SITUATION_PARTIES.security },
  folder: waiting("folder"),
  changed: waiting(
    "changed",
    "Linear is now blocked on this computer. Reviewer is waiting",
  ),
  gone: waiting(
    "gone",
    "Planner took this task back. This message won’t be sent",
  ),
  refused: waiting("refused", "Reviewer didn’t start. Nothing was sent"),
} satisfies Record<string, Partial<HandoverState>>;

export type HandoverSituation = keyof typeof SITUATIONS;

export function handoverSituation(
  name: HandoverSituation,
  changes: Partial<HandoverState> = {},
): HandoverState {
  return handoverStateSchema.parse({
    id: "handover-mock",
    phase: "waiting",
    timing: "after_turn",
    from: SITUATION_PARTIES.builder,
    to: SITUATION_PARTIES.reviewer,
    running: true,
    outstanding: [turn],
    message:
      "Check this for duplicate charges. Report only, don’t change anything.",
    files: [],
    behind: [],
    would_stop: {
      turn: true,
      sub_agents: 0,
      background_tasks: 0,
      advice: 0,
      stay_running: 0,
    },
    since: "2027-01-01T09:46:00Z",
    ...SITUATIONS[name],
    ...changes,
  });
}
