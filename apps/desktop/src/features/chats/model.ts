import type { TurnSaves } from "@/features/artifacts/chat/TurnArtifactCards";
import type {
  LinkedRecord,
  ChatSummary,
  ChatChange,
  Gone,
  ChatSnapshot,
  ChatState,
  ChatStatus,
  Problem,
  RecordChange,
  Step,
  StepTarget,
  SubAgent,
  TicketdCall,
  TranscriptItem,
  ItemOf,
  ViewResponse,
} from "@/features/chats/client";
import {
  connectorProblem,
  connectorProblemCounts,
} from "@/features/chats/connector-steps";
import { changeHeld, changePending } from "@/features/chats/composer-settings";
import { needsYou } from "@/features/chats/chat-status";
import { scopeIsPath } from "@/features/chats/scope-path";
import {
  retryWords,
  stepRetries,
  turnChecks,
  type Retry,
} from "@/features/chats/turn-checks";
import {
  count,
  exploredCounts,
  isContextInjectionStep,
  stretchesOf,
  type TurnBlock,
} from "@/features/chats/stretch";
import { formatTime, plural } from "@/lib/format";
import { firstSentence } from "@/lib/plain-text";
import { keepUnchanged } from "@/lib/workspace-reads";

export { keepUnchanged };

/** Lineage of `applyChange(..., { kind: "text" })` arrays so `turns()` can update a streaming response in O(1). */
const textDeltaFrom = new WeakMap<
  TranscriptItem[],
  { root: TranscriptItem[]; index: number }
>();

/**
 * The base `items` array for a sequence of pure streaming text deltas.
 * Pure `applyChange(..., { kind: "text" })` updates return the same root.
 */
export function textDeltaRoot(items: TranscriptItem[]): TranscriptItem[] {
  return textDeltaFrom.get(items)?.root ?? items;
}

/** Lineage of `turns()` arrays produced by the O(1) streaming text-delta fast path. */
const partsDeltaFrom = new WeakMap<TranscriptPart[], TranscriptPart[]>();

/**
 * The base `parts` array for a sequence of pure streaming text deltas.
 * Structural changes (new items, turn transitions, sub-agent updates) start a new root.
 */
export function partsDeltaRoot(parts: TranscriptPart[]): TranscriptPart[] {
  return partsDeltaFrom.get(parts) ?? parts;
}

/**
 * Applies one change-log entry to the snapshot it follows. Returns "resync"
 * when the entry does not follow directly (a gap, or the host says the log no
 * longer reaches back), so the caller reopens the Chat instead of guessing.
 */
export function applyChange(
  snapshot: ChatSnapshot,
  change: ChatChange,
): ChatSnapshot | "resync" {
  if (change.seq <= snapshot.cursor) return snapshot;
  if (change.kind === "resync" || change.seq !== snapshot.cursor + 1)
    return "resync";
  const cursor = change.seq;
  if (change.kind === "chat")
    // Parts that did not change keep their objects, so what draws them does not draw again.
    return {
      ...snapshot,
      chat: keepUnchanged(snapshot.chat, change.chat),
      cursor,
    };
  if (change.kind === "history") {
    const earlierIds = new Set(change.items.map((item) => item.id));
    return {
      ...snapshot,
      cursor,
      history_start: change.history_start,
      earlier: change.earlier,
      items: [
        ...change.items,
        ...snapshot.items.filter((item) => !earlierIds.has(item.id)),
      ],
    };
  }
  if (change.kind === "text") {
    for (let i = snapshot.items.length - 1; i >= 0; i--) {
      const item = snapshot.items[i];
      if (item && item.id === change.item_id) {
        if (item.kind !== "response") return { ...snapshot, cursor };
        const items = snapshot.items.slice();
        items[i] = { ...item, text: item.text + change.text };
        const previous = textDeltaFrom.get(snapshot.items);
        textDeltaFrom.set(items, {
          root:
            previous && previous.index === i ? previous.root : snapshot.items,
          index: i,
        });
        return { ...snapshot, cursor, items };
      }
    }
    return { ...snapshot, cursor };
  }
  for (let i = snapshot.items.length - 1; i >= 0; i--) {
    if (snapshot.items[i]?.id === change.item.id) {
      const items = snapshot.items.slice();
      items[i] = change.item;
      return { ...snapshot, cursor, items };
    }
  }
  const at = snapshot.items.findIndex((item) => item.id === change.before);
  const items = snapshot.items.slice();
  items.splice(at < 0 ? items.length : at, 0, change.item);
  return { ...snapshot, cursor, items };
}

/**
 * What a reopened Chat shows. It is sent before the steps older than its history are
 * counted; until those counts arrive, its sub-agents keep the ones on show.
 */
export function reopened(
  shown: ChatSnapshot,
  opened: ChatSnapshot,
): ChatSnapshot {
  const before = new Map(
    shown.chat.sub_agents.map((agent) => [agent.id, agent]),
  );
  const sub_agents = opened.chat.sub_agents.map((agent) => {
    const { steps_count, files_changed } = before.get(agent.id) ?? agent;
    return agent.steps_count !== undefined || steps_count === undefined
      ? agent
      : {
          ...agent,
          steps_count,
          ...(files_changed !== undefined && { files_changed }),
        };
  });
  return { ...opened, chat: { ...opened.chat, sub_agents } };
}

/** Running, succeeded, and any other outcome; then what three or more count as. */
const STEP_VERBS = {
  read: ["Reading", "Read", "Read", "file"],
  list: ["Listing", "Listed", "List", "folder"],
  search: ["Searching for", "Searched for", "Search for", "time"],
  edit: ["Editing", "Edited", "Edit", "file"],
  create: ["Creating", "Created", "Create", "file"],
  delete: ["Deleting", "Deleted", "Delete", "file"],
  run: ["Running", "Ran", "Run", "command"],
  web: [
    "Searching the web for",
    "Searched the web for",
    "Search the web for",
    "time",
  ],
  fetch: ["Fetching", "Fetched", "Fetch", "page"],
  other: ["Using", "Used", "Use", "tool"],
} as const;

/** A ticketd call's verb: running, succeeded, and any other outcome (and an approval's). */
const TICKETD_VERBS: Record<
  TicketdCall["verb"],
  readonly [string, string, string]
> = {
  read: ["Reading", "Read", "Read"],
  list: ["Listing", "Listed", "List"],
  search: ["Searching", "Searched", "Search"],
  create: ["Creating", "Created", "Create"],
  change: ["Changing", "Changed", "Change"],
  set: ["Setting", "Set", "Set"],
  post: ["Posting", "Posted", "Post"],
  comment: ["Commenting", "Commented", "Comment"],
  add: ["Adding", "Added", "Add"],
  move: ["Moving", "Moved", "Move"],
  restore: ["Restoring", "Restored", "Restore"],
  tag: ["Tagging", "Tagged", "Tag"],
  untag: ["Untagging", "Untagged", "Untag"],
  run: ["Running", "Ran", "Run"],
};

/** Names a Project, Document or Plan by id; undefined when it is not known here. */
export type RecordName = (kind: string, id: string) => string | undefined;

/** Names the records linked to a Chat by their titles. */
export const recordNamer =
  (links: { kind: string; id: string; title: string }[]): RecordName =>
  (kind, id) =>
    links.find((link) => link.kind === kind && link.id === id)?.title;

/**
 * ticketd calls as one sentence, one clause per call: "Read `T-MP4`, then set it to
 * In progress". A verb is said once while it repeats ("Read `T-12` and `T-13`"), and
 * a call on the reference the one before it named calls it "it". `tense` 0 is
 * running, 1 done, 2 any other outcome or an approval; `lower` starts with a lowercase
 * verb, to follow "wants to". A record the view knows reads by its title, any other
 * by its id.
 */
export function ticketdParts(
  calls: TicketdCall[],
  tense: 0 | 1 | 2,
  name: RecordName = () => undefined,
  lower = false,
): StepWords["parts"] {
  const parts: StepWords["parts"] = [];
  const reference = (call: TicketdCall | undefined) =>
    call?.words.find((word) => word.code && !word.record)?.text;
  // A call made again word for word, right after itself, is one clause, "(3 times)",
  // not said again; one made again after another call keeps its place in the order.
  const said: { call: TicketdCall; times: number }[] = [];
  for (const call of calls) {
    const last = said[said.length - 1];
    const again =
      last &&
      last.call.verb === call.verb &&
      JSON.stringify(last.call.words) === JSON.stringify(call.words)
        ? last
        : undefined;
    if (again) again.times += 1;
    else said.push({ call, times: 1 });
  }
  said.forEach(({ call, times }, index) => {
    const before = said[index - 1]?.call;
    const repeats = before?.verb === call.verb;
    if (index > 0) {
      if (repeats)
        parts.push({
          text: said[index + 1]?.call.verb === call.verb ? "," : "and",
        });
      else parts.push({ text: "," }, { text: "then" });
    }
    if (!repeats) {
      const verb = TICKETD_VERBS[call.verb][tense];
      parts.push({ text: index > 0 || lower ? verb.toLowerCase() : verb });
    }
    const it = !repeats && reference(call) === reference(before);
    for (const word of call.words) {
      const title = word.record ? name(word.record, word.text) : undefined;
      parts.push(
        title
          ? { text: title }
          : word.record
            ? { text: word.text.slice(0, 8), code: true }
            : word.code && it && word.text === reference(before)
              ? { text: "it" }
              : word.code
                ? { text: word.text, code: true }
                : { text: word.text },
      );
    }
    if (times > 1) parts.push({ text: `(${times} times)` });
  });
  return parts;
}

/** Parts as one string, with "," set against the word before it. */
export const partsText = (parts: StepWords["parts"]) =>
  parts
    .map((part) => part.text)
    .join(" ")
    .replace(/ ,/g, ",");

/** What a connector call does, without its service: "Comment on MOR-128". */
export function connectorAction(call: TicketdCall, tense: 1 | 2 = 2): string {
  const words =
    call.words.at(-2)?.text === "in" ? call.words.slice(0, -2) : call.words;
  return partsText(ticketdParts([{ ...call, words }], tense));
}

const OUTCOME_WORDS = {
  failed: "Failed",
  blocked: "Blocked",
  declined: "Declined",
  not_finished: "Not finished",
  unknown: "Not confirmed",
} as const;

/**
 * A step as a row shows it. A row that merges a run of reads and searches ("Explored 6
 * files · 2 searches") keeps what each kind named, for when it opens.
 */
export type ViewStep = Step & {
  explored?: { files: StepTarget[]; searches: StepTarget[] };
  /** Identities of the stored steps contributing to this transcript row. */
  sourceKeys?: string[];
  /** The stored tool item that owns this Step’s captured diff. */
  toolId?: string;
  turnId?: string | null;
  owner?: string | null;
  retry?: Retry;
};

/** A line count, with a comma from 1,000 up. */
export const lineCount = (lines: number) => lines.toLocaleString("en-US");

/** "+57", or "+19 −1" once something was removed: a count of nothing is not said. */
export const diffstat = (added: number, removed: number) =>
  removed > 0
    ? `+${lineCount(added)} −${lineCount(removed)}`
    : `+${lineCount(added)}`;

export type StepWords = {
  /**
   * The row's words in order; `code` ones are targets. A `path` is a
   * file or folder (its folder muted, its name in ink); the `command` of a command
   * with no description is one muted line.
   */
  parts: { text: string; code?: boolean; path?: boolean; command?: boolean }[];
  /** At most one: an outcome word, a muted result such as "No matches", or a diffstat (12px mono). */
  suffix?: { text: string; outcome: boolean; diffstat?: boolean };
  /** The row's accessible name: "Run npm run test:limiter, Failed". */
  label: string;
  /** The muted line under an opened row: "Exit 1 · in apps/desktop". */
  detail: string;
};

/**
 * "12s", "2m 13s", "10m", "1h 4m": how long something took or has run. The
 * one way a Chat says a time; never "0s".
 */
export function duration(ms: number): string {
  const seconds = Math.max(1, Math.round(ms / 1000));
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes >= 60) {
    const rest = minutes % 60;
    return rest ? `${Math.floor(minutes / 60)}h ${rest}m` : `${minutes / 60}h`;
  }
  return seconds % 60 ? `${minutes}m ${seconds % 60}s` : `${minutes}m`;
}

/** "lines 40–90" for a read that names its lines. */
export function targetLines(target: StepTarget): string {
  if (!target.lines) return "";
  const [from, to] = target.lines;
  return from === to ? `line ${from}` : `lines ${from}–${to}`;
}

/** Characters of a ticketd sentence a row holds before it reads the harness's description. */
const TICKETD_SENTENCE_LIMIT = 64;

