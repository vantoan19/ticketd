import { validateChatTitle } from "./chat-title";
import {
  ChatError,
  chatChangeSchema,
  chatGitCommitResultSchema,
  chatGitStatusSchema,
  chatSnapshotSchema,
  chatStateSchema,
  chatSummarySchema,
  harnessOptionsSchema,
  harnessSnapshotSchema,
  type BackgroundTask,
  type BackgroundTaskKind,
  rankSchema,
  type ChatChange,
  type ChatClient,
  type ChatGitCommitResult,
  type ChatGitStatus,
  type ChatOverview,
  type ChatState,
  type ChatStatus,
  type ChatSummary,
  type DocumentSelection,
  type FolderFile,
  type HarnessInfo,
  type HarnessOptions,
  type HarnessStatus,
  type SettingOption,
  type Stopping,
  type LinkRef,
  type QueueEditSave,
  type LinkedRecord,
  type Suggestion,
  type OpenRequest,
  type Problem,
  type ProblemKind,
  type ProjectFolder,
  type ProjectRef,
  type Retention,
  type SubAgentLinkedTicket,
  type TranscriptItem,
} from "@/features/chats/client";
import { changeHeld, changePending } from "@/features/chats/composer-settings";
import {
  heldError,
  mockHandovers,
} from "@/features/chats/handover/mock-handover";
import type { HandoverWait } from "@/features/chats/handover/state";
import {
  canSteer,
  changeLine,
  joinResponseText,
  stepWords,
} from "@/features/chats/model";
import {
  ticketAgentsSchema,
  type TicketAgent,
  type TicketAgentInput,
} from "@/features/chats/ticket-agents";
import { plainText } from "@/features/documents/graph-text";
import { count } from "@/features/chats/stretch";
import {
  captureChatAttachment,
  type ChatAttachmentInput,
} from "@/features/chats/composer-attachments";

/** The checklist the native host would copy into the Document. */
function planChecklist(plan: Extract<DocumentSelection, { kind: "plan" }>) {
  const explanation = plan.explanation == null ? "" : `${plan.explanation}\n\n`;
  const steps = plan.steps
    .map(
      ({ text, status }) =>
        `- [${status === "completed" ? "x" : " "}] ${text}\n`,
    )
    .join("");
  return explanation + steps;
}

/** Words for a condition that holds now and is not a failure; as the host says them. */
const CONDITION_WORDS: Partial<Record<string, string>> = {
  not_installed: "Not sent",
  incompatible: "Not sent",
  unavailable: "Not sent",
  probe_failed: "Not sent",
  not_signed_in: "Not sent",
  folder_missing: "Folder missing",
  history_lost: "Session unavailable",
  session_in_use: "Session in use elsewhere",
};

/** As the host's `blocked_word`: the Chat cannot go on without the person. */
function blockedWord(problem: Problem, harness: ChatState["harness"]) {
  switch (problem.kind) {
    case "not_signed_in":
      return `Sign in to ${harness.name}`;
    case "not_installed":
    case "incompatible":
    case "unavailable":
      return problemTitle(problem.kind, harness.name, false);
    case "history_lost":
      return problem.history_recovery === "start_fresh"
        ? "Start a fresh session"
        : "Choose what to carry over";
    case "folder_missing":
      return "Folder missing";
    case "sandbox_unavailable":
      return "Sandbox unavailable";
    case "session_in_use":
      return "Session in use elsewhere";
    default:
      return undefined;
  }
}

/** As the host's `ChatProblemKind::blocks_send`. */
const BLOCKS_SEND = new Set<ProblemKind>([
  "not_installed",
  "incompatible",
  "unavailable",
  "not_signed_in",
  "usage_limit",
  "sandbox_unavailable",
  "uncertain_delivery",
  "session_in_use",
]);
/** As the host's `ChatProblemKind::removes_composer`. */
const NO_COMPOSER = new Set<ProblemKind>(["folder_missing", "history_lost"]);

/** A problem as a test spells it; the fake host fills in what the real one decides. */
export type ProblemInput = Omit<Problem, "title" | "blocks_send"> &
  Partial<Pick<Problem, "title" | "blocks_send">>;

/** As the host's `ChatProblemKind::title`. */
function problemTitle(kind: ProblemKind, harness: string, past: boolean) {
  switch (kind) {
    case "not_signed_in":
      return past
        ? `${harness} wasn't signed in`
        : `${harness} isn't signed in`;
    case "not_subscription":
      return `${harness} isn't using a subscription`;
    case "sign_in_unknown":
      return `ticketd can't check ${harness}'s sign-in`;
    case "not_installed":
      return `${harness} isn't installed`;
    case "incompatible":
      return `This ${harness} version can't be used`;
    case "unavailable":
      return `${harness} isn't available`;
    case "probe_failed":
      return `ticketd couldn't check ${harness}`;
    case "usage_limit":
      return `${harness} reached your usage limit`;
    case "sandbox_unavailable":
      return `${harness} can't run commands here`;
    case "uncertain_delivery":
      return `Did ${harness} get your message?`;
    case "folder_missing":
      return "This Chat's folder is missing";
    case "history_lost":
      return `${harness} no longer has this conversation`;
    case "session_in_use":
      return past
        ? `This ${harness} session was open somewhere else`
        : `This ${harness} session is open somewhere else`;
    case "stop_unconfirmed":
      return "Stop not confirmed";
    case "failed":
      return `${harness} stopped with an error`;
  }
}

/** A problem as the host sends it, worded for `harness`. */
export function hostProblem(problem: ProblemInput, harness: string): Problem {
  return {
    title: problemTitle(problem.kind, harness, Boolean(problem.past)),
    blocks_send: !problem.past && BLOCKS_SEND.has(problem.kind),
    ...problem,
  };
}

/** A harness status as a test spells it; the fake host fills in the rest. */
export type HarnessInput = Omit<HarnessStatus, "usable" | "word" | "problem"> &
  Partial<Pick<HarnessStatus, "usable" | "word">> & {
    problem?: Partial<ProblemInput> | null;
  };

const HARNESS_WORDS: Record<
  HarnessStatus["status"],
  HarnessStatus["word"] | null
> = {
  ready: null,
  not_signed_in: { word: "Not signed in", dot: true },
  incompatible: { word: "Can't be used", dot: true },
  unavailable: { word: "Can't be used", dot: true },
  unknown: { word: "Couldn't check", dot: true },
  not_subscription: { word: "Not on a subscription", dot: true },
  not_installed: { word: "Not installed", dot: false },
  sign_in_unknown: { word: "Sign-in not checked", dot: false },
};

/** As the host's `HarnessState`: usable, its word, and New Chat's notice. */
export function harnessStatus(input: HarnessInput): HarnessStatus {
  const { problem, ...rest } = input;
  const kind: ProblemKind | null =
    input.status === "ready"
      ? null
      : input.status === "unknown"
        ? "probe_failed"
        : input.status;
  return {
    usable: ["ready", "not_subscription", "sign_in_unknown"].includes(
      input.status,
    ),
    word: HARNESS_WORDS[input.status],
    problem:
      kind &&
      hostProblem(
        {
          kind,
          message: input.message,
          command: input.command,
          help_url: input.help_url,
          path: input.path,
          ...problem,
        },
        input.name,
      ),
    ...rest,
  };
}

/** What the host derives from a Chat's state: whether there is a composer. */
function settled(chat: ChatState): ChatState {
  const problem = chat.problem;
  return {
    ...chat,
    has_composer:
      chat.retention !== "trashed" &&
      !chat.automation_ended_without_work &&
      !(problem && !problem.past && NO_COMPOSER.has(problem.kind)),
  };
}

/** The first sentence of the latest turn's records row: its first net change. */
function firstChange(items: TranscriptItem[]) {
  const records = items.filter(
    (item): item is Extract<TranscriptItem, { kind: "records" }> =>
      item.kind === "records",
  );
  const latest = records.at(-1);
  const turn = latest?.turn_id
    ? records.filter((item) => item.turn_id === latest.turn_id)
    : latest
      ? [latest]
      : [];
  // The host's net list: fixtures say it on the turn's last records item, and an
  // item without one says its changes as they are.
  const last = turn.at(-1);
  return (last?.net ?? turn.flatMap((item) => item.changes)).at(0);
}

/** The kinds of background task that hold a Chat in Monitoring while they run. */
export const HOLDS_MONITORING: ReadonlySet<BackgroundTaskKind> = new Set([
  "command",
  "mcp_task",
  "workflow",
]);

/**
 * The host's ranked status (spec 21.3), simplified for fixtures: the mock has no
 * turns, so a Failed or finished Chat is unseen until it is opened.
 */
