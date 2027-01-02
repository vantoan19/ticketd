/**
 * The words of a ticket's card for the step of an Agent, from what the core says
 * goes on there. The core decides; this only has the words.
 */
import type { StepState } from "@/lib/api/steps";
import { formatDateTime, formatTime } from "@/lib/format";

export type StepAction =
  | { kind: "start"; label: string }
  | { kind: "undo" }
  | { kind: "cancel" }
  | { kind: "stop" }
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
};

export type StepNames = {
  agent: string;
  step: string;
  project: string | null;
  /** The Agent's Chat app. */
  app: string;
  /** The app works only in Chats the person drives. */
  driveOnly: boolean;
  /** The step starts its Agent by itself. */
  automatic?: boolean;
};

/** The time of day for today, with the date before that. */
function lastHeard(timestamp: string) {
  const then = new Date(timestamp);
  return then.toDateString() === new Date().toDateString()
    ? formatTime(then)
    : formatDateTime(timestamp);
}

const both = (references: readonly string[]) =>
  new Intl.ListFormat("en", { type: "conjunction" }).format(references);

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
    case "app_missing":
      return {
        state,
        line: `${app} isn’t set up on this computer, so ${agent} can’t start.`,
        actions: [{ kind: "set_up", app }],
      };
    case "you_start":
      return {
        state,
        line: names.driveOnly
          ? `You start ${agent} yourself: ${app} works only in Chats you drive.`
          : `${agent} starts when you start it.`,
        actions: [start],
      };
    case "you_stopped":
      return {
        state: "Stopped",
        line: `You stopped ${agent}.`,
        actions: [{ kind: "start", label: "Start again" }],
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
    case "off_here":
      return {
        state,
        line: `${agent} is switched off for this step on this computer.`,
        actions: [start],
      };
    case "moved_twice":
      // The ticket's Needs review notice, above the card, holds the choice.
      return {
        state,
        line: `This ticket was moved on two computers. Choose which move counts before ${agent} starts.`,
        actions: [],
      };
    case "too_often":
      return {
        state,
        line: `${agent} has started here 3 times without you, so this time it waits for you.`,
        actions: [start],
      };
    case "made_by_agent":
      return {
        state,
        line: "An Agent made this ticket, so you start it.",
        actions: [start],
      };
    case "blocker_ended": {
      const one = reason.tickets.length === 1;
      return {
        state: "Waiting",
        line: `${both(reason.tickets)} ${one ? "was" : "were"} closed without being Done, so this ticket keeps waiting. Remove ${one ? "it as a blocker" : "them as blockers"}, or move this ticket yourself.`,
        actions: reason.tickets.map((reference) => ({
          kind: "open_ticket",
          reference,
        })),
      };
    }
    case "nothing_blocks":
      return {
        state: "Waiting for you",
        line: "Nothing is left to wait for, so you move this ticket.",
        actions: [],
      };
    case "no_way_on":
      return {
        state: "Waiting",
        line: `${names.step} has no single outcome that leads on, so you move this ticket when the blockers are done.`,
        actions: [],
      };
    case "trashed":
      return { state, line: "This ticket is in the Trash.", actions: [] };
    case "project_archived":
      return {
        state,
        line: `${project ?? "This Project"} is archived.`,
        actions: [],
      };
    case "folder_held":
      return {
        state,
        line: `${both(reason.chats)} is using this ticket’s folder.`,
        actions: [start],
      };
  }
}

function waiting(
  { behind, holders }: Extract<StepState["standing"], { kind: "in_line" }>,
  agent: string,
) {
  switch (behind) {
    case "undo":
      return `${agent} starts in a moment.`;
    case "places":
      return holders && holders.length > 1
        ? `${holders.length} Agents are at work on this computer. ${agent} starts when one of them is done.`
        : `${agent} starts when one of the Agents at work is done.`;
    case "blockers":
      return `${agent} starts when the blockers are done.`;
    case "agent_at_work":
      return holders?.length
        ? `${agent} starts when ${both(holders)} is done with this ticket.`
        : `${agent} starts when the work on this ticket is over.`;
    case "folder":
      return `${agent} starts when ${both(holders ?? [])} leaves the folder.`;
  }
}

/** Nothing goes on at an open step, so it has no card. */
export function stepWords(
  state: StepState,
  names: StepNames,
): StepWords | null {
  const words = standingWords(state, names);
  if (!words) return null;
  const { check, standing, unchecked } = state;
  // Who checks this one ticket is the person's to pick.
  const chooses =
    check &&
    (standing.kind === "waits" || standing.kind === "stopped") &&
    !words.actions.some(({ kind }) => kind === "choose_agent");
  return {
    ...words,
    ...(chooses && {
      actions: [...words.actions, { kind: "choose_agent" as const }],
    }),
    ...(unchecked && {
      line: `${words.line.replace(/([^.?!…])$/, "$1.")} This folder has no Git, so ticketd can’t tell whether files change.`,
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
      // A Chat the person writes in is theirs: nothing of ticketd's is at work.
      if (standing.driven)
        return {
          state: "With you",
          line: `You are writing with ${agent}.`,
          actions: names.driveOnly
            ? chat
            : [...chat, { kind: "start", label: "Start again" }],
        };
      return {
        state: "Working",
        line: `${agent} is working on this ticket`,
        actions: run ? [...chat, { kind: "stop" }] : chat,
      };
    case "in_line":
      return {
        state: standing.behind === "undo" ? "Starting" : "In line",
        line: waiting(standing, agent),
        // After the five seconds there is no move to take back, only a start.
        actions: !run
          ? []
          : standing.behind === "undo"
            ? [{ kind: "undo" }]
            : [
                { kind: "cancel" },
                // One you start yourself never waits for a place or a blocker.
                ...(names.automatic &&
                (standing.behind === "places" || standing.behind === "blockers")
                  ? [{ kind: "start" as const, label: `Start ${agent} now` }]
                  : []),
              ],
      };
    case "working_elsewhere":
      if (standing.no_news)
        return {
          state: "No news",
          line: `No news from ${standing.computer} since ${lastHeard(standing.since)}.`,
          actions: [{ kind: "start", label: `Start ${agent}` }],
        };
      return {
        state: "Working",
        line: `${agent} is working on this ticket on ${standing.computer}.`,
        actions: [],
      };
    case "waits": {
      const words = blocked(standing.reason, names, "start");
      if (standing.reason.kind === "you_stopped")
        return { ...words, actions: [...chat, ...words.actions] };
      // A step that starts by itself starts nobody for a ticket already there.
      return standing.reason.kind === "you_start" &&
        names.automatic &&
        !names.driveOnly &&
        !run
        ? {
            ...words,
            line: `${agent} starts by itself on tickets that arrive at ${step}. This one was already here.`,
          }
        : words;
    }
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
        line: `${said} The ticket stays at ${step}.`,
        actions: [...chat, { kind: "start", label: "Start again" }, ...dismiss],
      };
    }
  }
}