/**
 * A command's first line, as the one muted line of its row. When the command goes on, a
 * line that ends inside a quote or a bracket ("python3 -c \"") is cut back to before it,
 * and a line ending in a continuation loses its backslash: it never ends open.
 */
export function commandLine(command: string): string {
  const [first = command, ...more] = command.split("\n");
  if (more.length === 0) return first;
  const closing = new Map([
    ["(", ")"],
    ["[", "]"],
    ["{", "}"],
  ]);
  // Where the quote or bracket still open began.
  const open: { at: number; char: string }[] = [];
  let quote: { at: number; char: string } | undefined;
  for (let at = 0; at < first.length; at += 1) {
    const char = first.charAt(at);
    const top = open.at(-1);
    if (quote) {
      // A backslash escapes the next character inside double quotes.
      if (char === "\\" && quote.char === '"') at += 1;
      else if (char === quote.char) quote = undefined;
    } else if (char === "'" || char === '"' || char === "`")
      quote = { at, char };
    else if (closing.has(char)) open.push({ at, char });
    else if (top && closing.get(top.char) === char) open.pop();
  }
  const dangling = quote ?? open[0];
  // "$(" opens a substitution: the dollar goes with it.
  const from = dangling && first.charAt(dangling.at - 1) === "$" ? 1 : 0;
  const kept = dangling ? first.slice(0, dangling.at - from) : first;
  return kept.replace(/[\s\\]+$/, "") || first;
}

/**
 * Every word of a step row: `[icon] Verb target · suffix`. Only a step that succeeded
 * is in the past tense; any other outcome keeps the plain verb and says its word.
 */
export function stepWords(
  step: ViewStep,
  name: RecordName = () => undefined,
  chatFolder?: string,
  check?: { result: string; failed: boolean },
): StepWords {
  const state = step.state ?? "done";
  const targets = step.targets ?? [];
  const omitted = step.omitted_files;
  const key =
    step.kind === "read" && step.variant === "list"
      ? "list"
      : step.kind === "web" && step.variant === "fetch"
        ? "fetch"
        : step.kind;
  const [running, done, otherwise, noun] = STEP_VERBS[key];
  const verb =
    state === "running" ? running : state === "done" ? done : otherwise;
  const code = (text: string) => ({ text, code: true });
  // The targets of these steps are files and folders.
  const paths = ["read", "list", "edit", "create", "delete"].includes(key);
  const quoted = (text: string) => ({
    text: key === "web" ? `“${text}”` : text,
    code: key !== "web",
    ...(paths && { path: true }),
  });
  let parts: StepWords["parts"];
  if (step.ticketd?.length) {
    parts = ticketdParts(
      step.ticketd,
      state === "running" ? 0 : state === "done" ? 1 : 2,
      name,
    );
    // A sentence too long for a row, and the harness's own shorter account of it.
    const sentence = partsText(parts);
    if (
      step.description &&
      sentence.length > TICKETD_SENTENCE_LIMIT &&
      step.description.length < sentence.length
    )
      parts = [{ text: step.description }];
  } else if (step.variant === "plan") {
    // Claude Code keeps its plan in its own profile; the path says nothing more.
    parts = [
      {
        text: `${state === "running" ? "Writing" : state === "done" ? "Wrote" : "Write"} its plan`,
      },
    ];
  } else if (step.explored) {
    const { files, searches } = step.explored;
    parts = [
      {
        text: `Explored ${exploredCounts(files.length, searches.length)}`,
      },
    ];
  } else if (
    (step.kind === "run" || step.kind === "other") &&
    step.description
  ) {
    // Opened, the row shows the exact command or tool name.
    parts = [{ text: step.description }];
  } else if (step.kind === "other" && targets.length === 0) {
    parts = [
      {
        text: /^[\w.:-]+$/.test(step.target)
          ? `${verb} ${step.target}`
          : step.target,
      },
    ];
  } else if (step.kind === "run" && step.variant === "script") {
    parts = [
      { text: `${verb} a` },
      code(targets[0]?.text ?? ""),
      { text: "script" },
    ];
  } else if (step.kind === "run") {
    // `target` is the command as shown (ticketd without its path); `command` is what ran.
    const command = step.target || step.command || "";
    parts = [{ text: verb }, { ...code(commandLine(command)), command: true }];
  } else if (omitted) {
    const files =
      omitted.count === null
        ? "files (partial list)"
        : `${count(targets.length + omitted.count, "file")} (${count(omitted.count, "path")} omitted)`;
    parts = [{ text: `${verb} ${files}` }];
  } else if (targets.length > 2) {
    // "Searched for" counts as "Searched 3 times".
    const counted = verb.replace(/ for$/, "");
    parts = [{ text: `${counted} ${count(targets.length, noun)}` }];
  } else if (targets.length === 0) {
    // `rg --files` lists files, not a folder it names.
    const what = key === "list" ? "file" : noun;
    parts = [
      {
        text: key === "search" ? verb.replace(/ for$/, "") : `${verb} ${what}s`,
      },
    ];
  } else {
    const [first, second] = targets;
    parts = [{ text: verb }, quoted(first?.text ?? "")];
    if (second) parts.push({ text: "and" }, quoted(second.text));
    else if (first?.scope && key === "search")
      parts.push(
        { text: "in" },
        {
          ...code(first.scope),
          ...(scopeIsPath(first.scope) && { path: true }),
        },
      );
  }
  const suffix = check
    ? { text: check.result, outcome: check.failed }
    : step.retry && step.retry !== "failed"
      ? { text: `Failed, then ${step.retry}`, outcome: false }
      : state === "failed" && step.timed_out
        ? { text: "Timed out", outcome: true }
        : state in OUTCOME_WORDS
          ? {
              text:
                connectorProblem(step)?.outcome ??
                OUTCOME_WORDS[state as keyof typeof OUTCOME_WORDS],
              outcome: true,
            }
          : state === "done" && step.no_matches
            ? { text: "No matches", outcome: false }
            : state === "done" &&
                step.added_lines != null &&
                step.removed_lines != null
              ? {
                  text: `${omitted ? "At least " : ""}${diffstat(step.added_lines, step.removed_lines)}`,
                  outcome: false,
                  diffstat: true,
                }
              : undefined;
  const words = partsText(parts);
  const spoken = suffix?.diffstat
    ? omitted
      ? `at least ${count(step.added_lines ?? 0, "line")} added and ${count(step.removed_lines ?? 0, "line")} removed`
      : step.removed_lines
        ? `${step.added_lines} lines added, ${step.removed_lines} removed`
        : `${step.added_lines} lines added`
    : suffix?.text;
  const single = targets.length === 1 && !step.command ? targets[0] : undefined;
  const took = step.duration_ms ? duration(step.duration_ms) : "";
  // "Exit 1 · 4s", "Stopped after 10m": how it ended and how long it took.
  const detail = [
    step.timed_out
      ? took && `Stopped after ${took}`
      : step.exit_code
        ? `Exit ${step.exit_code}`
        : "",
    step.timed_out ? "" : took,
    step.folder && step.folder !== chatFolder ? `in ${step.folder}` : "",
    single ? targetLines(single) : "",
  ]
    .filter(Boolean)
    .join(" · ");
  return {
    parts,
    ...(suffix && { suffix }),
    label: spoken ? `${words}, ${spoken}` : words,
    detail,
  };
}

/**
 * Consecutive steps of the same kind and outcome as one row ("Read 6 files"), which
 * opens to its targets. A run of reads and searches that finished merges into one
 * row, "Explored 6 files · 2 searches". Commands never merge, so each one's output
 * stays one level down. Steps with a different outcome word ("No matches", "Timed
 * out", "Failed") never merge, so the word stays on a row of its own.
 */
const sum = (a: number | null | undefined, b: number | null | undefined) =>
  a != null && b != null ? a + b : null;

/** A read of files, or a search that found something, which finished. */
const exploring = (step: ViewStep) =>
  ((step.kind === "read" && step.variant !== "list") ||
    (step.kind === "search" && !step.no_matches)) &&
  (step.state ?? "done") === "done" &&
  !step.omitted_files;

export function mergeSteps(steps: ViewStep[]): ViewStep[] {
  const rows: ViewStep[] = [];
  let owned = false;
  for (const step of steps) {
    const last = rows.at(-1);
    const explore =
      last &&
      exploring(last) &&
      exploring(step) &&
      (last.explored !== undefined || last.kind !== step.kind);
    const same =
      last &&
      !last.pictures?.length &&
      !step.pictures?.length &&
      (explore ||
        (step.kind !== "run" &&
          !last.explored &&
          last.kind === step.kind &&
          (last.variant ?? null) === (step.variant ?? null) &&
          (last.state ?? "done") === (step.state ?? "done") &&
          !last.retry &&
          !step.retry &&
          // A different outcome word ("No matches") keeps its own row.
          Boolean(last.no_matches) === Boolean(step.no_matches) &&
          Boolean(last.timed_out) === Boolean(step.timed_out)));
    if (!last || !same) {
      rows.push(step);
      owned = false;
      continue;
    }
    // A merged row opens to its targets, so no one step's output comes with it.
    let merged: ViewStep;
    if (owned) {
      merged = last;
    } else {
      merged = { ...last };
      if (last.targets) merged.targets = last.targets.slice();
      if (last.sourceKeys) merged.sourceKeys = last.sourceKeys.slice();
      if (last.explored) {
        merged.explored = {
          files: last.explored.files.slice(),
          searches: last.explored.searches.slice(),
        };
      }
      delete merged.output;
      delete merged.full_output;
      delete merged.result;
      delete merged.truncated;
      rows[rows.length - 1] = merged;
      owned = true;
    }
    if (step.sourceKeys) {
      if (merged.sourceKeys) merged.sourceKeys.push(...step.sourceKeys);
      else merged.sourceKeys = step.sourceKeys.slice();
    }
    if (last.omitted_files || step.omitted_files) {
      merged.omitted_files = {
        count:
          last.omitted_files?.count === null ||
          step.omitted_files?.count === null
            ? null
            : (last.omitted_files?.count ?? 0) +
              (step.omitted_files?.count ?? 0),
      };
    }
    if (explore && !merged.explored) {
      merged.explored = {
        files: merged.kind === "read" ? (merged.targets?.slice() ?? []) : [],
        searches:
          merged.kind === "search" ? (merged.targets?.slice() ?? []) : [],
      };
    }
    if (step.targets && step.targets.length > 0) {
      if (merged.targets) merged.targets.push(...step.targets);
      else merged.targets = step.targets.slice();
    } else if (!merged.targets) {
      merged.targets = [];
    }
    if (explore && merged.explored) {
      // What each kind named, so the opened row lists files apart from searches.
      if (step.kind === "read" && step.targets) {
        merged.explored.files.push(...step.targets);
      } else if (step.kind === "search" && step.targets) {
        merged.explored.searches.push(...step.targets);
      }
      merged.no_matches = false;
      continue;
    }
    merged.no_matches = Boolean(last.no_matches && step.no_matches);
    // Diffstats add up only when every merged step has one.
    merged.added_lines = sum(last.added_lines, step.added_lines);
    merged.removed_lines = sum(last.removed_lines, step.removed_lines);
  }
  return rows;
}

/** A reasoning row with no text leaves the list once it ends; one cut off stays. */
export const reasoningShown = (item: ItemOf<"reasoning">) =>
  item.state !== "done" || Boolean(item.text?.trim());

/** A plan whose turn ended with every step done: one row in the fold. */
export const planFinished = (item: ItemOf<"plan">) =>
  item.state === "ended" &&
  item.steps.length > 0 &&
  item.steps.every((step) => step.status === "completed");

/** A plan its turn ended without finishing, or whose stop did not confirm: a card. */
export const planUnfinished = (item: ItemOf<"plan">) =>
  item.state !== "running" && item.steps.length > 0 && !planFinished(item);

/** One row of a turn, in the order it happened. `kept` rows are never folded. */
export type TurnRow =
  | {
      kind: "step";
      key: string;
      step: ViewStep;
      /** The answered approval this step waited on: "You allowed this for this session". */
      decision?: string;
      kept?: false;
    }
  /**
   * A progress note: a response the harness wrote while the turn was still
   * running, with more work after it (or the turn still going). It is part of the
   * work, so it has no reply actions; the turn's `final` response is the answer.
   */
  | { kind: "progress"; key: string; item: ViewResponse; kept?: false }
  | {
      kind: "record";
      key: string;
      change: RecordChange;
      kept?: false;
    }
  | { kind: "receipt"; key: string; item: ItemOf<"request">; kept: true }
  | { kind: "note"; key: string; item: ItemOf<"marker">; kept: true }
  /** The harness's warnings in the turn, as one quiet line that opens to them. */
  | {
      kind: "warnings";
      key: string;
      items: ItemOf<"marker">[];
      kept?: false;
    }
  /** One run of a direct sub-agent; folds when finished, stays visible while running or waiting. */
  | { kind: "sub_agent"; key: string; item: ItemOf<"sub_agent">; kept?: false }
  /** #367: a reasoning row, and a plan that finished every step. */
  | { kind: "reasoning"; key: string; item: ItemOf<"reasoning">; kept?: false }
  | { kind: "plan"; key: string; item: ItemOf<"plan">; kept?: false };

