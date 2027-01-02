import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { chatFailureCodes } from "@/lib/api/bridge-failure";
import type { BridgeCommand } from "@/lib/api/bridge-commands";
import { projectStatusRefSchema } from "@/lib/api/project-status-ref";
import { g, type GuardLike } from "@/lib/wire-guard";
import { chatOverviewSchema } from "@/features/chats/chat-overview";
import { ticketAgentsSchema } from "@/features/chats/ticket-agents";
import {
  ChatError,
  openRequestSchema,
  retentionSchema,
  stoppingSchema,
} from "@/features/chats/client-core";
import type {
  AttentionChats,
  ChatClient,
  HarnessInfo,
} from "@/features/chats/client";

/**
 * What the client needs from the desktop shell. Tests supply their own, so the
 * client's validation and feed handling run without a window.
 */
export type HostBridge = {
  invoke(
    command: BridgeCommand,
    args?: Record<string, unknown>,
  ): Promise<unknown>;
  /** Resolves to a function that stops listening. */
  listen(
    event: string,
    handler: (payload: unknown) => void,
  ): Promise<() => void>;
  /** A value to pass as a command argument; the backend sends messages to it. */
  channel(onMessage: (message: unknown) => void): unknown;
  pickFolder(): Promise<string | null>;
  saveFile(name: string): Promise<string | null>;
};

export function tauriBridge(): HostBridge {
  return {
    invoke,
    listen: (event, handler) =>
      listen<unknown>(event, (message) => handler(message.payload)),
    channel(onMessage) {
      const channel = new Channel<unknown>();
      channel.onmessage = onMessage;
      return channel;
    },
    async pickFolder() {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({ directory: true, multiple: false });
      return typeof picked === "string" ? picked : null;
    },
    async saveFile(name) {
      const { save } = await import("@tauri-apps/plugin-dialog");
      return save({ title: "Save Chat attachment", defaultPath: name });
    },
  };
}

const bootFailureSchema = g.object({
  code: g.union([
    g.enum(chatFailureCodes),
    g.string().transform(() => "unrecognized" as const),
  ]),
  message: g.string(),
  prepared_worktree: g.object({ id: g.uuid(), path: g.string() }).optional(),
});

const bootGoneSchema = g.enum(["trashed", "deleted"]);

const bootRecordChangeSchema = g.discriminatedUnion("kind", [
  g.object({
    kind: g.literal("status"),
    reference: g.string(),
    title: g.string(),
    from: g.string(),
    to: g.string(),
    from_project_status: projectStatusRefSchema.optional(),
    to_project_status: projectStatusRefSchema.optional(),
    gone: bootGoneSchema.nullish(),
  }),
  g.object({
    kind: g.literal("update"),
    reference: g.string(),
    excerpt: g.string(),
    gone: bootGoneSchema.nullish(),
  }),
  g.object({
    kind: g.literal("document"),
    document_id: g.string(),
    title: g.string(),
    gone: bootGoneSchema.nullish(),
  }),
  g.object({
    kind: g.literal("notes_added"),
    board_id: g.string(),
    note_ids: g.array(g.string()),
    beside: g.boolean(),
    gone: bootGoneSchema.nullish(),
  }),
  g.object({
    kind: g.literal("notes_rewritten"),
    board_id: g.string(),
    notes: g.array(
      g.object({
        id: g.string(),
        before: g.string(),
        after: g.string(),
        mark: g.object({
          author: g.string().nullable(),
          chat_id: g.string().nullable(),
        }),
      }),
    ),
    gone: bootGoneSchema.nullish(),
  }),
]);

