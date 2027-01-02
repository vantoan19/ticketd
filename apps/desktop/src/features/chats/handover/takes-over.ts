/** What a handoff says: one sentence in the message box, one above the waiting message. */
import type { HandoverParty } from "@/features/chats/handover/party";
import type {
  HandoverOutstanding,
  HandoverState,
} from "@/features/chats/handover/state";
import { formatTime } from "@/lib/format";

export const nameOf = (party: HandoverParty) =>
  party.agent?.name ?? party.harness.name;

export const sameAgent = (from: HandoverParty, to: HandoverParty) =>
  from.agent?.id === to.agent?.id;

/** Who comes next: the other Agent, or for the same one the other Harness. */
export const nextName = (from: HandoverParty, to: HandoverParty) =>
  sameAgent(from, to) ? to.harness.name : nameOf(to);

const does = (from: HandoverParty, to: HandoverParty) =>
  sameAgent(from, to)
    ? `Switches to ${to.harness.name}`
    : `${nameOf(to)} takes over`;

/** In the message box, before anything is sent. */
export function lineWords({
  from,
  to,
  running,
  guest,
  restartAt,
  over = 0,
}: {
  from: HandoverParty;
  to: HandoverParty;
  running: boolean;
  /** Somebody else is answering than the one who hands off. */
  guest?: boolean | undefined;
  /** The scheduled restart that sending cancels. */
  restartAt?: string | null | undefined;
  /** Characters too long. */
  over?: number | undefined;
}) {
  if (over)
    return `${over.toLocaleString("en-US")} characters too long for ${nextName(from, to)}`;
  if (guest && running)
    return `${does(from, to)} from ${nameOf(from)} after this answer`;
  const cancels = restartAt
    ? ` and cancels the ${formatTime(new Date(restartAt))} restart`
    : "";
  return `${does(from, to)} ${running ? "after this turn" : "with this message"}${cancels}`;
}

/** What is still running, by the name of the first. */
function things([first, ...more]: HandoverOutstanding[]) {
  if (!first) return "";
  if (more.length) return `${first.title} and ${more.length} more end`;
  // A change on its way to a service ends when the service answers.
  return first.kind === "service_change"
    ? `${first.title} answers`
    : `${first.title} ends`;
}

export interface Waiting {
  sentence: string;
  /** What the row's own button does. */
  act?:
    | "check"
    | "start"
    | "retry"
    | "sign_in"
    | "folder"
    | "now"
    | "stop_work"
    | "stop_all";
  /** The button's words. */
  label?: string;
  tooltip?: string;
  /** It needs the person. */
  stuck?: boolean;
  /** It only waits for a click: nothing went wrong. */
  calm?: boolean;
  busy?: boolean;
}

/** Antigravity can stop its helpers by closing the outgoing program. */
function groupStop(state: HandoverState): HandoverOutstanding[] {
  if (state.from.harness.id !== "antigravity" || state.set_aside) return [];
  // An outside service can still settle after the program has closed.
  const work = state.outstanding.filter((one) => one.kind !== "service_change");
  return work.every(
    (one) =>
      (one.kind === "background_task" ||
        (one.kind === "sub_agent" && one.id !== "starting")) &&
      !one.stoppable &&
      !one.stopping,
  )
    ? work
    : [];
}