/**
 * A turn, or one segment of it after a steer: your message's work through its end.
 * While it runs it shows its rows as they come; once it ends they fold under one
 * row, and the final response and the end marker stay outside.
 */
export type Turn = {
  key: string;
  /** When the turn (or, after a steer, this segment) started: an ISO time. */
  started?: string;
  /** When it ended; none while it runs or when the stop was not confirmed. */
  ended?: string;
  /** Still running: nothing folds and there is no turn row. */
  live: boolean;
  /** Stop was asked for and not confirmed: the turn row shows, open. */
  unconfirmed: boolean;
  /** "Worked for 2m 13s · 1 failed". */
  label: string;
  /** Duration/outcome phrase without failed-step count (main Chat counts failed sub-agents separately). */
  summaryLabel?: string;
  /** Elapsed phrase alone (used in Summary detail mode). */
  summarySpan?: string;
  /** The Harness that wrote it; absent from older hosts. */
  harness?: ItemOf<"turn">["harness"];
  rows: TurnRow[];
  /**
   * What the turn changed in ticketd as its records row says it: the host's netted
   * list. Older hosts send none, and each change is then its own sentence.
   */
  changes: RecordChange[];
  /**
   * The same rows as the turn shows them: its notes and kept rows, and its work as
   * stretches between the notes. The last stretch of a running turn is ongoing.
   */
  blocks: TurnBlock[];
  /** Which Artifact saves belong here. */
  saves?: TurnSaves;
  /** The turn's last response, when no step follows it. */
  final?: ViewResponse;
  /** Why the turn stopped: stopped, quit or failed. */
  marker?: ItemOf<"marker">;
  /** A plan the turn ended with unfinished: a card above the final response. */
  plan?: ItemOf<"plan">;
  /** The files the turn changed, below the response and stop marker. */
  files?: ItemOf<"files">;
  /** The turn ran commands that edited files the files row cannot list. */
  commandEdits?: boolean;
  /** Latest observed checks, after the last segment of the Turn. */
  checks?: ReturnType<typeof turnChecks>;
  screenshots?: { stepId: string; history: readonly TranscriptItem[] };
  /** Every item the turn holds, for the reading position. */
  ids: string[];
};

export type { Stretch, TurnBlock } from "@/features/chats/stretch";

export type TranscriptPart =
  | { kind: "item"; item: TranscriptItem }
  | { kind: "turn"; turn: Turn }
  /** A quiet line between a sub-agent's runs ("Resumed by the main agent"). */
  | { kind: "divider"; key: string; label: string }
  /** Where the person's message would be: the turn after it was not started by the person. */
  | {
      kind: "started";
      key: string;
      by: "harness" | "ticketd" | "ticketd_continue";
      subAgent: string | undefined;
      harness: ItemOf<"turn">["harness"];
      /** The turn before this one ended at a usage limit. */
      afterLimit: boolean;
    };

// Fresh history skips attachment-only messages in the desktop command.
export function canPickHistoryMessage(item: TranscriptItem): boolean {
  return (
    item.kind === "response" ||
    (item.kind === "user" &&
      (!item.attachments?.length || /\P{White_Space}/u.test(item.text)))
  );
}

export function failureMarkerMatches(
  marker: ItemOf<"marker"> | undefined,
  text: string | null | undefined,
) {
  const message = marker?.message?.trim();
  return (
    marker?.reason === "failed" && Boolean(message) && message === text?.trim()
  );
}

export function visibleChatProblem(
  problem: ChatState["problem"],
  parts: TranscriptPart[],
) {
  if (problem?.kind !== "usage_limit" || !problem.past) return problem;
  // The past notice describes the last Turn. Its diagnostic is already kept
  // by the end marker or the response directly above it.
  const last = lastOf(parts, (part) => part.kind === "turn");
  return failureMarkerMatches(last?.turn.marker, problem.message)
    ? { ...problem, message: null }
    : problem;
}

/** What the turn row says, by how the segment ended. */
const TURN_WORDS = {
  worked: ["Worked for", "Worked"],
  continued: ["Continued for", "Continued"],
  stopped: ["Stopped after", "Stopped"],
  failed: ["Failed after", "Failed"],
  unconfirmed: ["Stop not confirmed after", "Stop not confirmed"],
} as const;

/** A sub-agent view's work line: contact lost reads as such, not as "Stopped". */
export const SUB_AGENT_WORDS = {
  lost: ["Contact lost after", "Contact lost"],
} as const;
/** The same, for a harness that never says when a sub-agent finishes. */
export const SUB_AGENT_ENDS_WITH_TURN = {
  lost: SUB_AGENT_WORDS.lost,
  ended: ["Ended with the turn after", "Ended with the turn"],
} as const;
export type SubAgentWords =
  typeof SUB_AGENT_WORDS | typeof SUB_AGENT_ENDS_WITH_TURN;

const PROBLEM_COUNTS = [
  ["failed", "failed"],
  ["blocked", "blocked"],
  ["declined", "declined"],
  ["not_finished", "not finished"],
  ["unknown", "not confirmed"],
] as const;

type Segment = {
  turnId?: string;
  steer: boolean;
  started?: string;
  /** Set when a steer ended the segment while its turn went on. */
  until?: string;
  members: TranscriptItem[];
};

/** The last element that passes `test`. */
export function lastOf<T, S extends T>(
  list: readonly T[],
  test: (value: T) => value is S,
): S | undefined;
export function lastOf<T>(
  list: readonly T[],
  test: (value: T) => boolean,
): T | undefined;
export function lastOf<T>(list: readonly T[], test: (value: T) => boolean) {
  for (let index = list.length - 1; index >= 0; index -= 1) {
    const value = list[index];
    if (value !== undefined && test(value)) return value;
  }
  return undefined;
}

const time = (stamp: string | null | undefined) => {
  const value = stamp ? Date.parse(stamp) : NaN;
  return Number.isNaN(value) ? undefined : value;
};

/** "Answered · Fail open", "Expired · rm -rf dist": a request's receipt row. */
export function receiptLine(request: ItemOf<"request">) {
  const subject = request.subject ?? request.title;
  if (request.state === "expired") return `Expired · ${subject}`;
  return `Answered · ${request.answer ?? subject}`;
}

/** A response before the turn knows whether it is the final answer or a progress note. */
type DraftResponse = {
  kind: "response";
  key: string;
  item: ViewResponse;
  kept?: false;
};

/** Joins two response fragments with a paragraph break when they do not already have one. */
export function joinResponseText(first: string, next: string): string {
  if (!first) return next;
  if (!next) return first;
  const trailing = first.endsWith("\n\n") ? 2 : first.endsWith("\n") ? 1 : 0;
  const leading = next.startsWith("\n\n") ? 2 : next.startsWith("\n") ? 1 : 0;
  const gap =
    trailing + leading >= 2 ? "" : trailing + leading === 1 ? "\n" : "\n\n";
  return `${first}${gap}${next}`;
}

/** Merges consecutive response items with no steps between them into one response. */
function mergeResponses(first: ViewResponse, next: ViewResponse): ViewResponse {
  const state =
    first.state === "streaming" || next.state === "streaming"
      ? "streaming"
      : first.state === "partial" || next.state === "partial"
        ? "partial"
        : "complete";
  return {
    ...first,
    text: joinResponseText(first.text, next.text),
    state,
    sourceIds: [
      ...(first.sourceIds ?? [first.id]),
      ...(next.sourceIds ?? [next.id]),
    ],
  };
}

function projectedSteps(
  item: ItemOf<"steps">,
  running: Step["state"],
  retries?: ReadonlyMap<string, Retry>,
): ViewStep[] {
  return item.steps.flatMap((original, index) => {
    // The dock holds a step waiting on its approval until decided.
    if (original.awaiting && original.state === "running") return [];
    const key = `${item.id}:${index}`;
    const retry = retries?.get(key);
    return [
      {
        ...original,
        ...(original.state === "running" && { state: running }),
        sourceKeys: [key],
        toolId: item.id,
        turnId: item.turn_id ?? null,
        owner: item.owner ?? null,
        ...(retry && { retry }),
      },
    ];
  });
}

/**
 * A turn's rows in order, and every step as it now reads. Steps merge across the
 * items they arrived in. `running` is what a step still running reads as: running,
 * or Not finished once its turn ended, or Not confirmed after an unconfirmed stop.
 */
function rowsOf(
  members: TranscriptItem[],
  running: Step["state"],
  launched: ReadonlySet<string> = new Set(),
  retries: ReadonlyMap<string, Retry> = stepRetries(members),
  seenThrough?: string,
) {
  const rows: (TurnRow | DraftResponse)[] = [];
  const all: ViewStep[] = [];
  // What the turn's records row says: the host's net list, from the turn's last
  // records item (it holds the whole turn's).
  let net: RecordChange[] | undefined;
  let steps: ViewStep[] = [];
  // The last step pushed started a background task.
  let sealed = false;
  // One line for every warning, where the first one came.
  let warnings: Extract<TurnRow, { kind: "warnings" }> | undefined;
  const flush = () => {
    mergeSteps(steps).forEach((step) =>
      rows.push({ kind: "step", key: step.sourceKeys![0]!, step }),
    );
    steps = [];
  };
  for (const [index, item] of members.entries()) {
    // Keep the divider between records that would otherwise share a row.
    const afterSeen =
      seenThrough !== undefined && members[index - 1]?.id === seenThrough;
    if (afterSeen) {
      flush();
      warnings = undefined;
    }
    if (item.kind === "steps") {
      for (const step of projectedSteps(item, running, retries)) {
        const key = step.sourceKeys![0]!;
        all.push(step);
        // The step that started a background task keeps its own row, and its badge.
        // ... and nothing merges into it afterwards.
        const launching = key === `${item.id}:0` && launched.has(item.id);
        if (launching || sealed) flush();
        sealed = launching;
        if (step.decision) {
          // A step the person decided about stands alone, so its tooltip is its own.
          flush();
          rows.push({ kind: "step", key, step, decision: step.decision });
        } else steps.push(step);
      }
      continue;
    }
    flush();
    // The host told the decision on the step it was asked for.
    if (item.kind === "request" && item.folded) continue;
    if (item.kind === "sub_agent")
      rows.push({ kind: "sub_agent", key: item.id, item });
    else if (item.kind === "response") {
      const previous = rows.at(-1);
      if (previous?.kind === "response" && !afterSeen)
        previous.item = mergeResponses(previous.item, item);
      else rows.push({ kind: "response", key: item.id, item });
    } else if (item.kind === "reasoning") {
      if (reasoningShown(item))
        rows.push({ kind: "reasoning", key: item.id, item });
    } else if (item.kind === "plan") {
      if (planFinished(item)) rows.push({ kind: "plan", key: item.id, item });
    } else if (item.kind === "records") {
      item.changes.forEach((change, index) =>
        rows.push({
          kind: "record",
          key: `${item.id}:${index}`,
          change: { ...change, gone: item.gone?.[index] ?? null },
        }),
      );
      if (item.net)
        net = item.net.map((change, index) => ({
          ...change,
          gone: item.net_gone?.[index] ?? null,
        }));
    } else if (item.kind === "request" && item.state !== "pending")
      rows.push({ kind: "receipt", key: item.id, item, kept: true });
    else if (item.kind === "marker" && item.reason === "note")
      rows.push({ kind: "note", key: item.id, item, kept: true });
    else if (item.kind === "marker" && item.reason === "warning") {
      if (warnings) warnings.items.push(item);
      else {
        warnings = { kind: "warnings", key: item.id, items: [item] };
        rows.push(warnings);
      }
    }
  }
  flush();
  return { rows, steps: all, net };
}

/** A wait shorter than this is not worth saying. */
const WAIT_SAID_FROM = 5000;

/**
 * How long, within `from`–`to`, the segment's requests waited on the person: from
 * when each was asked until it was answered or expired, overlaps counted once.
 * Requests recorded without those times count for nothing.
 */