const bootChatSummarySchema = g.object({
  id: g.string(),
  title: g.string(),
  harness_id: g.string().nullish(),
  harness_name: g.string(),
  folder_name: g.string().nullish(),
  model: g.string().nullish(),
  turn_running: g.boolean().optional(),
  tracked_main_turn: g.boolean().optional(),
  today_todo_id: g.string().optional(),
  today_answer: g
    .object({
      turn: g.string(),
      ended_at: g.string(),
      background_failed: g.boolean(),
    })
    .optional(),
  planning: g.boolean().optional(),
  handoff_waits: g.boolean().optional(),
  started_agent_name: g.string().nullish(),
  for_this_chat_only: g.boolean().optional(),
  first_ticket_title: g.string().nullish(),
  turn_started_at: g.string().nullish(),
  continue_at: g.string().nullish(),
  legacy_ticket_request: g.enum(["approval", "question"]).nullish(),
  first_ticket: g.string().nullish(),
  project: g.object({ id: g.string(), title: g.string() }).nullish(),
  tickets: g
    .array(g.object({ reference: g.string(), status: g.string() }))
    .default([]),
  retention: retentionSchema,
  activity: g.enum(["idle", "working", "waiting", "interrupted", "failed"]),
  needs_you: g.boolean(),
  problem: g
    .enum([
      "not_installed",
      "incompatible",
      "unavailable",
      "probe_failed",
      "not_signed_in",
      "not_subscription",
      "sign_in_unknown",
      "usage_limit",
      "sandbox_unavailable",
      "uncertain_delivery",
      "folder_missing",
      "history_lost",
      "session_in_use",
      "stop_unconfirmed",
      "failed",
    ])
    .nullish(),
  problem_past: g.boolean().nullish(),
  interruption: g.enum(["stopped", "quit", "unconfirmed"]).nullish(),
  first_change: bootRecordChangeSchema.nullish(),
  preview: g.string().nullish(),
  created_at: g.string(),
  updated_at: g.string(),
  status: g.object({
    rank: g.enum([
      "approval",
      "question",
      "blocked",
      "working",
      "failed",
      "monitoring",
      "done",
      "idle",
    ]),
    unseen: g.boolean(),
    word: g.string(),
    label: g.string().nullish(),
    detail: g.string().nullish(),
    attention_turn: g.string().optional(),
    can_continue: g.boolean().optional(),
  }),
  quiet_tasks: g.number().int().nonnegative().optional(),
  current_step: g.string().optional(),
  limit_resets_at: g.number().optional(),
  muted: g.boolean(),
  sub_agent: g
    .object({
      id: g.string(),
      title: g.string(),
      status: g.enum(["running", "completed", "failed", "stopped", "lost"]),
    })
    .optional(),
  pinned: g.boolean().optional(),
});

const bootAttentionChatsSchema = g.object({
  active: g.array(bootChatSummarySchema),
  archived: g.array(bootChatSummarySchema),
});

const bootHarnessInfoSchema = g.object({
  id: g.string(),
  name: g.string(),
  mark_id: g.string(),
  supports_profiles: g.boolean(),
  editing_agent_aliases: g.array(g.string()),
  unattended: g
    .object({
      commands: g.enum(["allowlist_or_any", "off_or_any"]),
      reads: g.enum(["independent", "requires_commands"]),
      edits_in_step_folder_only: g.boolean(),
      tool_note: g.string().nullable(),
      native_turn_limit: g.boolean(),
    })
    .nullable(),
  permissions: g.array(
    g.object({
      id: g.string(),
      label: g.string(),
      description: g.string().nullable(),
      semantics: g.enum([
        "own_settings",
        "ask",
        "accept_edits",
        "read_only",
        "full_access",
      ]),
      availability: g.enum(["adapter", "native"]),
      is_default: g.boolean(),
    }),
  ),
});

type RequiredChatClient = Required<ChatClient>;

type SyncSubscriptionKey = {
  [K in keyof ChatClient]-?: NonNullable<ChatClient[K]> extends (
    ...args: never[]
  ) => () => void
    ? K
    : never;
}[keyof ChatClient];

type AsyncChatMethodKey = {
  [K in keyof ChatClient]-?: NonNullable<ChatClient[K]> extends (
    ...args: never[]
  ) => Promise<unknown>
    ? K
    : never;
}[keyof ChatClient];

const LAZY_SYNC_SUBSCRIPTIONS = [
  "onHarnessSnapshot",
  "onHarnessReadiness",
  "onDroppedFiles",
] as const satisfies readonly SyncSubscriptionKey[];

