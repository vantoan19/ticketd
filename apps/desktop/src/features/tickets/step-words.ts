/**
 * The words of a ticket's card for the step of an Agent, from what the core says
 * goes on there. The core decides; this only has the words.
 */
import type { StepState } from "@/lib/api/steps";

export type StepAction =
  | { kind: "start"; label: string }
  | { kind: "undo" }
  | { kind: "open_chat" }
  | { kind: "open_ticket"; reference: string }
  | { kind: "choose_agent" }
  | { kind: "choose_folder" }
  | { kind: "set_up"; app: string }
  | { kind: "dismiss" };

export type StepWords = {
  /** The word at the end of the byline; "" when the line says it all. */
  state: string;
  line: string;
  actions: StepAction[];
  /** Said under the line. */
  note?: string;
};

export type StepNames = {
  agent: string;
  step: string;
  project: string | null;
  /** The Agent's Chat app. */
  app: string;
  /** The app cannot run on this computer. */
  appMissing: boolean;
  /** The app works only in Chats the person drives. */
  driveOnly: boolean;
};

const both = (references: readonly string[]) =>
  new Intl.ListFormat("en", { type: "conjunction" }).format(references);

function notSetUp({ agent, app }: StepNames) {
  return `${app} isn’t set up on this computer, so ${agent} can’t start.`;
}

type Reason = Extract<StepState["standing"], { kind: "waits" }>["reason"];

/** Why the Agent can't start, and what helps. */
function blocked(
  reason: Reason,
  names: StepNames,
  again: "start" | "retry",
): StepWords {
  const { agent, project, app } = names;
  const start: StepAction = {
    kind: "start",
    label: again === "retry" ? "Start again" : `Start ${agent}`,
  };
  const state = again === "retry" ? "Interrupted" : "Not started";
  switch (reason.kind) {
    case "you_start":
      if (names.appMissing)
        return {
          state,
          line: notSetUp(names),
          actions: [{ kind: "set_up", app }],
        };
      return {
        state,
        line: names.driveOnly
          ? `You start ${agent} yourself: ${app} works only in Chats you drive.`
          : `${agent} starts when you start it.`,
        actions: [start],
      };
    case "folder_missing":
      return {
        state,
        line: `${project ?? "This Project"} has no folder on this computer, so ${agent} can’t start.`,
        actions: [{ kind: "choose_folder" }],
      };
    case "work_missing":
      return {
        state,
        line: reason.computer
          ? `The fix of ${reason.ticket} is on ${reason.computer}. Push its branch, or start ${agent} there.`
          : `The fix of ${reason.ticket} isn’t on this computer. Push its branch, then try again.`,
        actions: [{ kind: "start", label: "Try again" }],
      };
    case "work_clashes":
      return {
        state,
        line: `${both(reason.tickets)} change the same lines. Bring them together, then start ${agent}.`,
        actions: [
          ...reason.tickets.map((reference): StepAction => ({
            kind: "open_ticket",
            reference,
          })),
          { kind: "start", label: "Try again" },
        ],
      };
    case "own_work":
      return {
        state,
        line: `${agent} made this change, so it can’t check it.`,
        actions: [{ kind: "choose_agent" }],
      };
    case "outdated":
      return {
        state: "Changed after this check",
        line: `${agent} checked an older version.`,
        actions: [{ kind: "start", label: "Check again" }],
      };
    case "agent_gone":
      return {
        state,
        line: "The Agent of this step was deleted on another computer.",
        actions: [{ kind: "choose_agent" }],
      };
  }
}

/** Nothing goes on at an open step, so it has no card. */
export function stepWords(
  step_: StepState,
  names: StepNames,
): StepWords | null {
  const words = standingWords(step_, names);
  if (!words) return null;
  const { check, unwatched, standing } = step_;
  // Who checks this one ticket is the person's to pick.
  const chooses =
    check &&
    (standing.kind === "waits" || standing.kind === "stopped") &&
    !words.actions.some(({ kind }) => kind === "choose_agent");
  return {
    ...words,
    actions: chooses
      ? [...words.actions, { kind: "choose_agent" }]
      : words.actions,
    ...(unwatched && {
      note: `This folder has no Git, so ticketd can’t tell whether ${names.agent} changes a file.`,
    }),
  };
}

function standingWords(
  { standing, chat_id, run }: StepState,
  names: StepNames,
): StepWords | null {
  const { agent, step } = names;
  const chat: StepAction[] = chat_id ? [{ kind: "open_chat" }] : [];
  switch (standing.kind) {
    case "open":
      return null;
    case "working":
      return {
        state: "Working",
        line: standing.driven
          ? `You are writing with ${agent}.`
          : `${agent} is working on this ticket`,
        actions: chat,
      };
    case "in_line":
      return {
        state: "Starting",
        line: `${agent} starts in a moment.`,
        actions: run ? [{ kind: "undo" }] : [],
      };
    case "waits":
      return blocked(standing.reason, names, "start");
    case "stopped": {
      const dismiss: StepAction[] = run ? [{ kind: "dismiss" }] : [];
      if (standing.reason && standing.reason.kind !== "you_start") {
        const words = blocked(standing.reason, names, "retry");
        return { ...words, actions: [...chat, ...words.actions, ...dismiss] };
      }
      const said =
        standing.text === `${agent} stopped before a result.`
          ? "Stopped before a result."
          : standing.text;
      return {
        state: "Interrupted",
        line: names.appMissing
          ? `${notSetUp(names)} The ticket stays at ${step}.`
          : `${said} The ticket stays at ${step}.`,
        actions: [
          ...chat,
          names.appMissing
            ? { kind: "set_up", app: names.app }
            : { kind: "start", label: "Start again" },
          ...dismiss,
        ],
      };
    }
  }
}