function waitedIn(members: TranscriptItem[], from: number, to: number) {
  const spans = members
    .flatMap((item) => {
      if (item.kind !== "request") return [];
      const asked = time(item.at);
      // A request still waiting waits until now (`to`).
      const resolved = item.state === "pending" ? to : time(item.resolved_at);
      if (asked === undefined || resolved === undefined) return [];
      const start = Math.max(from, asked);
      const end = Math.min(to, resolved);
      return end > start ? [[start, end] as const] : [];
    })
    .sort((a, b) => a[0] - b[0]);
  let total = 0;
  let reached = -Infinity;
  for (const [start, end] of spans) {
    const begin = Math.max(start, reached);
    if (end > begin) total += end - begin;
    reached = Math.max(reached, end);
  }
  return total;
}

/**
 * How long a running turn has worked since `since`: the time from then to `now`
 * less the time its requests waited on the person, as the fold counts it (LIVE2-8).
 */
export function workedFor(
  items: TranscriptItem[],
  since: string,
  now: number,
): number {
  const from = time(since);
  if (from === undefined) return NaN;
  return Math.max(0, now - from - waitedIn(items, from, now));
}

function savedConnectorStep(item: TranscriptItem): boolean {
  return (
    item.kind === "steps" &&
    item.steps.some((step) => step.ticketd?.[0]?.receipt)
  );
}

type StreamingTurnsCache = {
  root: TranscriptItem[];
  items: TranscriptItem[];
  streamingIndex: number;
  lastTurnPartIndex: number;
  lastRowIndex: number;
  lastBlockIndex: number;
  activity: ChatState["activity"];
  problem: ChatState["problem"];
  turn_running: ChatState["turn_running"] | undefined;
  background_tasks: ChatState["background_tasks"] | undefined;
  has_composer: ChatState["has_composer"] | undefined;
  agent: SubAgentWords | undefined;
  readThrough: string | null | undefined;
  parts: TranscriptPart[];
};

const streamingTurnsCache: StreamingTurnsCache[] = [];
const STREAMING_CACHE_MAX = 4;

/**
 * The transcript as turns: each runs from your message through the turn's end, and
 * a steer starts a new segment of the same turn. Messages, session dividers and
 * anything outside a turn stay single items. `now` measures a turn whose stop was
 * not confirmed, which has not ended.
 */
export function turns(
  items: TranscriptItem[],
  chat: Pick<ChatState, "activity" | "problem"> &
    Partial<
      Pick<ChatState, "turn_running" | "background_tasks" | "read_through">
    >,
  now = Date.now(),
  agent?: SubAgentWords,
): TranscriptPart[] {
  const hasComposer = (chat as Partial<Pick<ChatState, "has_composer">>)
    .has_composer;
  const delta = textDeltaFrom.get(items);
  // O(1) fast path for streaming text chunks on the trailing live turn's response:
  // updates only the streaming progress row while keeping exact object identity for
  // every historical turn, earlier row, and completed stretch.
  for (let i = streamingTurnsCache.length - 1; i >= 0; i--) {
    const entry = streamingTurnsCache[i]!;
    if (
      entry.activity !== chat.activity ||
      entry.problem !== chat.problem ||
      entry.turn_running !== chat.turn_running ||
      entry.background_tasks !== chat.background_tasks ||
      entry.has_composer !== hasComposer ||
      entry.readThrough !== chat.read_through ||
      entry.agent !== agent
    ) {
      continue;
    }
    if (entry.items === items) {
      return entry.parts;
    }
    if (
      delta &&
      entry.root === delta.root &&
      entry.streamingIndex === delta.index
    ) {
      const nextItem = items[delta.index];
      const prevPart = entry.parts[entry.lastTurnPartIndex];
      if (prevPart?.kind === "turn") {
        const prevTurn = prevPart.turn;
        const prevRow = prevTurn.rows[entry.lastRowIndex];
        if (
          nextItem?.kind === "response" &&
          prevRow?.kind === "progress" &&
          nextItem.id === prevRow.item.id &&
          nextItem.turn_id === prevRow.item.turn_id &&
          nextItem.state === prevRow.item.state &&
          nextItem.owner === prevRow.item.owner
        ) {
          const nextRow: Extract<TurnRow, { kind: "progress" }> = {
            kind: "progress",
            key: nextItem.id,
            item: nextItem,
          };
          const nextRows = prevTurn.rows.slice();
          nextRows[entry.lastRowIndex] = nextRow;
          const nextBlocks = prevTurn.blocks.slice();
          nextBlocks[entry.lastBlockIndex] = nextRow;
          const nextTurn: Turn = {
            ...prevTurn,
            rows: nextRows,
            blocks: nextBlocks,
          };
          const nextParts = entry.parts.slice();
          nextParts[entry.lastTurnPartIndex] = {
            kind: "turn",
            turn: nextTurn,
          };
          partsDeltaFrom.set(
            nextParts,
            partsDeltaFrom.get(entry.parts) ?? entry.parts,
          );
          entry.items = items;
          entry.parts = nextParts;
          return nextParts;
        }
      }
    }
  }
  const launched = new Set<string>();
  for (const task of chat.background_tasks ?? [])
    if (task.tool_id) launched.add(task.tool_id);
  const timings = new Map<string, ItemOf<"turn">>();
  for (const item of items)
    if (item.kind === "turn") timings.set(item.turn_id, item);
  const parts: (TranscriptPart | Segment)[] = [];
  let open: Segment | undefined;
  const segmentsByTurn = new Map<string, Segment>();
  for (const item of items) {
    if (item.kind === "turn") {
      // A turn the person did not start has no message to open it: it opens its own segment, even before its first row.
      if (item.origin && open?.turnId !== item.turn_id) {
        open = { steer: false, members: [], turnId: item.turn_id };
        parts.push(open);
        segmentsByTurn.set(item.turn_id, open);
      }
      continue;
    }
    if (item.kind === "request" && item.state === "pending") continue;
    if (
      item.kind === "user" ||
      item.kind === "session" ||
      item.kind === "handover"
    ) {
      // A steer ends the segment it joined; the turn goes on in a new one.
      const steered = item.kind === "user" && item.steer ? open : undefined;
      if (steered) steered.until = item.at;
      parts.push({ kind: "item", item });
      open = undefined;
      if (steered) {
        const turnId = steered.turnId ?? item.turn_id ?? undefined;
        open = {
          steer: true,
          started: item.at,
          members: [],
          ...(turnId && { turnId }),
        };
        parts.push(open);
        if (turnId) segmentsByTurn.set(turnId, open);
      }
      continue;
    }
    const turnId = item.turn_id ?? undefined;
    // A broker completion can arrive after another Turn starts. The saved
    // receipt still belongs to the Turn that made the call.
    const callingSegment = turnId ? segmentsByTurn.get(turnId) : undefined;
    if (callingSegment && callingSegment !== open && savedConnectorStep(item)) {
      callingSegment.members.push(item);
      continue;
    }
    if (open && turnId && open.turnId && open.turnId !== turnId)
      open = undefined;
    if (!open) {
      open = { steer: false, members: [], ...(turnId && { turnId }) };
      parts.push(open);
    }
    if (turnId) {
      open.turnId ??= turnId;
      segmentsByTurn.set(turnId, open);
    }
    open.members.push(item);
  }
  const last = lastOf(parts, (part) => !("kind" in part));
  const unconfirmedStop =
    chat.problem?.kind === "stop_unconfirmed" && !chat.problem.past;
  const live =
    (chat.activity === "working" || chat.activity === "waiting") &&
    chat.turn_running !== false;
  // Steers split the display, while attempts and results belong to the Turn.
  const histories = new Map<string, TranscriptItem[]>();
  for (const part of parts) {
    if ("kind" in part || !part.turnId || !(part.until || part.steer)) continue;
    const history = histories.get(part.turnId) ?? [];
    for (const item of part.members) history.push(item);
    histories.set(part.turnId, history);
  }
  const sharedRetries = new Map<TranscriptItem[], ReadonlyMap<string, Retry>>();
  let limited = false;
  const built = parts.flatMap((part): TranscriptPart[] => {
    if ("kind" in part) return [part];
    const afterLimit = limited;
    if (part.members.length > 0)
      limited = part.members.some(
        (each) => each.kind === "marker" && each.usage_limit,
      );
    const first = part.members[0];
    const timing = part.turnId ? timings.get(part.turnId) : undefined;
    if (first === undefined) {
      // Started, and nothing of its work has come yet: only the line that says why.
      const origin = timing?.origin;
      return origin
        ? [
            {
              kind: "started",
              key: `started:${timing.id}`,
              by: origin.by,
              subAgent: origin.sub_agent ?? undefined,
              harness: timing.harness,
              afterLimit,
            },
          ]
        : [];
    }
    const active = timing ? timing.outcome === "active" : part === last && live;
    // A segment a steer ended folds while its turn goes on.
    const ongoing = active && !part.until;
    const unconfirmed = ongoing && unconfirmedStop;
    const history = part.turnId ? histories.get(part.turnId) : undefined;
    // An unchanged segment keeps its Turn object, so its view is not drawn again.
    const seenThrough = part.members.some(
      (item) => item.id === chat.read_through,
    )
      ? (chat.read_through ?? undefined)
      : undefined;
    const inputs: TurnInputs = {
      members: part.members,
      history,
      timing,
      active,
      unconfirmedStop,
      steer: part.steer,
      started: part.started,
      until: part.until,
      // Only an unconfirmed stop is measured against now.
      now: unconfirmed ? now : undefined,
      agent,
      launched,
      seenThrough,
    };
    // A turn the person did not start has a line where the message would be.
    const origin = !part.steer ? timing?.origin : undefined;
    const startedBy: TranscriptPart[] = origin
      ? [
          {
            kind: "started",
            key: `started:${timing?.id ?? first.id}`,
            by: origin.by,
            subAgent: origin.sub_agent ?? undefined,
            harness: timing?.harness,
            afterLimit,
          },
        ]
      : [];
    const cached = builtTurns.get(first);
    if (cached && sameInputs(cached.inputs, inputs))
      return [...startedBy, { kind: "turn", turn: cached.turn }];
    let retries = history ? sharedRetries.get(history) : undefined;
    if (history && !retries) {
      retries = stepRetries(history);
      sharedRetries.set(history, retries);
    }
    const running = !active
      ? "not_finished"
      : unconfirmedStop
        ? "unknown"
        : "running";
    const { rows, steps, net } = rowsOf(
      part.members,
      running,
      launched,
      retries,
      seenThrough,
    );
    const marker = lastOf(
      part.members,
      (item): item is ItemOf<"marker"> =>
        item.kind === "marker" &&
        item.reason !== "note" &&
        item.reason !== "warning",
    );
    const plan = lastOf(
      part.members,
      (item): item is ItemOf<"plan"> => item.kind === "plan",
    );
    const files = lastOf(
      part.members,
      (item): item is ItemOf<"files"> =>
        item.kind === "files" && item.state === "ended",
    );
    const checkReport =
      !part.until && (!ongoing || unconfirmed)
        ? turnChecks(
            history
              ? history.flatMap((item) =>
                  item.kind === "steps" ? projectedSteps(item, running) : [],
                )
              : steps,
            history
              ? history.flatMap((item) =>
                  item.kind === "files" && item.state === "ended"
                    ? item.files
                    : [],
                )
              : (files?.files ?? []),
          )
        : undefined;
    const screenshotHistory = history ?? part.members;
    const screenshotStep =
      !part.until && (!ongoing || unconfirmed)
        ? screenshotHistory.find(
            (item) =>
              item.kind === "steps" &&
              item.steps.some((step) =>
                step.pictures?.some((picture) => picture.kind === "screenshot"),
              ),
          )
        : undefined;
    const commandEdits = steps.some(
      (step) =>
        Boolean(step.command) &&
        (step.kind === "edit" ||
          step.kind === "create" ||
          step.kind === "delete"),
    );
    // A broker result may finish after the harness has sent its final response.
    // That result still goes in the Steps and receipt for the same reply.
    const lastWork = lastOf(
      rows,
      (row) =>
        row.kind === "response" ||
        (row.kind === "step" && !row.step.ticketd?.[0]?.receipt),
    );
    const final =
      !ongoing && lastWork?.kind === "response" ? lastWork.item : undefined;
    // Every other response is a progress note.
    const turnRows = rows.flatMap((row): TurnRow[] =>
      row.kind !== "response"
        ? [row]
        : row.item === final
          ? []
          : [{ ...row, kind: "progress" }],
    );
    const started = time(part.steer ? part.started : timing?.started_at);
    const ended = unconfirmed
      ? now
      : time(part.until ?? timing?.ended_at ?? undefined);
    const outcome = part.until ? "completed" : (timing?.outcome ?? "completed");
    const words = unconfirmed
      ? TURN_WORDS.unconfirmed
      : outcome === "failed"
        ? TURN_WORDS.failed
        : outcome === "lost" && agent
          ? agent.lost
          : outcome === "stopped" || outcome === "quit" || outcome === "lost"
            ? TURN_WORDS.stopped
            : outcome === "completed" && agent && "ended" in agent
              ? agent.ended
              : part.steer
                ? TURN_WORDS.continued
                : TURN_WORDS.worked;
    const counts = PROBLEM_COUNTS.flatMap(([state, word]) => {
      // A count already said by the row's own outcome is not said again.
      if (state === "failed" && words === TURN_WORDS.failed) return [];
      if (state === "unknown" && unconfirmed) return [];
      const n = steps.filter(
        (step) =>
          step.state === state && !step.retry && !connectorProblem(step),
      ).length;
      return n ? [`${n} ${word}`] : [];
    });
    counts.push(...connectorProblemCounts(steps), ...retryWords(steps));
    const summaryCounts = counts.filter((text) => !text.endsWith(" failed"));
    const timed =
      started !== undefined && ended !== undefined && ended >= started;
    // Time the turn waited on the person is not time it worked.
    const waited = timed ? waitedIn(part.members, started, ended) : 0;
    const span = timed
      ? `${words[0]} ${duration(Math.max(0, ended - started - waited))}`
      : words[1];
    const waitWords =
      waited > WAIT_SAID_FROM ? [`waited ${duration(waited)}`] : [];
    const startedAt = part.steer ? part.started : timing?.started_at;
    const endedAt = part.until ?? timing?.ended_at;
    const turn: Turn = {
      key: first.id,
      ...(timing?.harness && { harness: timing.harness }),
      ...(startedAt && time(startedAt) !== undefined && { started: startedAt }),
      ...(!unconfirmed &&
        endedAt &&
        time(endedAt) !== undefined && { ended: endedAt }),
      live: ongoing && !unconfirmed,
      unconfirmed,
      label: [span, ...waitWords, ...counts].join(" · "),
      summaryLabel: [span, ...waitWords, ...summaryCounts].join(" · "),
      summarySpan: span,
      rows: turnRows,
      changes:
        net ??
        turnRows.flatMap((row) => (row.kind === "record" ? [row.change] : [])),
      blocks: stretchesOf(turnRows, ongoing && !unconfirmed),
      ...(part.turnId && {
        saves: {
          turnId: part.turnId,
          ...(part.steer && part.started && { after: part.started }),
          ...(part.until && { until: part.until }),
        },
      }),
      ...(final && { final }),
      ...(marker && { marker }),
      ...(plan && planUnfinished(plan) && { plan }),
      ...(files && { files, commandEdits }),
      ...(checkReport && { checks: checkReport }),
      ...(screenshotStep && {
        screenshots: { stepId: screenshotStep.id, history: screenshotHistory },
      }),
      ids: part.members.map((item) => item.id),
    };
    builtTurns.set(first, { inputs, turn });
    return [...startedBy, { kind: "turn", turn }];
  });
  if (!agent) sayHowItEnded(built, chat);
  const lastTurnPartIndex = built.length - 1;
  const lastPart = built[lastTurnPartIndex];
  if (
    lastPart?.kind === "turn" &&
    lastPart.turn.live &&
    !lastPart.turn.unconfirmed &&
    !lastPart.turn.marker &&
    lastPart.turn.final === undefined
  ) {
    const lastRowIndex = lastPart.turn.rows.length - 1;
    const lastRow = lastPart.turn.rows[lastRowIndex];
    const lastBlockIndex = lastPart.turn.blocks.length - 1;
    const lastBlock = lastPart.turn.blocks[lastBlockIndex];
    if (lastRow?.kind === "progress" && lastBlock === lastRow) {
      const streamingIndex = items.lastIndexOf(lastRow.item);
      if (streamingIndex >= 0) {
        const root =
          delta && delta.index === streamingIndex ? delta.root : items;
        const nextEntry: StreamingTurnsCache = {
          root,
          items,
          streamingIndex,
          lastTurnPartIndex,
          lastRowIndex,
          lastBlockIndex,
          activity: chat.activity,
          problem: chat.problem,
          turn_running: chat.turn_running,
          background_tasks: chat.background_tasks,
          has_composer: hasComposer,
          agent,
          readThrough: chat.read_through,
          parts: built,
        };
        const existingIndex = streamingTurnsCache.findIndex(
          (entry) => entry.root === root && entry.agent === agent,
        );
        if (existingIndex >= 0) {
          streamingTurnsCache[existingIndex] = nextEntry;
        } else {
          if (streamingTurnsCache.length >= STREAMING_CACHE_MAX) {
            streamingTurnsCache.shift();
          }
          streamingTurnsCache.push(nextEntry);
        }
      }
    }
  }
  return built;
}