/** Above a sent message: what it waits for, and the one thing to do about it. */
export function waitingWords(
  state: HandoverState,
  {
    folder,
    guest,
    signedIn,
  }: {
    folder?: string | undefined;
    guest?: boolean;
    signedIn?: boolean | undefined;
  },
): Waiting {
  const { from, to, phase, waits, running } = state;
  const next = nextName(from, to);
  if (phase === "unknown")
    return {
      sentence: `No answer. ${next} may have started`,
      act: "check",
      label: "Check again",
      stuck: true,
    };
  if (phase === "starting" || phase === "sending")
    return { sentence: `Starting ${next}…`, busy: true };
  const left = state.outstanding.filter((one) => one.kind !== "turn");
  if (phase === "waiting" && !running && left.length) {
    // Nothing can say whether a program ended: ticketd only looks again.
    if (left.every((one) => one.kind === "program"))
      return {
        sentence: `ticketd can’t tell whether ${nameOf(from)}’s work has ended`,
        act: "check",
        label: "Check again",
        stuck: true,
      };
    const sentence = `${does(from, to)} when ${things(left)}`;
    const group = groupStop(state);
    if (group.length)
      return {
        sentence,
        act: "stop_all",
        label: "Stop them",
        tooltip: `${from.harness.name} can only stop everything at once: ${group.map((one) => one.title).join(", ")}`,
      };
    const individual = left.filter((one) => one.stoppable);
    return {
      sentence,
      ...(individual.length && {
        act: "stop_work",
        label: individual.length === 1 ? "Stop it" : "Stop them",
        tooltip: individual.map((one) => one.title).join(", "),
      }),
    };
  }
  if (phase === "waiting" && state.timing === "stop" && !waits)
    return { sentence: `Stopping ${nameOf(from)}…`, busy: true };
  if (waits) {
    const start = { act: "start", label: `Start ${next}` } as const;
    const needs = { stuck: true } as const;
    switch (waits.why) {
      case "stopped":
        return {
          ...needs,
          ...start,
          calm: true,
          sentence: `You stopped ${nameOf(from)}. ${next} is waiting`,
        };
      case "failed":
        return {
          ...needs,
          ...start,
          sentence: `${from.harness.name} stopped with an error. ${next} is waiting`,
        };
      case "limit":
        return from.harness.id === to.harness.id
          ? {
              ...needs,
              act: "retry",
              label: "Try again",
              sentence: `${from.harness.name} reached your usage limit, and ${next} uses it too`,
            }
          : {
              ...needs,
              ...start,
              sentence: `${from.harness.name} reached your usage limit. ${next} is waiting`,
            };
      case "reopened":
        return {
          ...needs,
          ...start,
          calm: true,
          sentence: `ticketd was closed. ${next} is waiting`,
        };
      case "sign_in":
        return signedIn
          ? {
              ...needs,
              ...start,
              calm: true,
              sentence: `${to.harness.name} is signed in. ${next} is waiting`,
            }
          : {
              ...needs,
              act: "sign_in",
              label: "Sign in",
              sentence: `${to.harness.name} is signed out, so ${next} can’t start`,
            };
      case "folder":
        return {
          ...needs,
          act: "folder",
          label: "Choose folder",
          sentence: `The folder ${folder ?? "of this Chat"} moved, so ${next} can’t start`,
        };
      case "account_review":
        return { ...needs, sentence: waits.sentence ?? "" };
      case "changed":
        return { ...needs, ...start, sentence: waits.sentence ?? "" };
      case "refused":
        return {
          ...needs,
          act: "retry",
          label: "Try again",
          sentence: waits.sentence ?? `${next} didn’t start`,
        };
      case "gone":
        return { ...needs, sentence: waits.sentence ?? "" };
    }
  }
  return {
    sentence:
      guest && running
        ? `${does(from, to)} from ${nameOf(from)} after this answer`
        : `${does(from, to)} after this turn`,
    act: "now",
    label: sameAgent(from, to) ? "Switch now" : "Take over now",
  };
}

const counted = (count: number, one: string, article: "a" | "an" = "a") =>
  count === 1 ? `${article} ${one}` : `${count} ${one}s`;

const list = (parts: string[]) =>
  parts.length < 2
    ? parts.join("")
    : `${parts.slice(0, -1).join(", ")} and ${parts.at(-1)}`;

/** What "Take over now" stops, said before it is pressed. */
export function stopsWords({ from, would_stop }: HandoverState) {
  const staying = would_stop?.stay_running ?? 0;
  const also =
    would_stop && staying === 0
      ? list(
          [
            would_stop.sub_agents &&
              counted(would_stop.sub_agents, "Sub-agent"),
            would_stop.background_tasks &&
              counted(would_stop.background_tasks, "command"),
          ].filter((part) => typeof part === "string"),
        )
      : "";
  const advice = would_stop?.advice
    ? ` Withdraws ${counted(would_stop.advice, "unanswered Advice question", "an")}.`
    : "";
  const stays = staying
    ? ` ${staying === 1 ? "1 Sub-agent or command stays running." : `${staying} Sub-agents or commands stay running.`} ${from.harness.id === "antigravity" ? "Use Stop them after the Turn ends." : "Wait for them to end."}`
    : "";
  return `Stops ${nameOf(from)}${also ? `, ${also}` : ""} first.${advice}${stays} Edits and changes already made in outside services stay.`;
}