function mockStatus(chat: ChatState, items: TranscriptItem[]): ChatStatus {
  const unseen = chat.unseen;
  const make = (
    rank: ChatStatus["rank"],
    word: string,
    detail?: string | null,
  ): ChatStatus => ({
    rank,
    unseen,
    word,
    label: word,
    detail: detail ?? null,
  });
  const pending = items.find(
    (item): item is Extract<TranscriptItem, { kind: "request" }> =>
      item.kind === "request" && item.state === "pending",
  );
  // A sub-agent's approval says which one asks.
  const asker = pending?.owner
    ? chat.sub_agents.find((agent) => agent.id === pending.owner)
    : undefined;
  if (pending?.request === "approval")
    return make("approval", "Approval needed", asker?.title ?? pending.subject);
  if (pending) return make("question", "Question", pending.subject);
  const problem = chat.problem;
  if (problem?.kind === "uncertain_delivery") {
    const message = items.find((item) => item.id === problem.message_id);
    return make(
      "question",
      "Not confirmed",
      message?.kind === "user" ? message.text : null,
    );
  }
  if (problem?.kind === "stop_unconfirmed")
    return make("working", "Stop not confirmed");
  const handover = chat.handover;
  if (handover) {
    const left = handover.outstanding.some((work) => work.kind !== "turn");
    if (handover.phase === "unknown") return make("question", "Not confirmed");
    // What still runs comes first: why it waits shows once nothing does.
    const waits = handover.phase === "waiting" || handover.phase === "review";
    return waits && handover.waits && !handover.running && !left
      ? make("question", "Handoff is waiting")
      : make("working", "Working");
  }
  if (chat.activity === "working" || chat.activity === "waiting") {
    const n = chat.sub_agents.filter((one) => one.status === "running").length;
    return make(
      "working",
      chat.stopping ? "Stopping" : "Working",
      chat.opening
        ? "Starting"
        : n > 0
          ? `${n} ${n === 1 ? "sub-agent" : "sub-agents"}`
          : null,
    );
  }
  const blocked =
    problem && !problem.past && chat.retention !== "archived"
      ? blockedWord(problem, chat.harness)
      : undefined;
  if (blocked) return make("blocked", blocked);
  const marker = items.at(-1)?.kind === "marker" ? items.at(-1) : undefined;
  const reason = marker?.kind === "marker" ? marker.reason : undefined;
  if (reason === "stopped") return make("idle", "You stopped it");
  if (reason === "quit") return make("idle", "Stopped", "ticketd quit");
  if (reason === "storage_failed")
    return make("idle", "Stopped", "storage failed");
  if (reason === "sub_agents_stopped") {
    const n = marker?.kind === "marker" ? (marker.count ?? 1) : 1;
    return make(
      "idle",
      `You stopped ${n} ${n === 1 ? "sub-agent" : "sub-agents"}`,
    );
  }
  // A failure observed now waits for the person while it holds.
  if (problem?.kind === "failed" && !problem.past)
    return make(
      "failed",
      "Failed",
      problem.message ?? `${chat.harness.name} stopped with an error`,
    );
  if (chat.activity === "failed" && problem?.kind === "usage_limit")
    return make("idle", "Usage limit reached");
  if (chat.activity === "failed")
    return make(
      unseen ? "failed" : "idle",
      "Failed",
      `${chat.harness.name} stopped with an error`,
    );
  if (chat.activity === "interrupted")
    return make(
      unseen ? "failed" : "idle",
      "Interrupted",
      `${chat.harness.name} stopped mid-turn`,
    );
  // The turn ended cleanly while finite background work runs: calm, never blocks Send.
  const holding = chat.background_tasks.filter(
    (task) => task.state === "running" && HOLDS_MONITORING.has(task.kind),
  ).length;
  if (holding > 0)
    return make(
      "monitoring",
      "Monitoring",
      `${holding} background ${holding === 1 ? "task" : "tasks"}`,
    );
  const condition = problem && !problem.past && CONDITION_WORDS[problem.kind];
  if (condition) return make("idle", condition);
  // Sub-agents that lost contact when ticketd quit, until the next message tells the agent.
  const lost = chat.restart_notice?.sub_agents.length ?? 0;
  const lostTasks = chat.restart_notice?.background_tasks.length ?? 0;
  if (lost > 0 || lostTasks > 0)
    return make(
      "idle",
      [
        lost > 0 && `${lost} ${lost === 1 ? "sub-agent" : "sub-agents"}`,
        lostTasks > 0 && `${lostTasks} ${lostTasks === 1 ? "task" : "tasks"}`,
      ]
        .filter(Boolean)
        .join(" and ") + " lost contact",
    );
  // The list row says what the main agent did, not a sub-agent.
  const main = items.filter((item) => !item.owner);
  const change = firstChange(main);
  const response = main
    .filter(
      (item): item is Extract<TranscriptItem, { kind: "response" }> =>
        item.kind === "response",
    )
    .at(-1);
  const line =
    (change && changeLine(change)) ||
    (response && plainText(response.text)) ||
    null;
  if (unseen && response) return make("done", "Done", line);
  return line ? { ...make("idle", line), label: "Done" } : make("idle", "Idle");
}

/** A Chat state with quiet defaults, so a test or fixture spells out only what matters. */
export function chatState(
  over: Partial<
    Omit<ChatState, "steering" | "folder" | "harness" | "problem">
  > & {
    id: string;
    title: string;
    harness?: Partial<ChatState["harness"]>;
    folder?: Partial<ChatState["folder"]>;
    steering?: Partial<ChatState["steering"]>;
    problem?: ProblemInput | null;
  },
): ChatState {
  const harness = { id: "codex", name: "Codex", ...over.harness };
  return settled(
    chatStateSchema.parse({
      retention: "active",
      activity: "idle",
      links: [],
      queue: [],
      queue_paused: false,
      // A failure in a fixture has not been seen yet.
      unseen: over.activity === "failed",
      muted: false,
      has_composer: true,
      ...over,
      problem: over.problem && hostProblem(over.problem, harness.name),
      harness,
      folder: {
        path: "~/code/web-app",
        name: "web-app",
        managed: false,
        missing: false,
        shared_with: [],
        ...over.folder,
      },
      steering: { available: true, ...over.steering },
    }),
  );
}

export type MockChat = {
  chat: ChatState;
  items?: TranscriptItem[];
  created_at?: string;
  updated_at?: string;
  /** Attachment inputs by seeded queued message ID. */
  queuedFiles?: Record<string, ChatAttachmentInput[]>;
};

type Change =
  | { kind: "item"; item: TranscriptItem; before?: string }
  | { kind: "text"; item_id: string; text: string }
  | { kind: "chat"; chat: ChatState };

type ChangeListener = (change: ChatChange) => void;

type Stored = {
  chat: ChatState;
  items: TranscriptItem[];
  created_at: string;
  updated_at: string;
  seq: number;
  log: ChatChange[];
  listeners: Map<ChangeListener, symbol>;
  queuedFiles: Map<string, ChatAttachmentInput[]>;
  pending?: Change[];
};

/** The harness side of the mock: what a test or fixture makes "happen". */
export type MockChatClient = ChatClient & {
  /** Adds a transcript item, or replaces the one with the same id. */
  push(id: string, item: TranscriptItem): void;
  streamText(id: string, itemId: string, text: string): void;
  patch(
    id: string,
    change: Partial<Omit<ChatState, "problem">> & {
      problem?: ProblemInput | null;
    },
  ): void;
  /** Makes the waiting message wait for the person, as the host would. */
  holdHandover(id: string, why: HandoverWait, sentence?: string): void;
  /** Loses the next `count` changes on the way to subscribers. */
  dropChanges(id: string, count: number): void;
  setHarnesses(harnesses: HarnessInput[]): void;
  /** What each harness reports it offers; a harness without an entry reports none. */
  options: Map<string, HarnessOptions>;
  /** Log text by `${chatId}/${taskId}`, what `backgroundTaskOutput` reads. */
  taskOutputs: Map<string, string>;
  /** What each createChat was asked with, in order. */
  created: Parameters<ChatClient["createChat"]>[0][];
  requestQuit(): void;
  /** Automation runs going, which the Chat list does not show; set to fake them. */
  runsGoing: number;
  /** As if the person clicked the Chat's system notification. */
  requestOpen(request: OpenRequest): void;
  /** Sets the agents at work on a ticket, as the host would after a change; an empty list is none. */
  setTicketAgents(ticketId: string, agents: TicketAgentInput[]): void;
  /** What Notify me about Chats was last set to. */
  notify: boolean;
  /** Whether Quit was confirmed. */
  quit: boolean;
  /** Titles saved through Save as Document, in order. */
  savedDocuments: string[];
  /** Items passed to readThrough, in order. */
  readThroughs: string[];
  /** The Project each folder belongs to, as the host would find it. */
  folderProjects: Map<string, ProjectRef>;
  /** Each Project's folder, by Project id. */
  projectFolders: Map<string, string>;
  /** The registered checkouts offered by the folder menu. */
  projectCheckouts: ProjectFolder[];
  /** Paths opened through a changed-files row or a step's file name, in order. */
  openedFiles: string[];
  /** What the next folder dialog returns. */
  nextFolder: string | null;
  /** Overrides Git status telemetry for a Chat in tests. */
  setGitStatus(chatId: string, status: Partial<ChatGitStatus> | null): void;
  /** Commits made through `gitCommit`, in order. */
  gitCommits: { chatId: string; message: string }[];
  /** Pull request URLs opened through `gitOpenPr`, in order. */
  openedPrUrls: string[];
};

const option = (
  id: string,
  label: string,
  extra: Partial<SettingOption> = {},
) =>
  ({ id, label, is_default: false, allowed: true, ...extra }) as SettingOption;
const levels = (...ids: string[]) =>
  ids.map((id) =>
    option(
      id,
      id === "xhigh" ? "Extra high" : id[0]!.toUpperCase() + id.slice(1),
    ),
  );

/** What the two harnesses list, as their real model lists are shaped. */
export const HARNESS_OPTIONS: HarnessOptions[] = [
  {
    harness_id: "claude-code",
    models: [
      {
        ...option("default", "Default (recommended)", {
          description: "Opus 5.5 for complex, multi-step work",
          is_default: true,
        }),
        runs_as: "Opus 5.5",
        efforts: levels("low", "medium", "high", "max"),
      },
      {
        ...option("sonnet", "Sonnet 5", {
          description: "Fast and capable for everyday coding",
        }),
        efforts: levels("low", "medium", "high"),
      },
      {
        ...option("haiku", "Haiku 4.5", {
          description: "Fastest, for quick answers",
        }),
        efforts: [],
      },
    ],
    permission: {
      options: [
        option("default", "Ask before edits", {
          description:
            "Reads freely; asks before it edits a file or runs a command.",
          is_default: true,
          permission: "ask",
        }),
        option("acceptEdits", "Accept edits", {
          description:
            "Edits files in this folder without asking; asks before commands.",
          permission: "accept_edits",
        }),
        option("plan", "Plan only", {
          description: "Reads and plans; changes nothing.",
          permission: "read_only",
        }),
        option("bypassPermissions", "Full access", {
          description:
            "Edits and runs commands without asking, anywhere your account can reach.",
          permission: "full_access",
        }),
      ],
      changeable: true,
      applies_from: "next_request",
    },
  },
  {
    harness_id: "codex",
    models: [
      {
        ...option("gpt-5.5-codex", "GPT-5.5 Codex", {
          description: "Optimized for coding agents",
          is_default: true,
        }),
        efforts: levels("low", "medium", "high", "xhigh").map((level) => ({
          ...level,
          is_default: level.id === "medium",
        })),
      },
      {
        ...option("gpt-5.5", "GPT-5.5", {
          description: "Broad world knowledge",
        }),
        efforts: levels("minimal", "low", "medium", "high"),
      },
    ],
    permission: {
      options: [
        option("own", "Codex settings", {
          description:
            "Follows your Codex settings for what it asks and what it can touch.",
          is_default: true,
        }),
        option("full-access", "Full access", {
          description:
            "Edits and runs commands without asking or a sandbox, anywhere your account can reach.",
          permission: "full_access",
        }),
      ],
      changeable: true,
      applies_from: "next_turn",
    },
  },
];

const READY: HarnessInput[] = [
  { id: "claude-code", name: "Claude Code", status: "ready" },
  { id: "codex", name: "Codex", status: "ready" },
];

/**
 * A deterministic in-memory ChatClient. Every value it hands out passes the
 * same schemas the host's data will, so fixtures cannot drift from the contract.
 */