/** What the Chat knows about how its last turn ended, beyond the marker's reason. */
export type TurnMarker = ItemOf<"marker"> & {
  ending?: "usage_limit" | "go_on";
};

/** The same ended Turn is re-worded to the same Turn. */
const reworded = new WeakMap<Turn, Turn>();

/**
 * Only the last ending can say more: a usage limit is a stop, not a failure, and
 * a quit says what to do next while the Chat takes messages.
 */
function sayHowItEnded(
  parts: TranscriptPart[],
  chat: Pick<ChatState, "activity" | "problem"> &
    Partial<Pick<ChatState, "has_composer">>,
) {
  let at = parts.length - 1;
  while (at >= 0 && parts[at]?.kind !== "turn") at -= 1;
  const last = parts[at];
  if (last?.kind !== "turn") return;
  const { marker } = last.turn;
  const limit =
    marker?.reason === "failed" &&
    chat.problem?.kind === "usage_limit" &&
    (!marker.message ||
      marker.message === chat.problem.message ||
      marker.usage_limit);
  const goOn =
    marker?.reason === "quit" &&
    chat.has_composer !== false &&
    chat.activity !== "working" &&
    chat.activity !== "waiting";
  if (!marker || !(limit || goOn)) return;
  let turn = reworded.get(last.turn);
  if (!turn) {
    const ending = limit ? "usage_limit" : "go_on";
    turn = {
      ...last.turn,
      ...(limit && {
        label: last.turn.label.replace(/^Failed/, "Stopped"),
        ...(last.turn.summaryLabel !== undefined && {
          summaryLabel: last.turn.summaryLabel.replace(/^Failed/, "Stopped"),
        }),
        ...(last.turn.summarySpan !== undefined && {
          summarySpan: last.turn.summarySpan.replace(/^Failed/, "Stopped"),
        }),
      }),
      marker: { ...marker, ending } as TurnMarker,
    };
    reworded.set(last.turn, turn);
  }
  parts[at] = { kind: "turn", turn };
}

/** What a segment's Turn is built from; the same inputs build the same Turn. */
type TurnInputs = {
  members: TranscriptItem[];
  history: TranscriptItem[] | undefined;
  timing: ItemOf<"turn"> | undefined;
  active: boolean;
  unconfirmedStop: boolean;
  steer: boolean;
  started: string | undefined;
  until: string | undefined;
  now: number | undefined;
  agent: SubAgentWords | undefined;
  launched: ReadonlySet<string>;
  seenThrough: string | undefined;
};

const sameInputs = (a: TurnInputs, b: TurnInputs) =>
  a.timing === b.timing &&
  a.active === b.active &&
  a.unconfirmedStop === b.unconfirmedStop &&
  a.steer === b.steer &&
  a.started === b.started &&
  a.until === b.until &&
  a.now === b.now &&
  a.agent === b.agent &&
  a.seenThrough === b.seenThrough &&
  a.launched.size === b.launched.size &&
  [...a.launched].every((id) => b.launched.has(id)) &&
  a.history?.length === b.history?.length &&
  (a.history?.every((item, index) => item === b.history?.[index]) ?? true) &&
  a.members.length === b.members.length &&
  a.members.every((item, index) => item === b.members[index]);

/** The last Turn built for each segment, keyed by its first item, which keeps its identity. */
const builtTurns = new WeakMap<
  TranscriptItem,
  { inputs: TurnInputs; turn: Turn }
>();

/**
 * The one polite status: a turn starting, waiting and ending, never each step.
 * Requests and stopping are said before it.
 */
export function turnStatus(
  chat: Pick<ChatState, "activity" | "problem"> &
    Partial<Pick<ChatState, "turn_running" | "sub_agents">>,
  items: TranscriptItem[],
  parts?: readonly TranscriptPart[],
) {
  // Work goes on after the reply: said once, never each sub-agent's start or end.
  if (isLive(chat) && chat.turn_running === false && chat.sub_agents) {
    const n = runningAgents({ sub_agents: chat.sub_agents });
    if (n > 0) return `${n} ${n === 1 ? "sub-agent" : "sub-agents"} working`;
  }
  if (chat.activity === "working") return "Working";
  if (chat.activity === "waiting") return "Waiting for you";
  const last = lastOf(
    parts ?? turns(items, chat),
    (part) => part.kind === "turn",
  );
  return last?.kind === "turn" ? last.turn.label : "";
}

export function transcriptReadIndex(
  items: readonly TranscriptItem[],
  seen: string | null | undefined,
) {
  // The host keeps a Turn's timing item by its Turn ID.
  return seen == null
    ? -1
    : items.findIndex((item) => item.id === seen || item.id === `turn:${seen}`);
}

/**
 * The first item that arrived after `seen`, the last one the reader had in view:
 * where the New marker goes. Your own messages never count, and neither do items
 * with no row of their own. Nothing is new without a seen position.
 */
export function firstNew(items: TranscriptItem[], seen: string | undefined) {
  const from = transcriptReadIndex(items, seen);
  if (from < 0) return undefined;
  return items.slice(from + 1).find(isTranscriptNews)?.id;
}

function isTranscriptNews(item: TranscriptItem) {
  switch (item.kind) {
    case "user":
    case "turn":
      return false;
    case "response":
      return Boolean(item.text.trim());
    case "request":
      return item.state !== "pending" && !item.folded;
    case "files":
      return item.state === "ended" && item.files.length > 0;
    case "records":
      return item.changes.length > 0;
    case "steps":
      return item.steps.some(
        (step) =>
          !isContextInjectionStep(step) &&
          !(step.awaiting && step.state === "running"),
      );
    case "reasoning":
      return reasoningShown(item);
    case "plan":
      return planFinished(item) || planUnfinished(item);
    default:
      return true;
  }
}

/**
 * Where the New marker goes in a Chat the host says is unseen (#365: its last
 * ended turn came after the person last saw it) when this session has no seen
 * position of its own: the first item of that turn.
 */
export function unseenFrom(items: TranscriptItem[]) {
  const ended = lastOf(
    items,
    (item): item is ItemOf<"turn"> =>
      item.kind === "turn" && item.outcome !== "active",
  );
  if (!ended) return undefined;
  return items.find(
    (item) => item.turn_id === ended.turn_id && isTranscriptNews(item),
  )?.id;
}

function changedPaths(item: TranscriptItem): string[] {
  if (item.kind === "files" && item.state === "ended")
    return item.files.filter((file) => file.confirmed).map((file) => file.path);
  if (item.kind !== "steps") return [];
  return item.steps.flatMap((step) =>
    (step.kind === "edit" ||
      step.kind === "create" ||
      step.kind === "delete") &&
    (step.state === undefined || step.state === "done")
      ? (step.targets ?? []).map((target) => target.text)
      : [],
  );
}

export function transcriptArrival(
  items: TranscriptItem[],
  chat: Pick<ChatState, "read_through" | "unseen">,
) {
  const seen = transcriptReadIndex(items, chat.read_through);
  const from =
    seen < 0
      ? chat.read_through == null && chat.unseen
        ? unseenFrom(items)
        : undefined
      : firstNew(items, chat.read_through ?? undefined);
  if (from === undefined) return undefined;
  const fromIndex = items.findIndex((item) => item.id === from);
  const unread = items.slice(fromIndex).filter(isTranscriptNews);
  const seenTurn = items[seen]?.turn_id;
  const pictures = new Set<string>();
  const files = new Set<string>();
  // An ended report can repeat edits already shown in this Turn.
  const earlierChanges = new Map<string, Set<string>>();
  for (const item of items.slice(0, fromIndex)) {
    if (!item.turn_id) continue;
    const paths = changedPaths(item);
    if (!paths.length) continue;
    const known = earlierChanges.get(item.turn_id) ?? new Set<string>();
    for (const path of paths) known.add(path);
    earlierChanges.set(item.turn_id, known);
  }
  let messages = 0;
  for (const item of unread) {
    if (item.kind === "response") messages += 1;
    if (item.kind === "steps")
      for (const step of item.steps)
        for (const picture of step.pictures ?? []) pictures.add(picture.id);
    const known =
      item.kind === "files" ? earlierChanges.get(item.turn_id) : undefined;
    for (const path of changedPaths(item))
      if (!known?.has(path)) files.add(path);
  }
  return {
    from,
    since: lastOf(
      items.slice(0, seen + 1),
      (item) => time(item.at) !== undefined,
    )?.at,
    seen: items[seen]?.id,
    finished:
      seenTurn != null &&
      items.some(
        (item) =>
          item.kind === "turn" &&
          item.turn_id === seenTurn &&
          item.ended_at != null,
      ),
    ids: new Set(unread.map((item) => item.id)),
    counts: [
      messages && count(messages, "message"),
      pictures.size && count(pictures.size, "image"),
      files.size && count(files.size, "changed file"),
    ]
      .filter(Boolean)
      .join(" · "),
  };
}