const LAZY_ASYNC_METHODS = [
  "listChats",
  "harnesses",
  "harnessSnapshots",
  "refreshHarnessTarget",
  "trackCodexAccounts",
  "codexAccounts",
  "codexDefaultAccount",
  "setCodexDefaultAccount",
  "removeCodexAccount",
  "retryCodexCleanup",
  "pendingCodexCleanup",
  "codexAccountReady",
  "signInToCodex",
  "cancelCodexSignIn",
  "harnessOptions",
  "harnessSkills",
  "pickFolder",
  "listProjectFolders",
  "projectFolder",
  "folderProject",
  "worktreeBranchChoices",
  "worktreeFolders",
  "folderUse",
  "createChat",
  "branchFromMessage",
  "openChat",
  "loadEarlier",
  "send",
  "agents",
  "handoverChoices",
  "previewHandover",
  "sendHandover",
  "takeOverNow",
  "startHandover",
  "takeBackHandover",
  "checkHandover",
  "cancelHandover",
  "setAsideHandover",
  "stopHandoverWork",
  "handoverSent",
  "sendHeld",
  "readWaitingReply",
  "continueChat",
  "startTicketAgent",
  "previewContext",
  "captureAttachment",
  "captureDroppedFile",
  "attachmentPreview",
  "exportAttachment",
  "queue",
  "sharedNotes",
  "sentDesigns",
  "folderFiles",
  "removeQueued",
  "reorderQueued",
  "editQueued",
  "checkQueueEdits",
  "confirmQueueEdit",
  "resumeQueue",
  "sendQueuedNow",
  "stop",
  "stopSubAgent",
  "stopBackgroundTask",
  "backgroundTaskOutput",
  "sendSubAgent",
  "answer",
  "resolveUncertain",
  "checkAgain",
  "scheduleContinue",
  "cancelContinue",
  "setFolder",
  "rename",
  "archive",
  "unarchive",
  "trash",
  "restore",
  "searchRecords",
  "addLink",
  "removeLink",
  "setSubAgentTicketLink",
  "resume",
  "changeSetting",
  "openFile",
  "readLocalImage",
  "readStepPicture",
  "listStepPictures",
  "turnScreenshots",
  "compareStepPictures",
  "hasLocalFile",
  "previewLocalFile",
  "validateLineComments",
  "checkFileCommentRevision",
  "previewArchiveEntry",
  "refreshFile",
  "closeFilePreview",
  "openRecording",
  "closeRecording",
  "previewClickedFile",
  "fileDiff",
  "turnChanges",
  "ticketCommitChanges",
  "stepOutput",
  "openFolder",
  "gitStatus",
  "gitCommit",
  "gitOpenPr",
  "saveAsDocument",
  "suggestions",
  "markRead",
  "markUnread",
  "readThrough",
  "setMuted",
  "setPinned",
] as const satisfies readonly AsyncChatMethodKey[];

type LazySyncSubscriptionKey = (typeof LAZY_SYNC_SUBSCRIPTIONS)[number];
type LazyAsyncMethodKey = (typeof LAZY_ASYNC_METHODS)[number];
type EagerChatMethodKey = Exclude<
  keyof ChatClient,
  LazySyncSubscriptionKey | LazyAsyncMethodKey
>;

function buildLazySyncSubscriptions(
  getFullSync: () => ChatClient | null,
  loadFull: () => Promise<ChatClient>,
): Pick<RequiredChatClient, LazySyncSubscriptionKey> {
  const subs = {} as Pick<RequiredChatClient, LazySyncSubscriptionKey>;
  for (const prop of LAZY_SYNC_SUBSCRIPTIONS) {
    subs[prop] = ((...args: unknown[]) => {
      const sync = getFullSync();
      if (sync) {
        const fn = sync[prop] as
          ((...callArgs: unknown[]) => () => void) | undefined;
        return fn ? fn(...args) : () => {};
      }
      let cancelled = false;
      let unsubscribe: (() => void) | undefined;
      void loadFull().then(
        (full) => {
          if (cancelled) return;
          const fn = full[prop] as
            ((...callArgs: unknown[]) => () => void) | undefined;
          unsubscribe = fn?.(...args);
        },
        (error: unknown) => {
          console.error(`Failed to load chat client for ${prop}:`, error);
        },
      );
      return () => {
        cancelled = true;
        unsubscribe?.();
      };
    }) as never;
  }
  return subs;
}

function buildLazyAsyncMethods(
  getFullSync: () => ChatClient | null,
  loadFull: () => Promise<ChatClient>,
): Pick<RequiredChatClient, LazyAsyncMethodKey> {
  const methods = {} as Pick<RequiredChatClient, LazyAsyncMethodKey>;
  for (const prop of LAZY_ASYNC_METHODS) {
    methods[prop] = ((...args: unknown[]) => {
      const sync = getFullSync();
      if (sync) {
        const fn = sync[prop] as (...callArgs: unknown[]) => unknown;
        return fn(...args);
      }
      return loadFull().then((full) => {
        const fn = full[prop] as (...callArgs: unknown[]) => unknown;
        return fn(...args);
      });
    }) as never;
  }
  return methods;
}

let fullHostModule: typeof import("./host-client-full") | null = null;
let loadingFullHostModule: Promise<typeof import("./host-client-full")> | null =
  null;

function loadFullHostModule(): Promise<typeof import("./host-client-full")> {
  if (fullHostModule) return Promise.resolve(fullHostModule);
  return (loadingFullHostModule ??= import("./host-client-full")
    .then((module) => {
      fullHostModule = module;
      return module;
    })
    .catch((error: unknown) => {
      loadingFullHostModule = null;
      throw error;
    }));
}

export function preloadFullHostChatClient(): Promise<void> {
  return loadFullHostModule().then(() => {});
}