export function createMockChatClient(
  seed: {
    chats?: MockChat[];
    harnesses?: HarnessInput[];
    catalog?: HarnessInfo[];
    /** What each harness lists before a session; HARNESS_OPTIONS when left out. */
    options?: HarnessOptions[];
    records?: LinkedRecord[];
    /** What New Chat suggests; linked tickets are left out as the host does. */
    suggestions?: Suggestion[];
    /** Step files that are no longer in their Chat's folder. */
    goneFiles?: string[];
    /** What every Chat's folder holds, for the `@` menu. */
    files?: FolderFile[];
    now?: string;
    /** How many log entries are kept per Chat for a reconnecting subscriber. */
    logLimit?: number;
    /** Whole step outputs by tool id, for steps that carry only their end. */
    outputs?: Record<string, string>;
    /** The agents at work on each ticket, by ticket id. */
    ticketAgents?: Record<string, TicketAgentInput[]>;
    /** Ticket links held by specific sub-agents (without linking the parent Chat). */
    subAgentLinks?: { chatId: string; subAgentId: string; ticketId: string }[];
    /** Per-Chat Git status overrides for tests. */
    gitStatus?: Record<string, Partial<ChatGitStatus>>;
  } = {},
): MockChatClient {
  const now = seed.now ?? "2026-11-10T10:00:00Z";
  const logLimit = seed.logLimit ?? 1000;
  let harnesses = (seed.harnesses ?? READY).map(harnessStatus);
  let snapshotSeq = 0;
  const snapshotTargetSeq = new Map<string, number>();
  let created = 0;
  const requests = new Map<
    string,
    { id: string; key: string; files: ChatAttachmentInput[] }
  >();
  const dropping = new Map<string, number>();
  const overviewListeners = new Set<(overview: ChatOverview) => void>();
  const openListeners = new Set<(request: OpenRequest) => void>();
  const quitListeners = new Set<(stopping: Stopping) => void>();
  const chats = new Map<string, Stored>();
  const ticketAgents = new Map<string, TicketAgent[]>(
    Object.entries(seed.ticketAgents ?? {}).map(([ticket, agents]) => [
      ticket,
      ticketAgentsSchema.parse(agents),
    ]),
  );
  /** Chats the person marked unread: as the host, they keep their seen words. */
  const pageFeeds = new Map<
    AbortSignal,
    (id: string, before: number) => void
  >();
  const marked = new Set<string>();
  const suppressedSubAgentLinks = new Set<string>();
  const knownSubAgentTickets = new Map<string, SubAgentLinkedTicket>();
  const gitOverrides = new Map<string, Partial<ChatGitStatus>>(
    Object.entries(seed.gitStatus ?? {}),
  );
  let gitCommitSeq = 0;
  const store = (entry: MockChat) =>
    chats.set(entry.chat.id, {
      chat: entry.chat,
      items: entry.items ?? [],
      created_at: entry.created_at ?? entry.updated_at ?? now,
      updated_at: entry.updated_at ?? now,
      seq: 0,
      log: [],
      listeners: new Map(),
      queuedFiles: new Map(
        Object.entries(entry.queuedFiles ?? {}).map(([id, files]) => [
          id,
          files.map((file) => ({ ...file })),
        ]),
      ),
    });
  seed.chats?.forEach(store);
  const resolveSeededTicket = (ticketId: string): SubAgentLinkedTicket => {
    const fromRecord = (seed.records ?? []).find(
      (record): record is Extract<LinkedRecord, { kind: "ticket" }> =>
        record.kind === "ticket" && record.id === ticketId,
    );
    if (fromRecord) {
      return {
        id: fromRecord.id,
        reference: fromRecord.reference,
        title: fromRecord.title,
        status: fromRecord.status,
        trashed: false,
      };
    }
    for (const entry of chats.values()) {
      const fromLink = entry.chat.links.find(
        (record): record is Extract<LinkedRecord, { kind: "ticket" }> =>
          record.kind === "ticket" && record.id === ticketId,
      );
      if (fromLink) {
        return {
          id: fromLink.id,
          reference: fromLink.reference,
          title: fromLink.title,
          status: fromLink.status,
          trashed: false,
        };
      }
    }
    return {
      id: ticketId,
      reference: ticketId,
      title: ticketId,
      status: "Todo",
      trashed: false,
    };
  };
  for (const entry of chats.values()) {
    for (const agent of entry.chat.sub_agents) {
      for (const ticket of agent.linked_tickets ?? []) {
        knownSubAgentTickets.set(ticket.id, ticket);
      }
    }
  }
  for (const item of seed.subAgentLinks ?? []) {
    const entry = chats.get(item.chatId);
    if (!entry) continue;
    const ticket = resolveSeededTicket(item.ticketId);
    knownSubAgentTickets.set(ticket.id, ticket);
    entry.chat = {
      ...entry.chat,
      sub_agents: entry.chat.sub_agents.map((agent) => {
        if (
          agent.id !== item.subAgentId &&
          agent.native_id !== item.subAgentId
        ) {
          return agent;
        }
        const existing = agent.linked_tickets ?? [];
        if (existing.some((linked) => linked.id === ticket.id)) {
          return agent;
        }
        return { ...agent, linked_tickets: [...existing, ticket] };
      }),
    };
  }

  const get = (id: string) => {
    const found = chats.get(id);
    if (!found) throw new ChatError("failed", `No Chat ${id}.`);
    return found;
  };
  const live = (chat: ChatState) =>
    chat.activity === "working" || chat.activity === "waiting";
  /** A main turn is in progress: not when only sub-agents run (`turn_running` false). */
  const turnRuns = (chat: ChatState) =>
    live(chat) && chat.turn_running !== false;
  const reportedChat = (chat: ChatState): ChatState => {
    const permission = chat.settings?.permission;
    if (!changeHeld(permission) && !changePending(permission)) return chat;
    return { ...chat, steering: { ...chat.steering, available: false } };
  };
  const overview = (): ChatOverview => {
    const all = [...chats.values()].filter(
      (entry) => entry.chat.retention !== "trashed",
    );
    const rows = all.map(summary);
    return {
      needs_you: rows.filter((row) => row.needs_you).length,
      unread: rows.filter(
        (row) =>
          row.status.unseen &&
          (row.status.rank === "done" || row.status.rank === "idle"),
      ).length,
      app_icon: rows.filter((row) => row.needs_you && !row.muted).length,
      // As the host: a Chat waiting on the person is not also working.
      working: rows.filter((row) => row.status.rank === "working").length,
      ...(seed.ticketAgents !== undefined || ticketAgents.size > 0
        ? {
            ticket_agents: [...ticketAgents].filter(
              ([, agents]) => agents.length,
            ),
          }
        : {}),
    };
  };
  const summary = (entry: Stored): ChatSummary => {
    const { chat, items } = entry;
    const last = <K extends TranscriptItem["kind"]>(kind: K) =>
      items
        .filter(
          (item): item is Extract<TranscriptItem, { kind: K }> =>
            item.kind === kind,
        )
        .at(-1);
    const marker = items.at(-1)?.kind === "marker" ? last("marker") : undefined;
    const ticket = chat.links.find((link) => link.kind === "ticket");
    const active = last("turn");
    const plan = last("plan");
    const activePlanStep =
      active?.outcome === "active" && plan?.turn_id === active.turn_id
        ? plan.steps.find((step) => step.status === "in_progress")
        : undefined;
    const steps = items.flatMap((item) =>
      item.kind === "steps" && !item.owner
        ? item.steps.map((step) => ({ step, turn: item.turn_id }))
        : [],
    );
    const runningStep =
      active?.outcome === "active"
        ? steps
            .filter(
              ({ step, turn }) =>
                step.state === "running" && turn === active.turn_id,
            )
            .at(-1)?.step
        : undefined;
    const working = chat.sub_agents.filter(
      (agent) => agent.status === "running",
    ).length;
    const lastStep = steps.at(-1)?.step;
    const currentWork = activePlanStep
      ? activePlanStep.active_label || activePlanStep.text
      : runningStep
        ? stepWords(runningStep).label
        : working
          ? `${count(working, "sub-agent")} working`
          : lastStep && stepWords(lastStep).label;
    const status = marked.has(chat.id)
      ? { ...mockStatus({ ...chat, unseen: false }, items), unseen: true }
      : mockStatus(chat, items);
    const quiet = chat.background_tasks.filter(
      (task) =>
        task.state === "running" &&
        (task.kind === "monitor" || task.kind === "daemon"),
    ).length;
    return chatSummarySchema.parse({
      id: chat.id,
      title: chat.title,
      harness_id: chat.harness.id,
      harness_name: chat.harness.name,
      started_agent_name: chat.agent_name,
      for_this_chat_only: chat.for_this_chat_only,
      project:
        chat.folder.project ??
        chat.links
          .filter((link) => link.kind === "project")
          .map(({ id, title }) => ({ id, title }))[0] ??
        null,
      tickets: chat.links.flatMap((link) =>
        link.kind === "ticket"
          ? [
              {
                reference: link.reference,
                status: link.status,
                project_status: link.project_status,
              },
            ]
          : [],
      ),
      // As the host: a managed folder's name is an id, so the row leaves it out.
      folder_name:
        chat.folder.missing || chat.folder.managed ? null : chat.folder.name,
      first_ticket: ticket?.kind === "ticket" ? ticket.reference : null,
      retention: chat.retention,
      activity: chat.activity,
      ...(status.rank === "question" &&
        chat.handover && { handoff_waits: true }),
      ...(currentWork && { current_step: currentWork }),
      ...(chat.problem?.kind === "usage_limit" &&
        chat.problem.resets_at != null && {
          limit_resets_at: chat.problem.resets_at,
        }),
      needs_you: ["approval", "question", "blocked", "failed"].includes(
        status.rank,
      ),
      status,
      // Running monitors and long-running tasks: the row's quiet count.
      ...(quiet > 0 && { quiet_tasks: quiet }),
      muted: chat.muted,
      ...(chat.pinned && { pinned: true }),
      problem: chat.problem?.kind ?? null,
      interruption:
        marker?.reason === "stopped"
          ? "stopped"
          : marker?.reason === "quit"
            ? "quit"
            : marker?.reason === "stop_unconfirmed"
              ? "unconfirmed"
              : null,
      first_change: firstChange(items.filter((item) => !item.owner)) ?? null,
      preview: last("response")?.text.slice(0, 120) ?? null,
      created_at: entry.created_at,
      updated_at: entry.updated_at,
    });
  };
  const listRetention = (scope: Retention) =>
    [...chats.values()]
      .filter((entry) => entry.chat.retention === scope)
      .map(summary)
      .sort((a, b) => b.updated_at.localeCompare(a.updated_at));
  const notifications: (() => void)[] = [];
  const notify = <T>(listener: (value: T) => void, value: T) => {
    try {
      listener(value);
    } catch (error) {
      // A subscriber failure cannot reject a command that already committed.
      queueMicrotask(() => {
        throw error;
      });
    }
  };
  const enqueueNotification = (deliver: () => void) => {
    notifications.push(deliver);
    // A command from a subscriber can commit now, but its events follow this batch.
    if (notifications.length > 1) return;
    for (const next of notifications) next();
    notifications.length = 0;
  };
  const publish = (entry: Stored, changes: ChatChange[]) => {
    if (!changes.length) return;
    const listeners = [...entry.listeners];
    const overviewRecipients = [...overviewListeners];
    const counts = overviewRecipients.length ? overview() : undefined;
    const visible = changes.filter((change) => {
      entry.seq = change.seq;
      entry.log.push(change);
      if (entry.log.length > logLimit) entry.log.shift();
      const drop = dropping.get(entry.chat.id) ?? 0;
      if (!drop) return true;
      dropping.set(entry.chat.id, drop - 1);
      return false;
    });
    enqueueNotification(() => {
      for (const change of visible)
        for (const [listener, registration] of listeners)
          if (entry.listeners.get(listener) === registration)
            notify(listener, change);
      if (counts)
        for (const listener of overviewRecipients)
          if (overviewListeners.has(listener)) notify(listener, counts);
    });
  };
  const parseChanges = (entry: Stored, changes: Change[]) =>
    changes.map((change, index) => {
      const reported =
        change.kind === "chat"
          ? { ...change, chat: reportedChat(change.chat) }
          : change;
      return chatChangeSchema.parse({
        ...reported,
        seq: entry.seq + index + 1,
      });
    });
  const emit = (entry: Stored, change: Change) => {
    if (entry.pending) {
      if (change.kind !== "chat") entry.pending.push(change);
    } else {
      publish(entry, parseChanges(entry, [change]));
    }
  };
  const commit = (entry: Stored, apply: () => void, onCommit?: () => void) => {
    const { chat, items, queuedFiles } = entry;
    entry.items = [...items];
    entry.queuedFiles = new Map(queuedFiles);
    const pending: Change[] = [];
    entry.pending = pending;
    let changes: ChatChange[];
    try {
      apply();
      if (entry.chat !== chat) pending.push({ kind: "chat", chat: entry.chat });
      changes = parseChanges(entry, pending);
    } catch (error) {
      Object.assign(entry, { chat, items, queuedFiles });
      throw error;
    } finally {
      delete entry.pending;
    }
    onCommit?.();
    publish(entry, changes);
  };
  const push = (id: string, item: TranscriptItem) => {
    const entry = get(id);
    const index = entry.items.findIndex((known) => known.id === item.id);
    if (index < 0) entry.items.push(item);
    else entry.items[index] = item;
    emit(entry, { kind: "item", item });
  };
  const patch = (
    id: string,
    asked: Partial<Omit<ChatState, "problem">> & {
      problem?: ProblemInput | null;
    },
  ) => {
    const entry = get(id);
    const { problem, ...rest } = asked;
    let change: Partial<ChatState> = rest;
    if (problem !== undefined)
      change = {
        ...change,
        problem: problem && hostProblem(problem, entry.chat.harness.name),
      };
    // A turn that ends while nobody follows the Chat is unseen.
    const ended =
      live(entry.chat) &&
      change.activity &&
      !live({ ...entry.chat, ...change });
    if (ended && entry.listeners.size === 0)
      change = { unseen: true, ...change };
    entry.chat = settled(chatStateSchema.parse({ ...entry.chat, ...change }));
    emit(entry, { kind: "chat", chat: entry.chat });
  };
  let ids = 0;
  const nextId = (prefix: string) => `${prefix}-${(ids += 1)}`;
  const expirePending = (id: string) => {
    for (const item of [...get(id).items])
      if (item.kind === "request" && item.state === "pending")
        push(id, { ...item, state: "expired" });
  };
  const halt = (id: string, reason: "stopped" | "quit") => {
    expirePending(id);
    push(id, { id: nextId("marker"), at: now, kind: "marker", reason });
    // A turn ticketd or the person stopped is Idle; it does not turn unread.
    patch(id, {
      activity: "interrupted",
      doing: null,
      queue_paused: true,
      unseen: get(id).chat.unseen,
    });
  };
  /**
   * The person stopped these running sub-agents: each record, its rows and its
   * active run turns say so, as the host will write them.
   */
  const stopAgents = (id: string, ids: readonly string[]) => {
    const entry = get(id);
    const at = new Date().toISOString();
    const stopped = { status: "stopped", stopped_by: "person" } as const;
    for (const item of [...entry.items]) {
      if (item.kind === "sub_agent" && ids.includes(item.sub_agent)) {
        if (item.status === "running")
          push(id, { ...item, ...stopped, ended_at: at });
      } else if (
        item.kind === "request" &&
        item.state === "pending" &&
        item.owner &&
        ids.includes(item.owner)
      )
        // Nobody is left to act on what a stopped sub-agent asked.
        push(id, { ...item, state: "expired" });
      else if (
        item.kind === "turn" &&
        item.owner &&
        ids.includes(item.owner) &&
        item.outcome === "active"
      )
        push(id, { ...item, outcome: "stopped", ended_at: at });
    }
    patch(id, {
      sub_agents: entry.chat.sub_agents.map((agent) =>
        ids.includes(agent.id) && agent.status === "running"
          ? { ...agent, ...stopped, ended_at: at }
          : agent,
      ),
    });
  };
  const runningAgents = (id: string) =>
    get(id)
      .chat.sub_agents.filter((agent) => agent.status === "running")
      .map((agent) => agent.id);
  /**
   * Ends the Chat's running background tasks that `owns` picks. `ticketd` is the
   * cascade of a Trash or Quit; otherwise the person stopped them.
   */
  const stopTasks = (
    id: string,
    owns: (task: BackgroundTask) => boolean,
    by: { reason: string } | "person" = "person",
  ) => {
    const at = new Date().toISOString();
    patch(id, {
      background_tasks: get(id).chat.background_tasks.map((one) =>
        one.state === "running" && owns(one)
          ? {
              ...one,
              state: "stopped",
              stopped_by: by === "person" ? "person" : "ticketd",
              ...(by !== "person" && { stop_reason: by.reason }),
              ended_at: at,
              stoppable: false,
            }
          : one,
      ),
    });
  };
  /** With nothing left running, the Chat is at rest. */
  const restIfQuiet = (id: string) => {
    const { chat } = get(id);
    if (chat.turn_running === false && runningAgents(id).length === 0)
      patch(id, { activity: "idle", turn_running: null, doing: null });
  };
  const startTurn = (
    id: string,
    text: string,
    files?: ChatAttachmentInput[],
  ) => {
    const { settings } = get(id).chat;
    const permission = settings?.permission;
    const change = permission?.change;
    push(id, {
      id: nextId("user"),
      at: now,
      kind: "user",
      text,
      delivery: "delivered",
      ...(files?.length && { attachments: attachmentLabels(files) }),
    });
    patch(id, {
      activity: "working",
      problem: null,
      turn_running: null,
      doing: { label: "Working", since: now },
      ...(permission &&
        change?.state === "held" && {
          settings: {
            ...settings,
            permission: {
              ...permission,
              current: change.value,
              change: { value: change.value, state: "applied" },
            },
          },
        }),
    });
  };
  const mediaTypeOf = ({ dataUrl }: ChatAttachmentInput) =>
    dataUrl.slice(5, dataUrl.indexOf(";"));
  const copyAttachments = (files?: ChatAttachmentInput[]) =>
    files?.map(({ name, dataUrl }) => ({ name, dataUrl })) ?? [];
  const matchesAttachments = (
    saved: ChatAttachmentInput[],
    files: ChatAttachmentInput[],
  ) =>
    saved.length === files.length &&
    saved.every(
      ({ name, dataUrl }, index) =>
        name === files[index]?.name && dataUrl === files[index]?.dataUrl,
    );
  const attachmentLabels = (files: ChatAttachmentInput[]) =>
    files.map((file) => ({
      id: nextId("attachment"),
      name: file.name,
      media_type: mediaTypeOf(file),
    }));
  const filesForQueued = (
    entry: Stored,
    queued: ChatState["queue"][number],
  ) => {
    const metadata = queued.attachments ?? [];
    const files = entry.queuedFiles.get(queued.id) ?? [];
    if (
      metadata.length !== files.length ||
      files.some(
        (file, index) =>
          metadata[index]?.name !== file.name ||
          metadata[index]?.media_type !== mediaTypeOf(file),
      )
    )
      throw new ChatError(
        "failed",
        `Missing matching attachment snapshots for queued message ${queued.id}.`,
      );
    return files;
  };
  const queueEdits = new Map<string, { id: string; queuedId: string }>();
  const savedQueueEdits = new Map<
    string,
    {
      id: string;
      key: string;
      files: ChatAttachmentInput[];
      result: Promise<void>;
      saved: boolean;
    }
  >();
  const queue = (id: string, text: string, files?: ChatAttachmentInput[]) => {
    const { chat, queuedFiles } = get(id);
    let queuedId = nextId("queued");
    while (chat.queue.some((row) => row.id === queuedId))
      queuedId = nextId("queued");
    if (files?.length)
      queuedFiles.set(
        queuedId,
        files.map((file) => ({ ...file })),
      );
    patch(id, {
      queue: [
        ...chat.queue,
        {
          id: queuedId,
          text,
          ...(files?.length && { attachments: attachmentLabels(files) }),
        },
      ],
    });
  };
  const linkAll = (id: string, links: LinkRef[]) => {
    const current = get(id).chat.links;
    const resolved = [...current];
    for (const link of links) {
      const record = (seed.records ?? []).find(
        (item) => item.kind === link.kind && item.id === link.id,
      );
      if (!record) throw new ChatError("failed", "The record was not found.");
      if (
        !resolved.some(
          (item) => item.kind === record.kind && item.id === record.id,
        )
      )
        resolved.push(record);
    }
    if (resolved.length !== current.length) patch(id, { links: resolved });
  };
  const removeQueued = (id: string, queuedId: string) => {
    const { chat, queuedFiles } = get(id);
    if (chat.held?.some((item) => item.id === queuedId)) {
      const held = chat.held.filter((item) => item.id !== queuedId);
      patch(id, { held: held.length ? held : undefined });
      return;
    }
    if (!chat.queue.some((item) => item.id === queuedId)) return;
    queuedFiles.delete(queuedId);
    patch(id, {
      queue: chat.queue.filter((item) => item.id !== queuedId),
    });
  };
  const send = (id: string, text: string, files?: ChatAttachmentInput[]) => {
    const { chat } = get(id);
    if (chat.retention === "trashed")
      throw new ChatError("failed", "This Chat is in Trash.");
    if (chat.continue_at != null) patch(id, { continue_at: null });
    // A held Chat starts and steers nothing: the message waits.
    if (chat.handover) {
      queue(id, text, files);
      handovers.queuedBehind(id, get(id).chat.queue.at(-1)!.id);
    } else if (!turnRuns(chat)) startTurn(id, text, files);
    else if (
      canSteer(
        reportedChat(chat),
        files?.some((file) => file.dataUrl.startsWith("data:image/")),
      )
    )
      push(id, {
        id: nextId("user"),
        at: now,
        kind: "user",
        steer: true,
        text,
        delivery: "delivered",
        ...(files?.length && { attachments: attachmentLabels(files) }),
      });
    else queue(id, text, files);
  };

  const saveDraft = async (
    action: typeof send,
    id: string,
    text: string,
    links: LinkRef[],
    files?: ChatAttachmentInput[],
    edit?: QueueEditSave,
  ) => {
    const apply = (
      linked: LinkRef[],
      attachments: ChatAttachmentInput[] | undefined,
      replaces: string[],
      onCommit?: () => void,
    ) => {
      const entry = get(id);
      const { chat } = entry;
      if (chat.retention === "trashed")
        throw new ChatError("failed", "This Chat is in Trash.");
      if (
        !replaces.every((queuedId) =>
          chat.queue.some((row) => row.id === queuedId && row.editing),
        )
      )
        throw new ChatError(
          "stale",
          "The original queued message is no longer held for editing.",
        );
      commit(
        entry,
        () => {
          linkAll(id, linked);
          action(id, text, attachments);
          for (const queuedId of replaces) removeQueued(id, queuedId);
        },
        onCommit,
      );
    };
    if (!edit) return apply(links, files, []);

    const { commandId, messageIds } = edit;
    if (!messageIds.length)
      throw new ChatError("failed", "Choose a queued message to edit.");
    const replaces = [...messageIds];
    const linked = links.map(({ kind, id }) => ({ kind, id }));
    const linkKeys = [
      ...new Set(linked.map(({ kind, id }) => `${kind}:${id}`)),
    ];
    const key = JSON.stringify([id, text, linkKeys, replaces]);
    const attachments = copyAttachments(files);
    const previous = savedQueueEdits.get(commandId);
    if (previous) {
      if (
        previous.key !== key ||
        !matchesAttachments(previous.files, attachments)
      )
        throw new ChatError(
          "failed",
          `Request ID was already used for different content: ${commandId}`,
        );
      return previous.result;
    }

    // Register the exact request before any listeners can retry the save.
    const result = Promise.resolve()
      .then(() => {
        apply(linked, attachments, replaces, () => {
          receipt.saved = true;
        });
      })
      .finally(() => {
        if (!receipt.saved) savedQueueEdits.delete(commandId);
      });
    const receipt = { id, key, files: attachments, result, saved: false };
    savedQueueEdits.set(commandId, receipt);
    return result;
  };

  const handovers = mockHandovers({
    chat: (id) => get(id).chat,
    turnRuns,
    set: (id, handover, links) =>
      commit(get(id), () => patch(id, { handover, ...(links && { links }) })),
    links: (id, requested) => {
      const links = [...get(id).chat.links];
      for (const link of requested) {
        const record = (seed.records ?? []).find(
          (item) => item.kind === link.kind && item.id === link.id,
        );
        if (
          record &&
          !links.some((item) => item.kind === link.kind && item.id === link.id)
        )
          links.push(record);
      }
      return links;
    },
    restartAt: (id, at) =>
      commit(get(id), () => patch(id, { continue_at: at ?? null })),
    push: (id, item) => commit(get(id), () => push(id, item)),
    hold: (id, held) => commit(get(id), () => patch(id, { held })),
    send: (id, text) => commit(get(id), () => send(id, text)),
    halt: (id) => commit(get(id), () => halt(id, "stopped")),
    accepted: (id, to) =>
      commit(get(id), () =>
        patch(id, {
          harness: { ...get(id).chat.harness, ...to.harness },
          agent_name: to.agent?.name,
        }),
      ),
    unqueue: (id, ids) =>
      commit(get(id), () =>
        patch(id, {
          queue: get(id).chat.queue.filter((item) => !ids.includes(item.id)),
        }),
      ),
    pauseQueue: (id) =>
      commit(get(id), () => patch(id, { queue_paused: true })),
    replies: (id, waiting_replies) =>
      commit(get(id), () => patch(id, { waiting_replies })),
    now,
  });

  const client: MockChatClient = {
    quit: false,
    notify: true,
    runsGoing: 0,
    savedDocuments: [],
    openedFiles: [],
    gitCommits: [],
    openedPrUrls: [],
    setGitStatus(chatId, next) {
      if (next === null) gitOverrides.delete(chatId);
      else gitOverrides.set(chatId, next);
    },
    options: new Map(
      (seed.options ?? HARNESS_OPTIONS).map((entry) => [
        entry.harness_id,
        entry,
      ]),
    ),
    created: [],
    readThroughs: [],
    taskOutputs: new Map(),
    folderProjects: new Map(),
    projectFolders: new Map(),
    projectCheckouts: [],
    nextFolder: null,
    push,
    patch,
    streamText(id, itemId, text) {
      const entry = get(id);
      entry.items = entry.items.map((item) =>
        item.id === itemId && item.kind === "response"
          ? { ...item, text: item.text + text }
          : item,
      );
      emit(entry, { kind: "text", item_id: itemId, text });
    },
    dropChanges: (id, count) => void dropping.set(id, count),
    setHarnesses: (next) => void (harnesses = next.map(harnessStatus)),
    requestOpen(request) {
      for (const listener of [...openListeners]) listener(request);
    },
    setTicketAgents(ticketId, agents) {
      ticketAgents.set(ticketId, ticketAgentsSchema.parse(agents));
      const counts = overview();
      enqueueNotification(() => {
        for (const listener of [...overviewListeners])
          if (overviewListeners.has(listener)) notify(listener, counts);
      });
    },
    requestQuit() {
      const stopping = {
        chats: [...chats.values()].filter(
          (entry) =>
            entry.chat.retention !== "trashed" &&
            (live(entry.chat) ||
              entry.chat.background_tasks.some(
                (one) => one.state === "running",
              )),
        ).length,
        runs: client.runsGoing,
      };
      for (const listener of [...quitListeners]) listener(stopping);
    },

    overview: async () => overview(),
    subscribeOverview(listener) {
      overviewListeners.add(listener);
      return () => overviewListeners.delete(listener);
    },
    listChats: async (scope) => listRetention(scope),
    listAttentionChats: async () => {
      const active = listRetention("active");
      const archived = listRetention("archived");
      return {
        active: [
          ...active,
          ...archived.filter(
            (row) =>
              row.status.rank === "approval" || row.status.rank === "question",
          ),
        ],
        archived,
      };
    },
    harnesses: async () => harnesses,
    async refreshHarnessTarget(harnessId, options) {
      const status = harnesses.find((item) => item.id === harnessId) ?? null;
      const accountId = options?.accountId;
      const key = accountId ? `${harnessId}:${accountId}` : harnessId;
      const target_seq = (snapshotTargetSeq.get(key) ?? 0) + 1;
      snapshotTargetSeq.set(key, target_seq);
      return harnessSnapshotSchema.parse({
        seq: ++snapshotSeq,
        target_seq,
        harness_id: harnessId,
        ...(accountId && { account_id: accountId }),
        status,
        usage: null,
        catalog: {
          options: null,
          error: null,
          stale: false,
          version: status?.version ?? null,
        },
        paused: false,
        removed: false,
      });
    },
    codexAccounts: async () => [],
    codexDefaultAccount: async () => null,
    setCodexDefaultAccount: async () => {},
    removeCodexAccount: async () => {},
    retryCodexCleanup: async () => {},
    codexAccountReady: async (accountId) =>
      (await client.codexAccounts()).some((account) => account.id === accountId)
        ? true
        : null,
    signInToCodex: async (_attempt, onProgress) => {
      onProgress("started");
      onProgress("browser_opened");
      return "failed";
    },
    cancelCodexSignIn: async () => {},
    harnessCatalog: async () =>
      seed.catalog ??
      harnesses.map(({ id, name, mark_id }) => ({
        id,
        name,
        mark_id: mark_id ?? id,
        supports_profiles: id === "codex",
        editing_agent_aliases:
          id === "claude-code" ? ["claude", id, "claude code"] : [id],
        unattended: {
          commands: id === "codex" ? "off_or_any" : "allowlist_or_any",
          reads: id === "codex" ? "requires_commands" : "independent",
          edits_in_step_folder_only: id === "codex",
          tool_note:
            id === "codex"
              ? "With Run commands on, Codex can read any file you can. Your global AGENTS.md, personal skills and “always allow” rules still apply."
              : "Claude Code may still run shell commands that only read in the step’s folder, such as listing it or printing a file there, with “Read files” and “Run commands” off. ticketd cannot switch that off.",
          native_turn_limit: id !== "codex",
        },
        permissions: (
          HARNESS_OPTIONS.find((entry) => entry.harness_id === id)?.permission
            ?.options ?? []
        ).map((choice) => ({
          id: choice.id,
          label: choice.label,
          description: choice.description ?? null,
          semantics: choice.permission ?? "own_settings",
          availability: "adapter",
          is_default: choice.is_default,
        })),
      })),
    async harnessOptions(harnessId) {
      return harnessOptionsSchema.parse(
        client.options.get(harnessId) ?? {
          harness_id: harnessId,
          models: [],
          unavailable: "It did not list its models.",
        },
      );
    },
    harnessSkills: async () => [],
    pickFolder: async () => client.nextFolder,
    listProjectFolders: async () => client.projectCheckouts,
    folderProject: async (path) => client.folderProjects.get(path) ?? null,
    worktreeBranchChoices: async () => null,
    worktreeFolders: async () => [],
    projectFolder: async (id) => client.projectFolders.get(id) ?? null,
    folderUse: async (path) =>
      [...chats.values()].filter((entry) => entry.chat.folder.path === path)
        .length,
    async createChat(input) {
      const key = JSON.stringify([
        input.harness_id,
        input.codex_account_id,
        input.folder,
        input.links.map(({ kind, id }) => [kind, id]),
        input.message,
        input.model,
        input.effort,
        input.permission,
      ]);
      const files = copyAttachments(input.attachments);
      const existing = requests.get(input.command_id);
      if (existing) {
        if (existing.key !== key || !matchesAttachments(existing.files, files))
          throw new ChatError(
            "failed",
            `Request ID was already used for different content: ${input.command_id}`,
          );
        return { chat_id: existing.id };
      }
      const harness = harnesses.find((item) => item.id === input.harness_id);
      const account = input.codex_account_id
        ? (await client.codexAccounts()).find(
            (item) => item.id === input.codex_account_id,
          )
        : undefined;
      if (input.codex_account_id && (!account || harness?.id !== "codex"))
        throw new ChatError("failed", "The Codex account is unavailable.");
      if (
        !harness ||
        (!harness.usable && !(account && harness.status === "not_signed_in"))
      )
        throw new ChatError("failed", "The harness is not ready.");
      if (
        input.attachments?.length &&
        !["codex", "claude-code", "antigravity"].includes(harness.id)
      )
        throw new ChatError(
          "failed",
          "This harness can't take Chat attachments.",
        );
      let id: string;
      do id = `chat-${(created += 1)}`;
      while (chats.has(id));
      const path = input.folder ?? `~/ticketd/chats/${id}`;
      store({
        chat: chatState({
          id,
          title:
            input.message.trim().slice(0, 60) ||
            input.attachments?.[0]?.name ||
            "Untitled Chat",
          harness: { id: harness.id, name: harness.name },
          ...(account && { codex_account: account }),
          folder: {
            path,
            name: path.split("/").at(-1) ?? path,
            managed: input.folder === null,
          },
          links: (seed.records ?? []).filter((record) =>
            input.links.some(
              (link) => link.kind === record.kind && link.id === record.id,
            ),
          ),
        }),
      });
      try {
        commit(
          get(id),
          () => startTurn(id, input.message, files),
          () => {
            requests.set(input.command_id, { id, key, files });
            client.created.push(input);
          },
        );
      } catch (error) {
        chats.delete(id);
        throw error;
      }
      return { chat_id: id };
    },
    async branchFromMessage(input) {
      const source = get(input.source_chat_id);
      if (source.chat.harness.id === "antigravity") {
        throw new ChatError(
          "failed",
          "Antigravity does not support branching from an earlier message yet.",
        );
      }
      const sourceMsg = source.items.find(
        (item): item is Extract<TranscriptItem, { kind: "user" }> =>
          item.kind === "user" && item.id === input.message_id,
      );
      if (!sourceMsg) {
        throw new ChatError(
          "failed",
          "This message can't be edited in a new Chat.",
        );
      }
      if (
        source.chat.editable_message_ids &&
        !source.chat.editable_message_ids.includes(input.message_id)
      ) {
        throw new ChatError(
          "failed",
          "This message can't be edited in a new Chat.",
        );
      }
      const keptFiles: ChatAttachmentInput[] = (
        input.source_attachment_ids ?? []
      ).flatMap((attId) => {
        const found = sourceMsg.attachments?.find((file) => file.id === attId);
        return found
          ? [{ name: found.name, dataUrl: "data:text/plain;base64," }]
          : [];
      });
      const files = [...keptFiles, ...copyAttachments(input.attachments)];
      let id: string;
      do id = `chat-${(created += 1)}`;
      while (chats.has(id));
      const mergedLinks = [...source.chat.links];
      for (const link of input.links ?? []) {
        const record = (seed.records ?? []).find(
          (item) => item.kind === link.kind && item.id === link.id,
        );
        if (
          record &&
          !mergedLinks.some(
            (existing) =>
              existing.kind === record.kind && existing.id === record.id,
          )
        ) {
          mergedLinks.push(record);
        }
      }
      store({
        chat: chatState({
          id,
          title:
            input.message.trim().slice(0, 60) ||
            files[0]?.name ||
            "Untitled Chat",
          harness: source.chat.harness,
          ...(source.chat.codex_account && {
            codex_account: source.chat.codex_account,
          }),
          folder: source.chat.folder,
          links: mergedLinks,
          continued_from: {
            chat_id: source.chat.id,
            title: source.chat.title,
            message_id: sourceMsg.id,
            retention: source.chat.retention,
            available: source.chat.retention !== "trashed",
          },
        }),
      });
      commit(get(id), () => {
        startTurn(id, input.message, files);
        const branched = get(id);
        const firstUser = branched.items.find((item) => item.kind === "user");
        if (firstUser && firstUser.kind === "user") {
          firstUser.note = {
            kind: "branched_files_changed",
            sub_agents: [],
            background_tasks: [],
            text: "Note from ticketd: This Chat continues from an earlier message in another Chat. Files in the working folder may have changed since then.",
          };
        }
      });
      return { chat_id: id };
    },
    ...handovers,
    async openChat(id, _signal, history) {
      const entry = get(id);
      // Opening a Chat any way marks it seen.
      marked.delete(id);
      if (entry.chat.unseen) patch(id, { unseen: false });
      const start =
        history === undefined
          ? Math.max(0, entry.items.length - 200)
          : Math.max(0, history.start - 1);
      return chatSnapshotSchema.parse(
        structuredClone({
          chat: reportedChat(entry.chat),
          items: entry.items.slice(start),
          earlier: start > 0,
          history_start: entry.items.length === 0 ? null : start + 1,
          cursor: entry.seq,
        }),
      );
    },
    async loadEarlier(id, before, signal) {
      await Promise.resolve();
      const deliver = pageFeeds.get(signal);
      if (!deliver) throw new Error("This Chat view has closed.");
      deliver(id, before);
    },
    subscribe(id, cursor, listener, signal) {
      const entry = get(id);
      const kept = entry.log.filter((change) => change.seq > cursor);
      // The log no longer reaches back to the cursor: only a snapshot is truthful.
      const replay: ChatChange[] =
        kept.length < entry.seq - cursor
          ? [{ seq: entry.seq, kind: "resync" }]
          : kept;
      let pages = 0;
      let received = cursor;
      const forward = (change: ChatChange) => {
        received = change.seq;
        listener({ ...change, seq: change.seq + pages });
      };
      const registration = Symbol();
      const current = () => entry.listeners.get(forward) === registration;
      entry.listeners.set(forward, registration);
      if (signal)
        pageFeeds.set(signal, (chatId, before) => {
          if (chatId !== id) throw new Error("This Chat view has closed.");
          const start = Math.max(0, before - 1 - 200);
          notify(listener, {
            kind: "history",
            seq: received + ++pages,
            items: structuredClone(entry.items.slice(start, before - 1)),
            earlier: start > 0,
            history_start: start + 1,
          });
        });
      const deliver = () => {
        for (const change of replay) {
          if (!current()) break;
          notify(forward, change);
        }
      };
      // Replay before any live changes that its listeners create.
      if (notifications.length) deliver();
      else enqueueNotification(deliver);
      return () => {
        if (signal) pageFeeds.delete(signal);
        if (current()) entry.listeners.delete(forward);
      };
    },
    send: (id, text, links = [], files, edit) =>
      saveDraft(send, id, text, links, files, edit),
    captureAttachment: (file) => captureChatAttachment(file, 100 * 1024 * 1024),
    onDroppedFiles: () => () => {},
    captureDroppedFile: () =>
      Promise.reject(
        new ChatError("failed", "A native file drop is unavailable."),
      ),
    attachmentPreview: async () => ({ kind: "unsupported" }),
    readStepPicture: async () => new Uint8Array(),
    turnScreenshots: async () => null,
    compareStepPictures: async () => null,
    listStepPictures: async (chatId) =>
      (chats.get(chatId)?.items ?? []).flatMap((item) =>
        item.kind === "steps"
          ? item.steps.flatMap((step) =>
              (step.pictures ?? [])
                .filter(({ width, height }) => width && height)
                .map(({ id }) => id),
            )
          : [],
      ),
    readLocalImage: async () => {
      throw new ChatError("gone", "The image could not be found.");
    },
    hasLocalFile: async () => false,
    previewLocalFile: async () => ({ kind: "unsupported" }),
    checkFileCommentRevision: async () => {},
    validateLineComments: async (_id, _comments, recipient) =>
      recipient ?? null,
    previewArchiveEntry: async () => ({ kind: "unsupported" }),
    refreshFile: async () => null,
    closeFilePreview: async () => {},
    openRecording: async () => {
      throw new Error("Recording preview is unavailable.");
    },
    closeRecording: async () => {},
    previewClickedFile: async () => ({ kind: "unsupported" }),
    fileDiff: async (_id, path) => ({ path, binary: false, hunks: [] }),
    turnChanges: async () => ({ files: [], commands: [], incomplete: false }),
    ticketCommitChanges: async () => ({
      files: [],
      commands: [],
      incomplete: false,
    }),
    async exportAttachment() {},
    queue: (id, text, links = [], files, edit) =>
      saveDraft(queue, id, text, links, files, edit),
    ticketAgents: async (ticketId) => ticketAgents.get(ticketId) ?? [],
    async dismissTicketWork(id) {
      for (const [ticketId, agents] of ticketAgents)
        ticketAgents.set(
          ticketId,
          agents.filter((agent) => agent.work?.id !== id),
        );
    },
    linkedTo: async (link) => {
      const direct = [...chats.values()]
        .filter(
          (entry) =>
            entry.chat.retention !== "trashed" &&
            entry.chat.links.some(
              (item) => item.kind === link.kind && item.id === link.id,
            ),
        )
        .map(summary);
      const subRows: ChatSummary[] = [];
      if (link.kind === "ticket") {
        const pushSubAgent = (
          entry: Stored,
          agent: ChatState["sub_agents"][number],
        ) => {
          const agentKey = agent.native_id ?? agent.id;
          if (
            suppressedSubAgentLinks.has(
              `${entry.chat.id}:${agentKey}:${link.id}`,
            )
          )
            return;
          const parent = summary(entry);
          const pending = entry.items.find(
            (it): it is Extract<TranscriptItem, { kind: "request" }> =>
              it.kind === "request" &&
              it.state === "pending" &&
              it.owner === agent.id,
          );
          const subStatus: ChatSummary["status"] =
            agent.status === "running"
              ? pending
                ? {
                    rank: pending.request,
                    unseen: false,
                    word:
                      pending.request === "approval"
                        ? "Approval needed"
                        : "Question",
                    label:
                      pending.request === "approval"
                        ? "Approval needed"
                        : "Question",
                  }
                : {
                    rank: "working",
                    unseen: false,
                    word: "Working",
                    label: "Working",
                  }
              : {
                  rank: "idle",
                  unseen: false,
                  word:
                    agent.status === "completed"
                      ? "Completed"
                      : agent.status === "failed"
                        ? "Failed"
                        : agent.status === "stopped"
                          ? "Stopped"
                          : "Contact lost",
                  label:
                    agent.status === "completed"
                      ? "Completed"
                      : agent.status === "failed"
                        ? "Failed"
                        : agent.status === "stopped"
                          ? "Stopped"
                          : "Contact lost",
                };
          subRows.push(
            chatSummarySchema.parse({
              ...parent,
              turn_running: false,
              tracked_main_turn: false,
              legacy_ticket_request: null,
              interruption: null,
              problem: null,
              problem_past: false,
              activity:
                agent.status === "running"
                  ? pending
                    ? "waiting"
                    : "working"
                  : "idle",
              needs_you: agent.status === "running" && Boolean(pending),
              updated_at:
                agent.ended_at ?? agent.started_at ?? parent.updated_at,
              status: subStatus,
              sub_agent: {
                id: agent.id,
                title: agent.title,
                status: agent.status,
              },
            }),
          );
        };
        for (const entry of chats.values()) {
          if (entry.chat.retention === "trashed") continue;
          for (const agent of entry.chat.sub_agents) {
            if (agent.linked_tickets?.some((t) => t.id === link.id)) {
              pushSubAgent(entry, agent);
            }
          }
        }
      }
      const seen = new Set<string>();
      const order = rankSchema.options;
      const compareCodepoint = (a: string, b: string) =>
        a < b ? -1 : a > b ? 1 : 0;
      return [...direct, ...subRows]
        .filter((row) => {
          const key = `${row.id}\0${row.sub_agent?.id ?? ""}`;
          if (seen.has(key)) return false;
          seen.add(key);
          return true;
        })
        .sort(
          (a, b) =>
            order.indexOf(a.status.rank) - order.indexOf(b.status.rank) ||
            b.updated_at.localeCompare(a.updated_at) ||
            compareCodepoint(a.id, b.id) ||
            (a.sub_agent ? 1 : 0) - (b.sub_agent ? 1 : 0) ||
            compareCodepoint(a.sub_agent?.id ?? "", b.sub_agent?.id ?? ""),
        );
    },
    folderFiles: async (_folder, query) =>
      (seed.files ?? []).filter((file) =>
        file.path.toLowerCase().includes(query.trim().toLowerCase()),
      ),
    async removeQueued(id, queuedId) {
      removeQueued(id, queuedId);
    },
    async reorderQueued(id, expectedOrder, order) {
      const chat = get(id).chat;
      const queue = new Map(chat.queue.map((message) => [message.id, message]));
      const current = [...queue.keys()];
      if (
        current.length === order.length &&
        current.every((key, index) => key === order[index])
      )
        return;
      if (
        chat.retention === "trashed" ||
        current.length !== expectedOrder.length ||
        current.some((key, index) => key !== expectedOrder[index])
      )
        throw new ChatError(
          "stale",
          "The Chat queue changed; refresh it before reordering.",
        );
      if (
        order.length !== queue.size ||
        new Set(order).size !== queue.size ||
        order.some((key) => !queue.has(key))
      )
        throw new ChatError(
          "failed",
          "The new order must include each queued message once.",
        );
      patch(id, { queue: order.map((key) => queue.get(key)!) });
    },
    async editQueued(id, queuedId) {
      const entry = get(id);
      const queued = [...entry.chat.queue, ...(entry.chat.held ?? [])].find(
        (item) => item.id === queuedId,
      );
      if (!queued)
        throw new ChatError("stale", "This message is no longer queued.");
      const attachments = filesForQueued(entry, queued).map((file) => ({
        ...file,
      }));
      return { text: queued.text, attachments };
    },
    async checkQueueEdits(id, saves, removals) {
      return {
        saved: saves.filter((commandId) => {
          const receipt = savedQueueEdits.get(commandId);
          return receipt?.id === id && receipt.saved;
        }),
        removed: removals.filter(
          (queuedId) =>
            !get(id).chat.queue.some(
              (item) => item.id === queuedId && item.editing,
            ),
        ),
      };
    },
    async confirmQueueEdit(id, queuedId, transferId) {
      const previous = queueEdits.get(transferId);
      if (previous) return previous.id === id && previous.queuedId === queuedId;
      const { queue, held } = get(id).chat;
      if (![...queue, ...(held ?? [])].some((item) => item.id === queuedId))
        return false;
      queueEdits.set(transferId, { id, queuedId });
      patch(id, {
        held: held?.map((item) =>
          item.id === queuedId ? { ...item, editing: true } : item,
        ),
        queue: get(id).chat.queue.map((item) =>
          item.id === queuedId ? { ...item, editing: true } : item,
        ),
      });
      return true;
    },
    async resumeQueue(id) {
      const entry = get(id);
      const { chat } = entry;
      if (chat.retention === "trashed")
        throw new ChatError("failed", "This Chat is in Trash.");
      if (chat.handover) throw heldError();
      const next = turnRuns(chat)
        ? undefined
        : chat.queue.find((item) => !item.editing);
      const files = next && filesForQueued(entry, next);
      commit(entry, () => {
        patch(id, { queue_paused: false });
        if (next) {
          startTurn(id, next.text, files);
          removeQueued(id, next.id);
        }
      });
    },
    async sendQueuedNow(id, queuedId) {
      const entry = get(id);
      const { chat } = entry;
      if (chat.handover) throw heldError();
      const queued = chat.queue.find(
        (item) => item.id === queuedId && !item.editing,
      );
      if (!queued)
        throw new ChatError("stale", "This message is no longer queued.");
      if (
        turnRuns(chat) &&
        !canSteer(
          reportedChat(chat),
          queued.attachments?.some((file) =>
            file.media_type.startsWith("image/"),
          ),
        )
      )
        throw new ChatError(
          "failed",
          "the Chat is working; try again when it has finished",
        );
      const files = filesForQueued(entry, queued);
      commit(entry, () => {
        send(id, queued.text, files);
        removeQueued(id, queuedId);
      });
    },
    async stop(id) {
      const entry = get(id);
      // Stop ends every running background task with the turn, or alone at rest.
      const endTasks = () =>
        patch(id, {
          background_tasks: entry.chat.background_tasks.map((one) =>
            one.state === "running"
              ? {
                  ...one,
                  state: "stopped",
                  stopped_by: "person",
                  ended_at: new Date().toISOString(),
                  stoppable: false,
                }
              : one,
          ),
        });
      if (!live(entry.chat)) {
        if (entry.chat.background_tasks.some((one) => one.state === "running"))
          commit(entry, endTasks);
        if (entry.chat.continue_at != null) patch(id, { continue_at: null });
        return;
      }
      commit(entry, () => {
        if (entry.chat.continue_at != null) patch(id, { continue_at: null });
        endTasks();
        const agents = runningAgents(id);
        if (entry.chat.turn_running === false) {
          // Only sub-agents run: Stop all ends them and says so below the reply.
          stopAgents(id, agents);
          push(id, {
            id: nextId("marker"),
            at: now,
            kind: "marker",
            reason: "sub_agents_stopped",
            count: Math.max(1, agents.length),
          });
          restIfQuiet(id);
        } else {
          stopAgents(id, agents);
          halt(id, "stopped");
        }
      });
      // Stop means stop: a message that waits for this Turn now waits for a click.
      handovers.turnEnded(id, true);
    },
    async stopSubAgent(id, subAgent) {
      const entry = get(id);
      const record = entry.chat.sub_agents.find((one) => one.id === subAgent);
      if (record?.status !== "running")
        throw new ChatError("stale", "That sub-agent is no longer running.");
      commit(entry, () => {
        stopAgents(id, [subAgent]);
        // Its own background tasks stop with it; the Main Chat's and others' go on.
        stopTasks(id, (task) => task.owner === subAgent);
        restIfQuiet(id);
      });
    },
    async stopBackgroundTask(id, taskId) {
      const entry = get(id);
      const task = entry.chat.background_tasks.find((one) => one.id === taskId);
      if (task?.state !== "running")
        throw new ChatError("stale", "That task is no longer running.");
      if (!task.stoppable)
        throw new ChatError("failed", "This harness can't stop one task.");
      const at = new Date().toISOString();
      commit(entry, () => {
        patch(id, {
          background_tasks: entry.chat.background_tasks.map((one) =>
            one.id === taskId
              ? {
                  ...one,
                  state: "stopped",
                  stopped_by: "person",
                  ended_at: at,
                  stoppable: false,
                }
              : one,
          ),
        });
        restIfQuiet(id);
      });
    },
    async backgroundTaskOutput(id, taskId, offset = 0) {
      const task = get(id).chat.background_tasks.find(
        (one) => one.id === taskId,
      );
      if (!task) throw new ChatError("stale", "That task no longer exists.");
      const bytes = new TextEncoder().encode(
        client.taskOutputs.get(`${id}/${taskId}`) ?? "",
      );
      const from = Math.min(Math.max(0, offset), bytes.length);
      return {
        text: new TextDecoder().decode(bytes.slice(from)),
        offset: from,
        next_offset: bytes.length,
        size: bytes.length,
        truncated: false,
        complete: task.state !== "running",
      };
    },
    async sendSubAgent() {
      throw new ChatError("failed", "This sub-agent does not accept messages.");
    },
    async answer(id, requestId, answer) {
      const request = get(id).items.find((item) => item.id === requestId);
      if (request?.kind !== "request" || request.state !== "pending")
        throw new ChatError(
          "stale",
          "This request is no longer waiting for an answer.",
        );
      const option =
        "option_id" in answer
          ? request.options.find((item) => item.id === answer.option_id)
          : undefined;
      for (const [ticket, agents] of ticketAgents) {
        if (
          !agents.some(
            (agent) =>
              agent.chat_id === id && agent[request.request]?.id === requestId,
          )
        )
          continue;
        ticketAgents.set(
          ticket,
          agents.map((agent) =>
            agent.chat_id === id && agent[request.request]?.id === requestId
              ? { ...agent, [request.request]: null }
              : agent,
          ),
        );
      }
      push(id, {
        ...request,
        state: "answered",
        outcome: option ? `You chose "${option.label}"` : "You answered",
        // As the host: an approval's decision is told on its step.
        folded: request.request === "approval",
        ...(request.request === "question" && {
          answer:
            option?.label ??
            ("text" in answer
              ? answer.text
              : "answers" in answer
                ? answer.answers
                    .map((part) => part.values.join(", "))
                    .join("\n")
                : ""),
        }),
        resolved_at: now,
      });
      patch(id, { activity: "working" });
    },
    async resolveUncertain(id, messageId, decision) {
      const message = get(id).items.find((item) => item.id === messageId);
      if (message?.kind !== "user" || message.delivery !== "uncertain")
        throw new ChatError("stale", "That message is no longer in doubt.");
      if (decision === "discard") {
        // Set aside: it stays in the transcript, still not confirmed.
        push(id, { ...message, delivery: "set_aside" });
        patch(id, { activity: "idle", problem: null });
      } else {
        push(id, { ...message, delivery: "delivered" });
        patch(id, {
          activity: "working",
          problem: null,
          doing: { label: "Working", since: now },
        });
      }
    },
    async checkAgain(id) {
      const { chat } = get(id);
      const harness = harnesses.find((item) => item.id === chat.harness.id);
      if (harness?.usable) patch(id, { activity: "idle", problem: null });
    },
    async scheduleContinue(id, continueAt) {
      const entry = get(id);
      if (entry.chat.retention === "trashed")
        throw new ChatError("failed", "This Chat is in Trash.");
      const parsed = Date.parse(continueAt);
      if (Number.isNaN(parsed))
        throw new ChatError("failed", "The reset time could not be read.");
      if (parsed <= Date.now())
        throw new ChatError("failed", "That reset time has already passed.");
      patch(id, { continue_at: new Date(parsed).toISOString() });
    },
    async cancelContinue(id) {
      patch(id, { continue_at: null });
    },
    async setFolder(id, path) {
      const { chat } = get(id);
      patch(id, {
        folder: {
          ...chat.folder,
          path,
          name: path.split("/").at(-1) ?? path,
          managed: false,
          missing: false,
        },
        problem:
          chat.problem?.kind === "folder_missing"
            ? null
            : (chat.problem ?? null),
        activity: "idle",
      });
    },
    async rename(id, draft) {
      const title = validateChatTitle(draft);
      if (title.error !== null) throw new ChatError("failed", title.error);
      if (get(id).chat.retention === "trashed")
        throw new ChatError(
          "failed",
          "Restore the Chat from Trash before renaming it.",
        );
      patch(id, { title: title.title });
    },
    archive: async (id) => patch(id, { retention: "archived" }),
    unarchive: async (id) => patch(id, { retention: "active" }),
    async trash(id) {
      const entry = get(id);
      commit(entry, () => {
        // Trash stops running background tasks first, with the Chat idle or not.
        stopTasks(id, () => true, { reason: "trashed" });
        if (live(entry.chat)) halt(id, "stopped");
        patch(id, { retention: "trashed", continue_at: null });
      });
    },
    // Restoring changes where the Chat is listed and nothing else.
    restore: async (id) => patch(id, { retention: "active" }),
    async searchRecords(query) {
      const needle = query.trim().toLowerCase();
      // As the desktop client does: an exact reference leads, then names.
      const exact = (record: LinkedRecord) =>
        record.kind === "ticket" && record.reference.toLowerCase() === needle;
      const records = seed.records ?? [];
      return [
        ...records.filter(exact),
        ...records.filter(
          (record) =>
            !exact(record) && record.title.toLowerCase().includes(needle),
        ),
      ];
    },
    async addLink(id, link) {
      const record = (seed.records ?? []).find(
        (item) => item.kind === link.kind && item.id === link.id,
      );
      const { links } = get(id).chat;
      if (record && !links.some((item) => item.id === record.id))
        patch(id, { links: [...links, record] });
    },
    async removeLink(id, link) {
      patch(id, {
        links: get(id).chat.links.filter(
          (item) => !(item.kind === link.kind && item.id === link.id),
        ),
      });
    },
    async setSubAgentTicketLink(chatId, subAgentId, ticketId, present) {
      const entry = get(chatId);
      const matchesAgent = (agent: ChatState["sub_agents"][number]) =>
        (agent.native_id ?? agent.id) === subAgentId || agent.id === subAgentId;
      const target = entry.chat.sub_agents.find(matchesAgent);
      if (!target) {
        throw new ChatError(
          "failed",
          `No sub-agent ${subAgentId} in Chat ${chatId}.`,
        );
      }
      const agentKey = target.native_id ?? target.id;
      const suppressionKey = `${chatId}:${agentKey}:${ticketId}`;
      for (const ticket of target.linked_tickets ?? []) {
        knownSubAgentTickets.set(ticket.id, ticket);
      }
      if (!present) {
        suppressedSubAgentLinks.add(suppressionKey);
        patch(chatId, {
          sub_agents: entry.chat.sub_agents.map((agent) =>
            matchesAgent(agent)
              ? {
                  ...agent,
                  linked_tickets: (agent.linked_tickets ?? []).filter(
                    (ticket) => ticket.id !== ticketId,
                  ),
                }
              : agent,
          ),
        });
        return;
      }
      suppressedSubAgentLinks.delete(suppressionKey);
      const seededRecord = (seed.records ?? []).find(
        (record): record is Extract<LinkedRecord, { kind: "ticket" }> =>
          record.kind === "ticket" && record.id === ticketId,
      );
      const ticket: SubAgentLinkedTicket | undefined =
        knownSubAgentTickets.get(ticketId) ??
        (seededRecord && {
          id: seededRecord.id,
          reference: seededRecord.reference,
          title: seededRecord.title,
          status: seededRecord.status,
          trashed: false,
        });
      if (!ticket) return;
      patch(chatId, {
        sub_agents: entry.chat.sub_agents.map((agent) => {
          if (!matchesAgent(agent)) return agent;
          const existing = agent.linked_tickets ?? [];
          if (existing.some((item) => item.id === ticketId)) return agent;
          return { ...agent, linked_tickets: [...existing, ticket] };
        }),
      });
    },
    async resume(id, history) {
      const messages = get(id).items.filter(
        (item) => item.kind === "user" || item.kind === "response",
      );
      push(id, {
        id: nextId("session"),
        at: now,
        kind: "session",
        history: history.kind,
        count:
          history.kind === "none"
            ? 0
            : history.kind === "picked"
              ? history.ids.length
              : history.kind === "last_messages"
                ? Math.min(history.count, messages.length)
                : history.kind === "all"
                  ? messages.length
                  : 1,
      });
      patch(id, { activity: "idle", problem: null });
    },
    async changeSetting(id, setting, value) {
      const current = get(id).chat.settings?.[setting];
      if (
        !current?.options.some(
          (option) => option.id === value && option.allowed,
        )
      )
        return { value, state: "refused", reason: "not one of its choices" };
      const change = {
        value,
        state: live(get(id).chat) ? "held" : "applied",
      } as const;
      patch(id, {
        settings: {
          ...get(id).chat.settings,
          [setting]: {
            ...current,
            ...(change.state === "applied" && { current: value }),
            change,
          },
        },
      });
      return change;
    },
    async stepOutput(id, toolId) {
      get(id);
      return seed.outputs?.[toolId] ?? null;
    },
    async openFolder(id) {
      client.openedFiles.push(get(id).chat.folder.path);
    },
    async gitStatus(id) {
      const entry = get(id);
      const branch = entry.chat.folder.branch;
      const base: ChatGitStatus =
        !branch || entry.chat.folder.missing
          ? {
              is_git_repo: false,
              branch: null,
              detached: false,
              ahead: 0,
              behind: 0,
              dirty_count: 0,
              staged_count: 0,
              dirty_added: 0,
              dirty_removed: 0,
              pr_url: null,
            }
          : {
              is_git_repo: true,
              branch: branch.name ?? null,
              detached: branch.kind === "detached",
              ahead: 0,
              behind: 0,
              dirty_count: 0,
              staged_count: 0,
              dirty_added: 0,
              dirty_removed: 0,
              pr_url:
                branch.name && branch.kind !== "detached"
                  ? `https://github.com/example/repo/compare/${encodeURIComponent(branch.name)}?expand=1`
                  : null,
            };
      const override = gitOverrides.get(id);
      if (!override) return base;
      const impliedRepo =
        override.is_git_repo === undefined &&
        (override.branch !== undefined ||
          override.ahead !== undefined ||
          override.behind !== undefined ||
          override.dirty_count !== undefined ||
          override.dirty_added !== undefined ||
          override.dirty_removed !== undefined ||
          override.pr_url !== undefined);
      return chatGitStatusSchema.parse({
        ...base,
        ...override,
        ...(impliedRepo ? { is_git_repo: true } : {}),
      });
    },
    async gitCommit(id, message) {
      const trimmed = message.trim();
      if (!trimmed) {
        throw new ChatError("failed", "Commit message cannot be empty.");
      }
      const status = await client.gitStatus(id);
      if (!status.is_git_repo) {
        throw new ChatError("failed", "This folder is not a Git repository.");
      }
      if (status.dirty_count === 0) {
        throw new ChatError("failed", "There are no changes to commit.");
      }
      gitCommitSeq += 1;
      const suffix = gitCommitSeq.toString(16).padStart(7, "0");
      const shortSha = `a4f${suffix}`.slice(0, 7);
      const sha = `${shortSha}${"0".repeat(33)}`;
      const entry = get(id);
      const filesItem = [...entry.items]
        .reverse()
        .find((item): item is Extract<TranscriptItem, { kind: "files" }> => {
          return item.kind === "files";
        });
      const added =
        filesItem?.files.reduce(
          (sum, file) => sum + (file.added_lines ?? 0),
          0,
        ) ?? 0;
      const removed =
        filesItem?.files.reduce(
          (sum, file) => sum + (file.removed_lines ?? 0),
          0,
        ) ?? 0;
      const nextStatus: ChatGitStatus = {
        ...status,
        ahead: status.ahead + 1,
        dirty_count: 0,
        staged_count: 0,
        dirty_added: 0,
        dirty_removed: 0,
      };
      gitOverrides.set(id, nextStatus);
      client.gitCommits.push({ chatId: id, message: trimmed });
      const summaryLine = trimmed.split(/\r?\n/, 1)[0] ?? trimmed;
      return chatGitCommitResultSchema.parse({
        sha,
        short_sha: shortSha,
        summary: summaryLine,
        files_changed: status.dirty_count,
        added,
        removed,
        status: nextStatus,
      } satisfies ChatGitCommitResult);
    },
    async gitOpenPr(id, branch) {
      const status = await client.gitStatus(id);
      if (!status.is_git_repo) {
        throw new ChatError("failed", "This folder is not a Git repository.");
      }
      let url = status.pr_url;
      if (branch && url && url.includes("/compare/")) {
        url = url.replace(
          /\/compare\/[^?]+/,
          `/compare/${encodeURIComponent(branch)}`,
        );
      }
      if (!url || !url.startsWith("https://")) {
        throw new ChatError(
          "failed",
          "No hosted pull request URL is available for this repository.",
        );
      }
      client.openedPrUrls.push(url);
      return url;
    },
    async openFile(id, path) {
      // As the host: only inside the Chat's folder, relative or absolute.
      const folder = get(id).chat.folder.path.replace(/\/+$/, "");
      const inside = path.startsWith("/")
        ? path.startsWith(`${folder}/`)
        : !path.split("/").includes("..");
      if (!inside)
        throw new ChatError(
          "failed",
          "That file is outside the Chat's folder.",
        );
      if (seed.goneFiles?.includes(path))
        throw new ChatError(
          "gone",
          `${path.split("/").at(-1)} is no longer in this folder.`,
        );
      client.openedFiles.push(path);
    },
    async saveAsDocument(id, itemId, title, selection) {
      const items = get(id).items;
      if (selection.kind === "response") {
        const ids =
          selection.sourceIds && selection.sourceIds.length > 0
            ? selection.sourceIds
            : [itemId];
        if (ids[0] !== itemId || new Set(ids).size !== ids.length)
          throw new ChatError(
            "document_source_not_saved",
            "Wait for Chat history to save.",
          );
        let assembled = "";
        let previousIndex = -1;
        let previousTurn: string | null | undefined;
        for (const sourceId of ids) {
          const index = items.findIndex((item) => item.id === sourceId);
          const item = index >= 0 ? items[index] : undefined;
          if (
            item?.kind !== "response" ||
            item.state !== "complete" ||
            index <= previousIndex ||
            (previousTurn != null && item.turn_id !== previousTurn)
          )
            throw new ChatError(
              "document_source_not_saved",
              "Wait for Chat history to save.",
            );
          assembled = joinResponseText(assembled, item.text);
          previousIndex = index;
          previousTurn = item.turn_id;
        }
        if (assembled !== selection.text)
          throw new ChatError(
            "document_source_not_saved",
            "Wait for Chat history to save.",
          );
      } else {
        const item = items.find((item) => item.id === itemId);
        if (
          item?.kind !== "plan" ||
          planChecklist(item) !== planChecklist(selection)
        )
          throw new ChatError(
            "document_source_not_saved",
            "Wait for Chat history to save.",
          );
      }
      client.savedDocuments.push(title);
      return `document-${client.savedDocuments.length}`;
    },
    async suggestions(_folder, linked) {
      return (seed.suggestions ?? []).filter(
        (suggestion) =>
          suggestion.kind === "triage" ||
          !linked.includes(suggestion.ticket.id),
      );
    },
    markRead: async (id) => {
      marked.delete(id);
      patch(id, { unseen: false });
    },
    markUnread: async (id) => {
      marked.add(id);
      patch(id, { unseen: true });
    },
    // As the host: kept with the Chat for the next open, and announced to no view.
    async readThrough(id, itemId) {
      client.readThroughs.push(itemId);
      const entry = get(id);
      entry.chat = { ...entry.chat, read_through: itemId };
    },
    setMuted: async (id, muted) => patch(id, { muted }),
    setPinned: async (id, pinned) => patch(id, { pinned }),
    async setNotify(enabled) {
      client.notify = enabled;
    },
    onOpenRequested(listener) {
      openListeners.add(listener);
      return () => openListeners.delete(listener);
    },
    onQuitRequested(listener) {
      quitListeners.add(listener);
      return () => quitListeners.delete(listener);
    },
    async answerQuit(quit) {
      if (!quit) return;
      for (const entry of chats.values()) {
        stopTasks(entry.chat.id, () => true, { reason: "quit" });
        if (live(entry.chat)) halt(entry.chat.id, "quit");
      }
      client.quit = true;
    },
  };
  return client;
}