/** " (in Trash)", " (deleted)": said after a record that is no longer there to open. */
export const goneWords = (gone: Gone | null | undefined) =>
  gone === "trashed" ? " (in Trash)" : gone === "deleted" ? " (deleted)" : "";

/** "Added 3 notes beside yours", in the parts a row links. */
export function noteWords(
  change: Extract<RecordChange, { kind: "notes_added" | "notes_rewritten" }>,
) {
  const added = change.kind === "notes_added";
  const ids = added ? change.note_ids : change.notes.map((note) => note.id);
  return {
    ids,
    verb: added ? "Added" : "Rewrote",
    count: ids.length === 1 ? "1 note" : `${ids.length} notes`,
    tail: added && change.beside ? " beside yours" : "",
  };
}

/** What the agent did to a record, as the list row says it. */
export function changeLine(change: RecordChange) {
  if (change.kind === "notes_added" || change.kind === "notes_rewritten") {
    const { verb, count, tail } = noteWords(change);
    return `${verb} ${count}${tail}`;
  }
  if (change.kind === "status")
    return `Moved ${change.reference} to ${change.to_project_status?.name ?? change.to}`;
  if (change.kind === "update")
    return `Posted an update on ${change.reference}`;
  return `Created the Document "${change.title}"`;
}

/** The host says the problem keeps the Chat from taking a new message. */
export const blocksSend = (problem: Problem | null | undefined) =>
  Boolean(problem?.blocks_send);

/** A managed folder is named by an id; it reads as New Chat names it: the Scratch folder. */
export const folderLabel = (folder: ChatState["folder"]) =>
  folder.managed ? "Scratch folder" : folder.name;

/** The header's context button, read aloud: what the popover holds. */
export function contextLabel(chat: ChatState) {
  const { folder } = chat;
  const branch = folder.branch?.name
    ? folder.branch.kind === "detached"
      ? `detached at ${folder.branch.name}`
      : `branch ${folder.branch.name}`
    : null;
  const others = folder.shared_with.length;
  return [
    `Folder ${folderLabel(folder)}`,
    folder.missing && "missing",
    branch,
    folder.project && `Project ${folder.project.title}`,
    others > 0 && `used by ${others} other ${others === 1 ? "Chat" : "Chats"}`,
  ]
    .filter(Boolean)
    .join(", ");
}

export { needsYou };

/** The row's one emphasis (title weight 500): it waits, or holds something unseen. */
export const emphasised = (status: ChatStatus) =>
  needsYou(status) || status.unseen;

/** The Chat has work going on, so Stop is offered. */
export function isLive(chat: Pick<ChatState, "activity">) {
  return chat.activity === "working" || chat.activity === "waiting";
}

/**
 * A main-agent turn runs. False while only sub-agents run after the reply: the
 * message box then starts a turn instead of steering, and nothing "works" in
 * the transcript, where the strip is the live signal.
 */
export function turnRuns(chat: Pick<ChatState, "activity" | "turn_running">) {
  return isLive(chat) && chat.turn_running !== false;
}

/** How many sub-agents run now, nested ones too. */
export const runningAgents = (chat: Pick<ChatState, "sub_agents">) =>
  chat.sub_agents.filter((agent) => agent.status === "running").length;

/**
 * What Stop in the composer says it stops: "Stop 2 sub-agents" while only they
 * run, "Stop the turn and 2 sub-agents" while both do, else "Stop". Running
 * background tasks join the list; where the harness cannot stop one alone
 * (Antigravity) a Stop with no turn running says it ends the harness too.
 */
export function stopWords(
  chat: Pick<ChatState, "activity" | "turn_running" | "sub_agents"> &
    Partial<Pick<ChatState, "background_tasks">> & {
      harness?: Pick<ChatState["harness"], "name">;
    },
) {
  const agents = runningAgents(chat);
  const tasks = (chat.background_tasks ?? []).filter(
    (task) => task.state === "running",
  );
  if (agents === 0 && tasks.length === 0) return "Stop";
  const list = [
    ...(agents > 0
      ? [`${agents} ${agents === 1 ? "sub-agent" : "sub-agents"}`]
      : []),
    ...(tasks.length > 0
      ? [`${tasks.length} background ${tasks.length === 1 ? "task" : "tasks"}`]
      : []),
  ].join(" and ");
  if (turnRuns(chat)) return `Stop the turn and ${list}`;
  return tasks.length > 0 &&
    !tasks.some((task) => task.stoppable) &&
    chat.harness
    ? `Stop ${chat.harness.name} and its ${list}`
    : `Stop ${list}`;
}

/**
 * The Chat as the view shows it: a message saved and not yet taken by an idle
 * Chat means its turn is starting, so the composer and the working line go to
 * "Starting" at once on Send instead of after the host's next report (LIVE-6).
 */
export function asStarting(
  chat: ChatState,
  items: readonly TranscriptItem[],
): ChatState {
  if (turnRuns(chat) || chat.problem || !chat.has_composer) return chat;
  const sending = items.some(
    (item) => item.kind === "user" && item.delivery === "sending",
  );
  return sending
    ? {
        ...chat,
        activity: "working",
        turn_running: null,
        opening: chat.opening ?? "start",
      }
    : chat;
}

/**
 * The Chat both Main Chat composers decide from: the reported Chat with a
 * sending message of the Main Chat counted as a starting Turn. A sub-agent's
 * message never does. One helper so the inline and maximized composers agree.
 */
export function effectiveChat(
  chat: ChatState,
  items: TranscriptItem[],
): ChatState {
  return asStarting(chat, mainItems(items));
}

/**
 * New Chat uses `start`. In a conversation the turn determines the primary
 * action: `send` when idle or answering a question, `queue` during a turn.
 * Steering is an explicit action, available when `steers` is true.
 */
export type ComposerControls = {
  send: "start" | "send" | "queue";
  /** Optional explicit button label override (e.g. "Send in new Chat"). */
  label?: string;
  /** Enter, or a click, does what the word says. */
  enabled: boolean;
  /** The message can queue. Only while a turn runs. */
  queues?: boolean;
  /**
   * The harness can steer what is typed: Cmd/Ctrl+Enter and the caret's Steer
   * now reach the running turn. Absent when the turn cannot be steered.
   */
  steers?: boolean;
  /** What steering does, or why the message waits: the button's tooltip. */
  effect?: string;
};

export function canSteer(chat: Pick<ChatState, "steering">, hasImages = false) {
  return (
    chat.steering.available && !(hasImages && chat.steering.images_refused)
  );
}

/** Whether one queued message can be sent now: a running turn has to take a steer. */
export function canSendQueued(
  chat: Pick<ChatState, "activity" | "steering">,
  queued: ChatState["queue"][number],
) {
  return (
    !queued.editing &&
    (!isLive(chat) ||
      canSteer(
        chat,
        queued.attachments?.some((file) =>
          file.media_type.startsWith("image/"),
        ),
      ))
  );
}

/**
 * The first queued message that Steer can send into the running turn. A
 * command starts a turn of its own and the host refuses to steer it, so it is
 * passed over rather than chosen again on every press.
 */
export function steerableQueued(chat: ChatState) {
  return chat.queue.find(
    (queued) =>
      !queued.editing &&
      !queued.text.trimStart().startsWith("/") &&
      canSteer(
        chat,
        queued.attachments?.some((file) =>
          file.media_type.startsWith("image/"),
        ),
      ),
  );
}

/**
 * The send button for the turn's state and what is typed. `answering` is set
 * while the message box answers an open question.
 */
export function composerControls(
  chat: ChatState,
  text: string,
  answering = false,
  hasAttachments = false,
  hasImages = false,
): ComposerControls {
  const typed = text.trim() !== "" || hasAttachments;
  const blocked = blocksSend(chat.problem);
  if (!turnRuns(chat)) return { send: "send", enabled: typed && !blocked };
  if (answering) return { send: "send", enabled: typed && !chat.stopping };
  // Stopping: Send waits for the turn to end; queueing stays possible.
  if (chat.stopping) return { send: "send", enabled: false, queues: typed };
  if (!canSteer(chat, hasImages))
    return {
      send: "queue",
      enabled: typed,
      queues: typed,
      effect:
        changeHeld(chat.settings?.permission) ||
        changePending(chat.settings?.permission)
          ? "Your message will use the new permissions when the next turn starts."
          : chat.steering.available
            ? "The running turn can't take these images, so this waits for the turn to end."
            : `${chat.harness.name} can't steer, so this waits for the turn to end.`,
    };
  return {
    send: "queue",
    enabled: typed,
    queues: typed,
    steers: !blocked,
    ...(chat.steering.effect && { effect: chat.steering.effect }),
  };
}

/** A request item whose `state` is `pending`: it waits in the activity dock. */
export type PendingRequest = Extract<TranscriptItem, { kind: "request" }>;

export type IndexedOption = {
  option: PendingRequest["options"][number];
  index: number;
};

export function isDenyOption(option: IndexedOption["option"]): boolean {
  return (
    option.approval_scope === "deny_once" ||
    option.approval_scope === "deny_always"
  );
}

/** An unambiguous one-time action and any additional grants, keeping provider shortcuts. */
export function splitApprovalOptions(options: IndexedOption[]) {
  const onceChoices = options.filter(
    ({ option }) => option.approval_scope === "allow_once",
  );
  const denyChoices = options.filter(({ option }) => isDenyOption(option));
  const [once] = onceChoices;
  const [deny] = denyChoices;
  if (
    !once ||
    onceChoices.length > 1 ||
    denyChoices.length > 1 ||
    deny?.option.approval_scope === "deny_always" ||
    (deny && deny.index > 0 && deny.index < options.length - 1) ||
    options.some(
      ({ option }) =>
        !option.approval_scope || option.warning || option.description,
    )
  ) {
    return null;
  }
  return {
    once,
    deny,
    more: options.filter((item) => item !== once && item !== deny),
  };
}

/**
 * An approval a few buttons can answer. A question, a ticketd change, a sub-agent's
 * request and choices that carry a note or a warning need the Chat's own view of them.
 */
export function isPlainApproval(request: PendingRequest) {
  return (
    request.request === "approval" &&
    !request.ticketd?.length &&
    !request.connector_approval &&
    !request.owner &&
    request.options.length <= 3 &&
    splitApprovalOptions(
      request.options.map((option, index) => ({ option, index })),
    ) !== null
  );
}

/** A named request takes the tray's first spot while it is still pending. */
export function prioritizeRequest(requests: PendingRequest[], id?: string) {
  if (!id || requests[0]?.id === id) return requests;
  const selected = requests.find((request) => request.id === id);
  return selected
    ? [selected, ...requests.filter((request) => request.id !== id)]
    : requests;
}

/** What a waiting sub-agent's row says it waits for. */
export const REQUEST_WAIT = {
  approval: "Approval needed",
  question: "Needs reply",
} as const;

/** The card the person paged to, and the notification target already shown. */
export type RequestSelection = {
  selectedId: string | null;
  targetKey: string | null;
};

export const requestTargetKey = (
  target: { id: string; n?: number | undefined } | null,
) => (target ? `${target.id}:${target.n ?? ""}` : null);

/** The request whose card shows: a new target, else the one paged to, else the first. */
export function shownRequestIndex(
  requests: readonly PendingRequest[],
  selection: RequestSelection,
  target: { id: string; n?: number | undefined } | null,
) {
  const fresh =
    target &&
    selection.targetKey !== requestTargetKey(target) &&
    requests.some((request) => request.id === target.id);
  const id = fresh ? target.id : selection.selectedId;
  return Math.max(
    0,
    requests.findIndex((request) => request.id === id),
  );
}

/**
 * What a pending request is called: the host's title with what would run, or
 * the question itself. It names the request group and is what arrives in the
 * live announcement.
 */
export function requestLabel(
  request: PendingRequest,
  name?: RecordName,
  /** The sub-agent that asks: an approval's title begins with its name. */
  asker?: string,
) {
  // Several parts carry their own words; the subject only runs them together.
  if (request.request === "question")
    return (!request.parts && request.subject) || request.title;
  const heading = approvalTitleParts(request.title, asker)
    .filter(Boolean)
    .join(" ");
  if (request.ticketd?.length)
    return `${heading} ${partsText(ticketdParts(request.ticketd, 2, name, true))}`;
  return request.subject ? `${heading} ${request.subject}` : heading;
}