/**
 * The Chat screens' client over the desktop backend, which owns all execution.
 * Implements the boot/overview/attention/catalog methods directly and
 * dynamically loads the full schema-validated client on first call to any other method.
 */
export function createHostChatClient(
  bridge: HostBridge = tauriBridge(),
): ChatClient {
  async function call(command: BridgeCommand, args?: Record<string, unknown>) {
    try {
      return await bridge.invoke(command, args);
    } catch (reason) {
      const failure = bootFailureSchema.safeParse(reason);
      throw failure.success
        ? new ChatError(
            failure.data.code,
            failure.data.message,
            failure.data.prepared_worktree,
          )
        : new ChatError(
            "failed",
            reason instanceof Error ? reason.message : "The Chat host failed.",
          );
    }
  }
  const run = async (
    command: BridgeCommand,
    args?: Record<string, unknown>,
  ) => {
    await call(command, args);
  };
  function subscribeTo<T>(
    event: string,
    schema: GuardLike<T>,
    listener: (value: T) => void,
  ) {
    let stopped = false;
    const stop = bridge.listen(event, (payload) => {
      const parsed = schema.safeParse(payload);
      if (!stopped && parsed.success) listener(parsed.data);
    });
    return () => {
      stopped = true;
      void stop.then(
        (unlisten) => unlisten(),
        () => {},
      );
    };
  }

  let resolvedFull: ChatClient | null = null;
  let loadingFull: Promise<ChatClient> | null = null;
  function getFullSync(): ChatClient | null {
    if (resolvedFull) return resolvedFull;
    if (fullHostModule) {
      resolvedFull = fullHostModule.createFullHostChatClient(bridge);
      return resolvedFull;
    }
    return null;
  }
  function loadFull(): Promise<ChatClient> {
    const sync = getFullSync();
    if (sync) return Promise.resolve(sync);
    if (!loadingFull) {
      loadingFull = loadFullHostModule()
        .then((module) => {
          resolvedFull ??= module.createFullHostChatClient(bridge);
          return resolvedFull;
        })
        .catch((error: unknown) => {
          loadingFull = null;
          throw error;
        });
    }
    return loadingFull;
  }

  const eager: Pick<RequiredChatClient, EagerChatMethodKey> = {
    overview: async () => chatOverviewSchema.parse(await call("chat_overview")),
    subscribeOverview: (listener) =>
      subscribeTo("chat-overview", chatOverviewSchema, listener),
    listAttentionChats: async (): Promise<AttentionChats> =>
      bootAttentionChatsSchema.parse(await call("chat_list_attention")),
    harnessCatalog: async (): Promise<HarnessInfo[]> =>
      g.array(bootHarnessInfoSchema).parse(await call("chat_harness_catalog")),
    retryMessage: (id, turnId, messageId, attachmentIds) =>
      run("chat_retry_message", {
        chatId: id,
        turnId,
        messageId,
        attachmentIds,
      }),
    linkedTo: async (link) =>
      g
        .array(bootChatSummarySchema)
        .parse(await call("chat_linked_to", { link })),
    ticketAgents: async (ticketId) =>
      ticketAgentsSchema.parse(await call("chat_ticket_agents", { ticketId })),
    dismissTicketWork: (id) => run("chat_dismiss_ticket_work", { id }),
    dismissTurnAttention: (id, turnId, undo) =>
      run("chat_dismiss_turn_attention", {
        chatId: id,
        turnId,
        ...(undo !== undefined && { undo }),
      }),
    continueInterrupted: (id, turnId) =>
      run("chat_continue_interrupted", { chatId: id, turnId }),
    onOpenRequested: (listener) =>
      subscribeTo("chat-open-requested", openRequestSchema, listener),
    onQuitRequested: (listener) =>
      subscribeTo("chat-quit-requested", stoppingSchema, listener),
    answerQuit: (quit) => run("chat_answer_quit", { quit }),
    setNotify: (enabled) => run("chat_set_notify", { enabled }),
    subscribe: (id, cursor, listener, signal) => {
      const sync = getFullSync();
      if (sync) {
        return sync.subscribe(id, cursor, listener, signal);
      }
      let cancelled = false;
      let unsubscribe: (() => void) | undefined;
      void loadFull().then(
        (full) => {
          if (cancelled) return;
          unsubscribe = full.subscribe(id, cursor, listener, signal);
        },
        (error: unknown) => {
          console.error("Failed to load chat client for subscribe:", error);
        },
      );
      return () => {
        cancelled = true;
        unsubscribe?.();
      };
    },
  };

  const client: RequiredChatClient = {
    ...buildLazySyncSubscriptions(getFullSync, loadFull),
    ...buildLazyAsyncMethods(getFullSync, loadFull),
    ...eager,
  };

  return client;
}