/** Keep the agent name and request separate so the name can remain a link. */
export function approvalTitleParts(
  title: string,
  asker?: string,
): [asker: string | undefined, title: string | undefined] {
  if (!asker) return [undefined, title];
  if (title.trim() === asker.trim()) return [title.trim(), undefined];
  return [cutTitle(asker), title];
}

/** A sub-agent's title as a request names it: cut at about 40 characters. */
export function cutTitle(title: string, limit = 40) {
  return title.length > limit
    ? `${title.slice(0, limit - 1).trimEnd()}…`
    : title;
}

/** The sub-agent a pending request is for, when it has one the Chat knows. */
export function askerOf(
  request: PendingRequest,
  agents: readonly SubAgent[],
): SubAgent | undefined {
  return request.owner
    ? agents.find((agent) => agent.id === request.owner)
    : undefined;
}

/** The owner can be known before the sub-agent's named record is saved. */
export function requestAskerTitle(
  request: PendingRequest,
  agents: readonly SubAgent[],
): string | undefined {
  return request.owner
    ? (askerOf(request, agents)?.title ?? "Sub-agent")
    : undefined;
}

/** What the message box says it will do with what is typed. */
export function composerPlaceholder(
  chat: ChatState,
  answering: boolean,
  afterDeny = false,
  hasImages = false,
  /** Who will read it: a saved Agent's name in its Chat, else the harness. */
  harness = chat.harness.name,
) {
  if (!turnRuns(chat) || chat.stopping) return `Message ${harness}`;
  if (answering) return "Answer, or pick above";
  if (afterDeny && canSteer(chat, hasImages))
    return `Tell ${harness} what to do instead`;
  return `Queue for ${harness}`;
}

export type NoticeAction =
  | "check"
  | "continue"
  | "copy-command"
  | "help"
  | "resend"
  | "discard"
  | "pick-folder"
  | "start-fresh"
  | "resume"
  | "stop";

export type Notice = {
  /**
   * `attention` when the problem needs the person (sign-in, an unconfirmed
   * delivery, a missing folder, a usage limit); `error` for a failure.
   */
  tone: "neutral" | "attention" | "error";
  title: string;
  /** Backticks mark a command or path to set in mono. */
  body: string;
  actions: NoticeAction[];
  /** The label of the `help` link. */
  help?: string;
};

/** A host message as a sentence; a bridge that never answered is "didn't start". */
function hostWords(message: string, harness: string) {
  if (/\bstopped during hello\b/i.test(message))
    return `${harness} didn't start.`;
  // Backticks stay: they mark a command or path to set in mono.
  const text = message.trim();
  if (!text) return "";
  const capital = text.charAt(0).toUpperCase() + text.slice(1);
  return /[.!?…]$/.test(capital) ? capital : `${capital}.`;
}

/**
 * The notice for a problem. The host titles it; the body says what to do.
 * Wording for the states the design drew is the design's; the rest (spec
 * table 21.6) say what was observed as plainly.
 */
export function problemNotice(problem: Problem, harness: string): Notice {
  // Host text is trimmed and ends with a period, so it never runs into the
  // next sentence; known host failures are said in plain words.
  const plain = problem.message ? hostWords(problem.message, harness) : "";
  const said = plain ? ` ${plain}` : "";
  const signIn = problem.command ? `\`${problem.command}\`` : harness;
  // A failure of the last turn can be sent past; only a probe that can tell
  // whether it still holds is worth offering.
  const past = Boolean(problem.past);
  switch (problem.kind) {
    case "not_signed_in":
      if (past)
        return {
          tone: "attention",
          title: problem.title,
          body: `The last turn stopped because ${harness} wasn't signed in. Run ${signIn} in a terminal and sign in, then check again or send your message. ticketd never asks for your password or keys.${said}`,
          actions: problem.command ? ["copy-command", "check"] : ["check"],
        };
      return {
        tone: "attention",
        title: problem.title,
        body: `Run ${signIn} in a terminal and sign in, then check again. ticketd never asks for your password or keys.${said}`,
        actions: problem.command ? ["copy-command", "check"] : ["check"],
      };
    case "not_subscription":
      return {
        tone: "attention",
        title: problem.title,
        body: `${plain || `${harness} is signed in with an API key or cloud provider.`} ticketd doesn't change how ${harness} signs in or bills. To use your subscription, run ${signIn} in a terminal, then check again.`,
        actions: problem.command ? ["copy-command", "check"] : ["check"],
      };
    case "sign_in_unknown":
      return {
        tone: "neutral",
        title: problem.title,
        body: `${plain || `${harness} says whether it is signed in when a Chat starts.`} If it isn't, run ${signIn} in a terminal. ticketd never asks for your password or keys.`,
        actions: problem.command ? ["copy-command", "check"] : ["check"],
      };
    case "not_installed":
      return {
        tone: "attention",
        title: problem.title,
        body: `ticketd couldn't find ${harness} on this computer. Install it, then ${problem.command ? `run ${signIn} in a terminal and sign in, then ` : ""}check again. What you typed is kept.`,
        actions: problem.command
          ? ["help", "copy-command", "check"]
          : ["help", "check"],
        help: "Install guide",
      };
    case "incompatible":
      return {
        tone: "attention",
        title: problem.title,
        body: `${plain || `ticketd needs a newer ${harness}.`} Update it, then check again. What you typed is kept.`,
        actions: ["help", "check"],
        help: "Update guide",
      };
    case "unavailable":
      return {
        tone: "attention",
        title: problem.title,
        body: `${plain || `ticketd's part for ${harness} is missing.`} What you typed is kept.`,
        actions: ["check"],
      };
    case "probe_failed":
      return {
        tone: "neutral",
        title: problem.title,
        body: plain ? `${plain} It may still work.` : "It may still work.",
        actions: ["check"],
      };
    case "usage_limit":
      // A limit ends by itself: nothing for the person to do, so no amber dot.
      return {
        tone: "neutral",
        title: problem.title,
        // The fact, then what is safe: two short sentences (CH-36).
        body: [
          plain,
          resetTime(problem.resets_at)
            ? `It resets ${resetTime(problem.resets_at)}.`
            : "It didn't say when it resets.",
          past
            ? "The last turn stopped there; your work so far is kept."
            : "Your work so far is kept.",
        ]
          .filter(Boolean)
          .join(" "),
        actions: ["check"],
      };
    case "sandbox_unavailable":
      return {
        tone: "error",
        title: problem.title,
        body: `${past ? "The last turn stopped here. " : ""}${plain || "Its sandbox failed to start on this computer."} ticketd won't lower its permissions to continue.`,
        actions: past ? ["help"] : ["help", "check"],
        help: "Sandbox help",
      };
    case "uncertain_delivery":
      return {
        tone: "attention",
        title: problem.title,
        // With a message, a resend the person asked for was not accepted.
        body: plain
          ? `${plain} ${harness} may still have received the first attempt and started work.`
          : `ticketd has no confirmation that ${harness} received it, so it may have started work. If you don't send it again, it stays here marked as not confirmed.`,
        actions: ["resend", "discard"],
      };
    case "folder_missing":
      return {
        tone: "attention",
        title: problem.title,
        body: `${problem.path ? `\`${problem.path}\`` : "The folder"} wasn't found. Nothing was re-run. Put it back and check again, or pick another folder to keep going here.`,
        actions: ["check", "pick-folder"],
      };
    case "history_lost":
      return {
        tone: "attention",
        title: problem.title,
        body:
          problem.history_recovery === "start_fresh"
            ? "You can still read it here. Start fresh to continue without importing earlier messages."
            : problem.history_recovery === "select_history"
              ? "You can still read it here. To keep going, resume in a fresh session and choose which history to give it."
              : "You can still read it here.",
        actions:
          problem.history_recovery === "start_fresh"
            ? ["start-fresh"]
            : problem.history_recovery === "select_history"
              ? ["resume"]
              : [],
      };
    case "session_in_use":
      if (past)
        return {
          tone: "attention",
          title: problem.title,
          body: `The last turn stopped because of that. Close it there before you send again.${said}`,
          actions: [],
        };
      return {
        tone: "attention",
        title: problem.title,
        body: `Close it there, then check again. Nothing was sent.${said}`,
        actions: ["check"],
      };
    case "stop_unconfirmed":
      // Nothing to decide, so no amber dot; Stop again shows while it can work.
      return {
        tone: "neutral",
        title: problem.title,
        body: `ticketd asked ${harness} to stop and got no answer. It may still be running and changing files. Nothing new is sent until it stops.`,
        actions: ["stop"],
      };
    case "failed":
      return {
        tone: "error",
        title: problem.title,
        body: `${plain || "It gave no reason."} What it finished before that is kept; the turn is not complete.`,
        actions: ["check"],
      };
  }
}

/** A short day such as "Nov 12", in the computer's own locale. */
const shortDay = (date: Date) =>
  date.toLocaleDateString(undefined, { month: "short", day: "numeric" });

/**
 * "on Nov 12 at 3:00 PM" ("at 15:00" on a 24-hour clock): local time in the
 * computer's own format, as every clock time in the app reads (CH-34), from
 * seconds since the epoch; "" when there is none.
 */
export function resetTime(seconds: number | null | undefined): string {
  if (seconds == null) return "";
  const at = new Date(seconds * 1000);
  if (Number.isNaN(at.getTime())) return "";
  return `on ${shortDay(at)} at ${formatTime(at)}`;
}

/** True when a usage limit carries a valid reset time that is still in the future. */
export function canScheduleContinue(
  problem: Problem | null | undefined,
  now = Date.now(),
): problem is Problem & { resets_at: number } {
  return (
    problem?.kind === "usage_limit" &&
    problem.resets_at != null &&
    Number.isFinite(problem.resets_at) &&
    problem.resets_at * 1000 > now
  );
}

/** "at 7:31 PM" for today, or "on Dec 26 at 7:31 PM" for another local calendar day. */
export function limitWhenLabel(seconds: number, now = Date.now()): string {
  const at = new Date(seconds * 1000);
  if (Number.isNaN(at.getTime())) return "";
  const clock = formatTime(at);
  return at.toDateString() === new Date(now).toDateString()
    ? `at ${clock}`
    : `on ${shortDay(at)} at ${clock}`;
}

export function continueButtonLabel(seconds: number, now = Date.now()): string {
  return `Continue ${limitWhenLabel(seconds, now)}`;
}

export function scheduledContinueText(
  continueAtIso: string,
  now = Date.now(),
): string {
  const ms = Date.parse(continueAtIso);
  if (Number.isNaN(ms))
    return "Continues when the usage limit resets. If ticketd is closed then, it continues when ticketd next starts.";
  return `Continues ${limitWhenLabel(ms / 1000, now)}. If ticketd is closed then, it continues when ticketd next starts.`;
}

/**
 * The previous local calendar day of `now`, as a date string. Not 24 hours back:
 * a day with a clock change is 23 or 25 hours long.
 */
function dayBefore(now: number): string {
  const day = new Date(now);
  day.setDate(day.getDate() - 1);
  return day.toDateString();
}

/** "now", "2m", "1h", "Yesterday", "Nov 8": the trailing time of a Chat row. */
export function chatTime(timestamp: string, now = Date.now()): string {
  const then = new Date(timestamp);
  if (Number.isNaN(then.getTime())) return "";
  const minutes = Math.max(0, Math.floor((now - then.getTime()) / 60_000));
  if (minutes < 1) return "now";
  if (minutes < 60) return `${minutes}m`;
  if (new Date(now).toDateString() === then.toDateString())
    return `${Math.floor(minutes / 60)}h`;
  if (dayBefore(now) === then.toDateString()) return "Yesterday";
  return shortDay(then);
}

/**
 * A turn's start on its work line: "14:03" today, "Yesterday 18:40", then the
 * day ("Nov 24"). The clock is in the computer's own format. "" for no time.
 */
export function turnClock(timestamp: string, now = Date.now()): string {
  const then = new Date(timestamp);
  if (Number.isNaN(then.getTime())) return "";
  const today = new Date(now).toDateString();
  if (then.toDateString() === today) return formatTime(then);
  if (dayBefore(now) === then.toDateString())
    return `Yesterday ${formatTime(then)}`;
  return shortDay(then);
}

/**
 * The tooltip of a turn's time: its exact start and end, "Started Nov 24, 2:03 PM ·
 * Ended 2:12 PM" (the day again only when it ended on another one, and the year
 * only when it is not this year).
 */
export function turnSpanText(started: string, ended?: string): string {
  const from = new Date(started);
  if (Number.isNaN(from.getTime())) return "";
  // Month, day and time; the year only when it is not this year.
  const thisYear = new Date().getFullYear();
  const full = (date: Date) =>
    `${date.toLocaleDateString(undefined, {
      month: "short",
      day: "numeric",
      ...(date.getFullYear() !== thisYear && { year: "numeric" }),
    })}, ${formatTime(date)}`;
  const to = ended ? new Date(ended) : undefined;
  if (!to || Number.isNaN(to.getTime())) return `Started ${full(from)}`;
  return `Started ${full(from)} · Ended ${
    to.toDateString() === from.toDateString() ? formatTime(to) : full(to)
  }`;
}

/** KiB or MiB to one decimal, as the truncation note states sizes. */
export function binarySize(bytes: number): string {
  const mib = bytes / 1_048_576;
  const text = (value: number) => String(Math.round(value * 10) / 10);
  return mib >= 1 ? `${text(mib)} MiB` : `${text(bytes / 1024)} KiB`;
}

/** "1 Chat", "2 Chats". */
export const chatCount = (n: number) => count(n, "Chat");

/** A harness's or the host's message as a sentence, so another can follow it (L16). */
export const sentence = (text: string) =>
  /[.!?]$/.test(text.trim()) ? text.trim() : `${text.trim()}.`;

export { stoppingText } from "@/features/chats/stopping-text";

const ESC = String.fromCharCode(27);
const BEL = String.fromCharCode(7);
/** Terminal colour, cursor and title codes, which a step's output box does not draw. */
const ANSI = new RegExp(
  `${ESC}\\[[0-9;?]*[ -/]*[@-~]|${ESC}\\][^${BEL}${ESC}]*(?:${BEL}|${ESC}\\\\)`,
  "g",
);

/** A step's output as plain text: ANSI colour is stripped. */
export const plainOutput = (output: string) => output.replace(ANSI, "");

/**
 * A Chats row's status. While a usage limit holds it says when it ends; a running
 * or stopping Chat adds the step it is on.
 */
export function rowStatus(
  chat: Pick<ChatSummary, "status" | "current_step" | "limit_resets_at">,
  now = Date.now(),
): ChatStatus {
  const { status, current_step: step, limit_resets_at: resets } = chat;
  if (
    resets != null &&
    resets * 1000 > now &&
    (status.rank === "failed" || status.rank === "idle")
  ) {
    const at = new Date(resets * 1000);
    const day =
      at.toDateString() === new Date(now).toDateString()
        ? ""
        : `${shortDay(at)}, `;
    return {
      ...status,
      word: `Limit until ${day}${formatTime(at)}`,
      detail: null,
    };
  }
  if (!step) return status;
  if (status.word === "Working" || status.word === "Stopping")
    return { ...status, detail: step };
  if (
    status.rank === "done" ||
    status.rank === "idle" ||
    status.rank === "monitoring"
  )
    return { ...status, detail: step };
  return status;
}

/** Where a linked ticket sits by its status; a status not named is not started. */
const LINK_STATUS_ORDER: Record<string, number> = {
  "In progress": 0,
  "In review": 1,
  Done: 3,
};
const LINK_KIND_ORDER = { ticket: 0, document: 1, plan: 2, project: 3 };

/**
 * Linked records as Details and the context panel list them: the Chat's first
 * ticket, the other tickets by status, then Documents, Plans and projects.
 */
export function orderedLinks(links: LinkedRecord[]): LinkedRecord[] {
  const first = links.find((record) => record.kind === "ticket");
  const rank = (record: LinkedRecord) =>
    record === first
      ? -1
      : record.kind === "ticket"
        ? (LINK_STATUS_ORDER[record.status] ?? 2)
        : 3 + LINK_KIND_ORDER[record.kind];
  return [...links].sort((a, b) => rank(a) - rank(b));
}

/** Six linked records show; a single extra one shows too, not a line about it. */
export const firstLinks = (links: LinkedRecord[], all: boolean) =>
  all || links.length <= 7 ? links : links.slice(0, 6);

/** The word naming a Chat's rank, for one-line summaries such as a ticket's Chats line. */
export { statusLabel } from "@/features/chats/status-label";

type MainItemsCache = {
  hasOwner: boolean;
  result: TranscriptItem[];
  sourceToFiltered: Map<number, number> | null;
};

const mainItemsCache = new WeakMap<TranscriptItem[], MainItemsCache>();

/** The main agent's own items: everything no sub-agent owns. */
export const mainItems = (items: TranscriptItem[]) => {
  const delta = textDeltaFrom.get(items);
  if (delta) {
    const cached = mainItemsCache.get(delta.root);
    if (cached) {
      if (!cached.hasOwner) return items;
      const item = items[delta.index];
      if (item?.owner) return cached.result;
      const filteredIndex = cached.sourceToFiltered?.get(delta.index);
      if (filteredIndex !== undefined && item) {
        const next = cached.result.slice();
        next[filteredIndex] = item;
        textDeltaFrom.set(next, { root: cached.result, index: filteredIndex });
        return next;
      }
    }
  }
  const existing = mainItemsCache.get(items);
  if (existing) return existing.result;
  let hasOwner = false;
  for (let i = 0; i < items.length; i++) {
    if (items[i]!.owner) {
      hasOwner = true;
      break;
    }
  }
  if (!hasOwner) {
    mainItemsCache.set(items, {
      hasOwner: false,
      result: items,
      sourceToFiltered: null,
    });
    return items;
  }
  const filtered: TranscriptItem[] = [];
  const sourceToFiltered = new Map<number, number>();
  for (let i = 0; i < items.length; i++) {
    const item = items[i]!;
    if (!item.owner) {
      sourceToFiltered.set(i, filtered.length);
      filtered.push(item);
    }
  }
  mainItemsCache.set(items, {
    hasOwner: true,
    result: filtered,
    sourceToFiltered,
  });
  return filtered;
};

/** How a sub-agent run reads aloud and in a row's suffix, by its status. */
const SUB_AGENT_STATE_WORDS = {
  running: "working",
  completed: "finished",
  failed: "failed",
  stopped: "stopped",
  lost: "contact lost",
} as const;

type RunLike = Pick<
  ItemOf<"sub_agent">,
  "status" | "run" | "started_at" | "ended_at"
>;

/** What a row's suffix says after the title, in order; outcome words weigh 500. */
export function subAgentSuffix(
  run: RunLike,
  record: Pick<SubAgent, "capabilities"> | undefined,
  now: number,
): { text: string; outcome?: boolean }[] {
  const parts: { text: string; outcome?: boolean }[] = [];
  if (run.run > 1) parts.push({ text: "Resumed" });
  const clock = subAgentClock(run, now);
  switch (run.status) {
    case "failed":
      parts.push({ text: "Failed", outcome: true });
      break;
    case "stopped":
      parts.push({ text: "Stopped", outcome: true });
      break;
    case "lost":
      parts.push({ text: "Contact lost", outcome: true });
      break;
    case "completed":
      if (record && !record.capabilities.end)
        parts.push({ text: "Ended with the turn" });
      else if (clock) parts.push({ text: clock });
      break;
    case "running":
      if (clock) parts.push({ text: clock });
      break;
  }
  return parts;
}

/** The run's clock: how long it has run, or how long it ran; nothing before a second. */
export function subAgentClock(run: RunLike, now: number) {
  const from = time(run.started_at);
  const to = run.status === "running" ? now : time(run.ended_at ?? undefined);
  return from !== undefined && to !== undefined && to - from >= 1000
    ? duration(to - from)
    : undefined;
}

/** "Sub-agent Find limiter bypasses, working, 2m 10s": a row's accessible name. */
export function subAgentLabel(
  title: string,
  run: RunLike,
  record: Pick<SubAgent, "capabilities"> | undefined,
  now: number,
) {
  const ended =
    run.status === "completed" && record && !record.capabilities.end;
  const word = ended
    ? "ended with the turn"
    : SUB_AGENT_STATE_WORDS[run.status];
  // An outcome word (failed, stopped, contact lost) says it all: no clock after it.
  const clock =
    run.status === "running" || run.status === "completed"
      ? subAgentClock(run, now)
      : undefined;
  return `Sub-agent ${title}, ${word}${clock && !ended ? `, ${clock}` : ""}`;
}

export type SubAgentSecondLine = {
  text: string | undefined;
  tone?: "error" | "attention";
};

/**
 * The single second line shown on a sub-agent's row: waiting state, current
 * step (or "Starting…"), first sentence of its last complete answer (or steps
 * and files fallback), failure reason in red (or "Failed"), or existing
 * stopped/contact-lost work totals.
 */
export function subAgentSecondLine(
  run: Pick<ItemOf<"sub_agent">, "status" | "run" | "detail">,
  record:
    | Pick<
        SubAgent,
        | "runs"
        | "steps_count"
        | "files_changed"
        | "current_step"
        | "result"
        | "detail"
      >
    | undefined,
  waiting: { needsApproval?: boolean; needsReply?: boolean },
): SubAgentSecondLine {
  const latest = record?.runs === run.run;
  if (latest && waiting.needsApproval)
    return { text: "Needs your approval", tone: "attention" };
  if (latest && waiting.needsReply)
    return { text: "Needs your answer", tone: "attention" };
  if (run.status === "running") {
    return { text: (latest && record?.current_step) || "Starting…" };
  }
  if (run.status === "failed") {
    const reason =
      run.detail?.trim() || (latest ? record?.detail?.trim() : undefined);
    return { text: reason || "Failed", tone: "error" };
  }
  const steps = record?.steps_count;
  const files = record?.files_changed ?? 0;
  const stepsAndFiles =
    record && latest && steps !== undefined
      ? [
          steps > 0 && plural(steps, "step"),
          files > 0 && `${plural(files, "file")} changed`,
          record.runs > 1 &&
            (steps > 0 || files > 0) &&
            `across ${plural(record.runs, "run")}`,
        ]
          .filter(Boolean)
          .join(" · ") || undefined
      : undefined;
  if (run.status === "completed") {
    const answer = latest && record?.result ? firstSentence(record.result) : "";
    if (answer) return { text: answer };
    if (record && latest && steps === undefined) return { text: "\u00a0" };
    return { text: stepsAndFiles };
  }
  if (record && latest && steps === undefined) return { text: "\u00a0" };
  return { text: stepsAndFiles };
}

/** What a marker says: why a turn stopped or failed, or a note from ticketd. */
export function markerText(
  item: TurnMarker,
  harness: string,
  detailShown: boolean,
) {
  const detail = item.message ? ` ${sentence(item.message)}` : "";
  if (item.ending === "usage_limit")
    return "Stopped at your usage limit. Edits already made are kept.";
  switch (item.reason) {
    case "stopped":
      return `You stopped this turn. Edits already made are kept.${detail}`;
    case "quit":
      return `Stopped when ticketd quit. Edits already made are kept.${detail}${item.ending === "go_on" ? " Send a message to go on." : ""}`;
    case "turned_off":
      return `Stopped when Chat was turned off. Edits already made are kept.${detail}`;
    case "restore":
      return `Stopped when a backup was restored. Edits already made are kept.${detail}`;
    case "taken_over":
      return `You took this run over. Edits already made are kept.${detail}`;
    case "time_limit":
      return `Stopped at the run's time limit. Edits already made are kept.${detail}`;
    case "run_ended":
      return `Stopped when its run step ended. Edits already made are kept.${detail}`;
    case "trashed":
      return `Stopped when the Chat was moved to the trash. Edits already made are kept.${detail}`;
    case "explicit_resume":
      return `Stopped when the Chat was resumed. Edits already made are kept.${detail}`;
    case "storage_failed":
      return `Stopped when Chat storage failed. Edits already made are kept.${detail}`;
    case "stop_unconfirmed":
      return `ticketd asked ${harness} to stop but it didn't confirm. It may still be running.${detail}`;
    case "failed": {
      const reason = detailShown ? "" : detail || ` ${harness} gave no reason.`;
      return `This turn failed.${reason} What it finished before that is kept.`;
    }
    case "sub_agents_stopped": {
      const n = item.count ?? 1;
      return `You stopped ${n} ${n === 1 ? "sub-agent" : "sub-agents"}.`;
    }
    case "note":
    case "warning":
      return item.message ?? "";
  }
}

/** Shared stop/failure wording for StopMarker & Find in Chat across main and sub-agent views. */
export function stopMarkerText(
  item: ItemOf<"marker">,
  harness: string,
  detailShown: boolean,
  inSubAgent = false,
): string {
  const words = markerText(item, harness, detailShown);
  if (!inSubAgent || item.reason === "sub_agents_stopped") return words;
  return words.replace("This turn failed.", "This sub-agent failed.");
}
