import { projectStatusRefZodSchema as projectStatusRefSchema } from "@/lib/api/zod-shared";
import { designRequests } from "@/lib/api/design-requests";
import { z } from "zod";
import { rawBytes } from "@/lib/api/attachments-schemas";
import { chatFailureCodes } from "@/lib/api/bridge-failure";
import type { BridgeCommand } from "@/lib/api/bridge-commands";
import { sectionSchema } from "@/lib/api/agent-requests";
import { ticketAgentsSchema } from "@/features/chats/ticket-agents";
import { chatOverviewSchema } from "@/features/chats/chat-overview";
import {
  handoverCheckSchema,
  handoverChoicesSchema,
  handoverPreviewSchema,
  handoverSentSchema,
  handoverSetAsideSchema,
  takenBackSchema,
} from "@/features/chats/handover/commands";
import {
  ChatError,
  attentionChatsSchema,
  backgroundTaskOutputSchema,
  chatAttachmentPreviewSchema,
  chatChangeSchema,
  chatFileDiffSchema,
  turnChangesSchema,
  pictureComparisonSchema,
  turnScreenshotSchema,
  localFilePreviewSchema,
  chatGitCommitResultSchema,
  chatGitStatusSchema,
  chatImageSource,
  chatSnapshotSchema,
  chatSummarySchema,
  sharedNotesSchema,
  createdChatSchema,
  codexAccountSchema,
  codexSignInOutcomeSchema,
  codexSignInProgressSchema,
  folderFileSchema,
  harnessInfoSchema,
  harnessOptionsSchema,
  harnessSkillSchema,
  harnessSnapshotSchema,
  harnessStatusSchema,
  harnessReadinessSchema,
  linkedRecordSchema,
  settingChangeSchema,
  openRequestSchema,
  suggestionSchema,
  stepPictureLossSchema,
  type ChatChange,
  type ChatClient,
  type LinkedRecord,
  projectRefSchema,
  worktreeBranchChoicesSchema,
  worktreeFolderSchema,
} from "@/features/chats/client";
import { stoppingSchema } from "@/features/chats/client-core";
import { g, type GuardLike } from "@/lib/wire-guard";
import { projectSchema } from "@/lib/api/client";
import { typedReference } from "@/features/tickets/ticket-references";
import {
  CaptureError,
  captureChatAttachment,
} from "@/features/chats/composer-attachments";
import type { HostBridge } from "./host-client";

/** The fields of `show_ticket`'s reply a linked ticket needs. */
const exactTicketSchema = z.object({
  id: z.string(),
  reference: z.string(),
  title: z.string(),
  status: z.string(),
  project_status: projectStatusRefSchema.optional(),
  trashed: z.boolean(),
});

/**
 * An exactly typed reference is what was asked for, so its ticket leads the
 * results, once. A ticket in the trash is not offered.
 */
function referenceFirst(
  found: LinkedRecord[],
  exact: z.infer<typeof exactTicketSchema> | null,
): LinkedRecord[] {
  if (!exact || exact.trashed) return found;
  const { id, reference, title, status } = exact;
  return [
    { kind: "ticket", id, reference, title, status },
    ...found.filter(
      (record) => !(record.kind === "ticket" && record.id === id),
    ),
  ];
}

const agentChoiceSchema = z.object({
  id: z.string(),
  name: z.string(),
  handle: z.string(),
});

const followedChatSchema = z.object({
  chat_id: z.string(),
  title: z.string(),
  agent_name: z.string(),
});

const agentInputSchema = z.object({
  message_id: z.string(),
  agent_id: z.string(),
  agent_name: z.string(),
});

const chatAgentsSchema = z.object({
  follows: followedChatSchema.nullish(),
  followed_by: z.array(followedChatSchema).optional(),
  choices: z.array(agentChoiceSchema),
  elsewhere: z
    .array(agentChoiceSchema.extend({ reason: z.string() }))
    .optional(),
  answering: agentChoiceSchema.nullish(),
  skipped: z
    .array(z.object({ message_id: z.string(), excluded: z.array(z.string()) }))
    .optional(),
  inputs: z.array(agentInputSchema),
  unaddressed: z.array(agentInputSchema).optional(),
});

const failureSchema = z.object({
  code: z.union([
    z.enum(chatFailureCodes),
    z.string().transform(() => "unrecognized" as const),
  ]),
  message: z.string(),
  prepared_worktree: worktreeFolderSchema
    .pick({ id: true, path: true })
    .optional(),
  restart_at: z.string().optional(),
});
const invalidAttachment = z.object({
  code: z.literal("invalid_attachment"),
  message: z.string(),
});
const droppedFilesSchema = z.tuple([
  z.object({ id: z.uuid(), names: z.array(z.string()) }),
  z.object({ x: z.number(), y: z.number() }),
]);
const capturedAttachmentSchema = z.object({
  name: z.string(),
  dataUrl: z.string(),
});
const openedSchema = z.object({
  subscription: z.number().int(),
  snapshot: chatSnapshotSchema,
});

/** A view that never claims its feed is dropped once this many changes wait. */
const UNCLAIMED_LIMIT = 1000;

type Feed = {
  key: string | AbortSignal;
  /** Absent until the backend has named the feed. */
  subscription?: number;
  /** Changes that arrived before a listener was attached. */
  waiting: ChatChange[];
  listener?: (change: ChatChange) => void;
  /** The last sequence number handed on. */
  last: number;
  closed: boolean;
  removeAbortListener?: () => void;
};

/** Full Chat client loaded on first call outside the 6 boot/overview methods. */
export function createFullHostChatClient(bridge: HostBridge): ChatClient {
  async function call(command: BridgeCommand, args?: Record<string, unknown>) {
    try {
      return await bridge.invoke(command, args);
    } catch (reason) {
      const failure = failureSchema.safeParse(reason);
      throw failure.success
        ? new ChatError(
            failure.data.code,
            failure.data.message,
            failure.data.prepared_worktree,
            failure.data.restart_at,
          )
        : new ChatError(
            "failed",
            // Internal: the page describes it; the text is for Details.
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
  const listProjects = async () =>
    g.array(projectSchema).parse(await call("list_projects"));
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
      // Stopping can fail as the window goes, and then nothing is left to hear.
      void stop.then((unlisten) => unlisten()).catch(() => {});
    };
  }

  /** Each open view has its own feed. Readers without a signal use the Chat ID. */
  const feeds = new Map<Feed["key"], Feed>();
  function close(feed: Feed) {
    if (feed.closed) return;
    if (feeds.get(feed.key) === feed) feeds.delete(feed.key);
    feed.closed = true;
    feed.waiting = [];
    feed.removeAbortListener?.();
    if (feed.subscription !== undefined)
      void bridge
        .invoke("chat_close", { subscription: feed.subscription })
        .catch(() => {});
  }
  /** Ends the feed with the one entry that makes the view read a new snapshot. */
  function resync(feed: Feed) {
    const listener = feed.listener;
    close(feed);
    listener?.({ seq: feed.last + 1, kind: "resync" });
  }
  function receive(feed: Feed, message: unknown) {
    // An update's changes come as one array, so the view draws once for them.
    if (Array.isArray(message)) {
      for (const each of message) receive(feed, each);
      return;
    }
    if (feed.closed) return;
    const change = chatChangeSchema.safeParse(message);
    // An entry the view cannot read is a gap; never guess at what it said.
    if (!change.success) return resync(feed);
    if (feed.listener) {
      feed.last = change.data.seq;
      return feed.listener(change.data);
    }
    feed.waiting.push(change.data);
    if (feed.waiting.length > UNCLAIMED_LIMIT) close(feed);
  }

  return {
    overview: async () => chatOverviewSchema.parse(await call("chat_overview")),
    subscribeOverview: (listener) =>
      subscribeTo("chat-overview", chatOverviewSchema, listener),
    listChats: async (scope) =>
      z.array(chatSummarySchema).parse(await call("chat_list", { scope })),
    listAttentionChats: async () =>
      attentionChatsSchema.parse(await call("chat_list_attention")),
    harnesses: async (force, readinessOnly) =>
      z
        .array(harnessStatusSchema)
        .parse(
          await call(
            "chat_harnesses",
            force ? { force } : readinessOnly ? { readinessOnly } : undefined,
          ),
        ),
    harnessSnapshots: async () =>
      z
        .array(harnessSnapshotSchema)
        .parse(await call("chat_harness_snapshots")),
    onHarnessSnapshot: (listener) =>
      subscribeTo("chat-harness-snapshot", harnessSnapshotSchema, listener),
    refreshHarnessTarget: async (harnessId, options) =>
      harnessSnapshotSchema.parse(
        await call("chat_refresh_harness_target", {
          harnessId,
          ...(options?.accountId && { accountId: options.accountId }),
          ...(options?.force !== undefined && { force: options.force }),
          ...(options?.withUsage !== undefined && {
            withUsage: options.withUsage,
          }),
        }),
      ),
    onHarnessReadiness: (listener) =>
      subscribeTo("chat-harness-readiness", harnessReadinessSchema, listener),
    trackCodexAccounts: async (accountIds) =>
      z
        .array(harnessReadinessSchema)
        .parse(await call("codex_track_accounts", { accountIds })),
    codexAccounts: async () =>
      z.array(codexAccountSchema).parse(await call("codex_accounts")),
    codexDefaultAccount: async () =>
      z
        .string()
        .uuid()
        .nullable()
        .parse(await call("codex_default_account")),
    setCodexDefaultAccount: async (accountId) => {
      await run("codex_set_default_account", { accountId });
    },
    removeCodexAccount: async (accountId) => {
      await run("codex_remove_account", { accountId });
    },
    retryCodexCleanup: async (accountId) => {
      await run("codex_retry_cleanup", { accountId });
    },
    pendingCodexCleanup: async () =>
      z.array(z.uuid()).parse(await call("codex_pending_cleanup")),
    codexAccountReady: async (accountId) =>
      z
        .boolean()
        .nullable()
        .parse(await call("codex_account_ready", { accountId })),
    signInToCodex: async (
      attempt,
      onProgress,
      name,
      accountId,
      restoreChatId,
    ) => {
      const progress = bridge.channel((message) => {
        const decoded = codexSignInProgressSchema.safeParse(message);
        if (decoded.success) onProgress(decoded.data);
      });
      return codexSignInOutcomeSchema.parse(
        await call("codex_sign_in", {
          attempt,
          progress,
          ...(name && { name }),
          ...(accountId && { accountId }),
          ...(restoreChatId && { restoreChatId }),
        }),
      );
    },
    cancelCodexSignIn: async (attempt) => {
      await run("codex_cancel_sign_in", { attempt });
    },
    harnessCatalog: async () =>
      z.array(harnessInfoSchema).parse(await call("chat_harness_catalog")),
    harnessOptions: async (harnessId, codexAccountId, force) =>
      harnessOptionsSchema.parse(
        await call("chat_harness_options", {
          harnessId,
          ...(codexAccountId && { codexAccountId }),
          ...(force && { force }),
        }),
      ),
    harnessSkills: async (harnessId, folder, codexAccountId) =>
      z.array(harnessSkillSchema).parse(
        await call("chat_harness_skills", {
          harnessId,
          folder,
          ...(codexAccountId && { codexAccountId }),
        }),
      ),
    pickFolder: () => bridge.pickFolder(),
    listProjectFolders: async () =>
      (await listProjects())
        .filter((project) => !project.archived)
        .flatMap(({ id, name, paths }) => {
          const project = { id, title: name };
          return paths.filter(Boolean).map((path) => ({ project, path }));
        }),
    projectFolder: async (projectId) =>
      (await listProjects()).find(
        (project) => project.id === projectId && !project.archived,
      )?.path || null,
    folderProject: async (path) =>
      projectRefSchema
        .nullable()
        .parse(await call("chat_folder_project", { path })),
    worktreeBranchChoices: async (path) =>
      worktreeBranchChoicesSchema
        .nullable()
        .parse(await call("chat_worktree_branch_choices", { path })),
    worktreeFolders: async () =>
      z.array(worktreeFolderSchema).parse(await call("chat_worktree_folders")),
    folderUse: async (path) =>
      z
        .number()
        .int()
        .nonnegative()
        .parse(await call("chat_folder_use", { path })),
    createChat: async (input) =>
      createdChatSchema.parse(await call("chat_create", { input })),
    branchFromMessage: async (input) =>
      createdChatSchema.parse(
        await call("chat_branch_from_message", { input }),
      ),
    async openChat(id, signal, history) {
      const key = signal ?? id;
      const feed: Feed = { key, waiting: [], last: 0, closed: false };
      const changes = bridge.channel((message) => receive(feed, message));
      let opened;
      try {
        opened = openedSchema.parse(
          await call("chat_open", {
            chatId: id,
            ...(history && { historyStart: history.start }),
            changes,
          }),
        );
      } catch (reason) {
        feed.closed = true;
        throw reason;
      }
      feed.subscription = opened.subscription;
      feed.last = opened.snapshot.cursor;
      if (feed.closed) {
        // Dropped while opening; the subscriber finds no feed and opens again.
        void bridge
          .invoke("chat_close", { subscription: opened.subscription })
          .catch(() => {});
      } else if (signal?.aborted) {
        close(feed);
      } else {
        const earlier = feeds.get(key);
        if (earlier) close(earlier);
        feeds.set(key, feed);
        if (signal) {
          const cancel = () => close(feed);
          signal.addEventListener("abort", cancel, { once: true });
          feed.removeAbortListener = () =>
            signal.removeEventListener("abort", cancel);
        }
      }
      return opened.snapshot;
    },
    async loadEarlier(id, before, signal) {
      const feed = feeds.get(signal);
      if (feed?.subscription === undefined || feed.closed || !feed.listener)
        throw new Error("This Chat view has closed.");
      await run("chat_earlier", {
        chatId: id,
        before,
        subscription: feed.subscription,
      });
    },
    subscribe(id, cursor, listener, signal) {
      const key = signal ?? id;
      const feed = feeds.get(key);
      if (!feed || feed.closed || feed.listener || feed.last !== cursor) {
        // No feed follows that snapshot: the view opens the Chat again.
        let current = true;
        queueMicrotask(() => {
          if (current) listener({ seq: cursor + 1, kind: "resync" });
        });
        return () => {
          current = false;
        };
      }
      feed.listener = listener;
      for (const change of feed.waiting.splice(0)) {
        if (feed.closed) break;
        feed.last = change.seq;
        listener(change);
      }
      return () => {
        delete feed.listener;
        close(feed);
      };
    },
    send: (
      id,
      text,
      links = [],
      attachments,
      queueEdit,
      recipient,
      excluded,
      notes,
      commentGuard,
    ) =>
      run("chat_send", {
        chatId: id,
        text,
        queue: false,
        links,
        ...(attachments && { attachments }),
        ...(queueEdit && { queueEdit }),
        ...(recipient && { recipient }),
        ...(excluded?.length && { excluded }),
        ...(notes?.length && { notes }),
        ...(commentGuard && { commentGuard }),
      }),
    handoverChoices: async (chatId) =>
      handoverChoicesSchema.parse(
        await call("chat_handover_choices", { chatId }),
      ),
    previewHandover: async (input) =>
      handoverPreviewSchema.parse(
        await call("preview_chat_handover", { input }),
      ),
    sendHandover: async (input) =>
      z.string().parse(await call("send_chat_handover", { input })),
    takeOverNow: async (handoverId) => {
      await call("take_over_chat_now", { handoverId });
    },
    startHandover: async (handoverId, expectedRevision) => {
      await call("start_chat_handover", { handoverId, expectedRevision });
    },
    takeBackHandover: async (handoverId) =>
      takenBackSchema.parse(
        await call("take_back_chat_handover", { handoverId }),
      ),
    checkHandover: async (chatId) =>
      handoverCheckSchema.parse(await call("check_chat_handover", { chatId })),
    cancelHandover: async (handoverId) => {
      await call("cancel_chat_handover", { handoverId });
    },
    setAsideHandover: async (handoverId) =>
      handoverSetAsideSchema.parse(
        await call("set_aside_chat_handover", { handoverId }),
      ),
    stopHandoverWork: async (chatId, workId) =>
      handoverCheckSchema.parse(
        await call("stop_chat_handover_work", { chatId, workId }),
      ),
    handoverSent: async (handoverId) =>
      handoverSentSchema.parse(
        await call("chat_handover_sent", { handoverId }),
      ),
    sendHeld: async (input) => {
      await call("chat_send_held", { input });
    },
    readWaitingReply: async (chatId, adviceId) =>
      z.string().parse(await call("read_waiting_reply", { chatId, adviceId })),
    agents: async (chatId) =>
      chatAgentsSchema.parse(await call("chat_agents", { chatId })),
    continueChat: async (input, commentGuard) =>
      createdChatSchema.parse(
        await call("chat_continue", {
          input,
          ...(commentGuard && { commentGuard }),
        }),
      ),
    startTicketAgent: async (input) =>
      createdChatSchema.parse(await call("chat_start_on_ticket", { input })),
    previewContext: async ({
      chatId,
      home,
      recipient,
      continues,
      text,
      links,
    }) =>
      z.array(sectionSchema).parse(
        await call("chat_context_preview", {
          ...(chatId && { chatId }),
          ...(home && { home }),
          ...(recipient && { recipient }),
          ...(continues && { continues }),
          text,
          links,
        }),
      ),
    async captureAttachment(file) {
      const limit = z
        .number()
        .int()
        .positive()
        .parse(await bridge.invoke("attachment_upload_limit"));
      return captureChatAttachment(file, limit, async (attachment) => {
        let reply: unknown;
        try {
          reply = await bridge.invoke("chat_capture_attachment", {
            attachment,
          });
        } catch (reason) {
          const failure = invalidAttachment.safeParse(reason);
          if (failure.success) throw new CaptureError(failure.data.message);
          throw reason;
        }
        return z.string().parse(reply);
      });
    },
    onDroppedFiles: (listener) =>
      subscribeTo(
        "chat-files-dropped",
        droppedFilesSchema,
        ([batch, position]) => listener({ ...batch, position }),
      ),
    async captureDroppedFile(batch, index) {
      try {
        return capturedAttachmentSchema.parse(
          await bridge.invoke("chat_capture_dropped_file", { batch, index }),
        );
      } catch (reason) {
        const failure = invalidAttachment.safeParse(reason);
        if (failure.success) throw new CaptureError(failure.data.message);
        throw reason;
      }
    },
    async attachmentPreview(chatId, attachmentId) {
      const args = { chatId, attachmentId };
      const preview = chatAttachmentPreviewSchema.parse(
        await call("chat_attachment_preview", args),
      );
      if (preview.kind !== "pdf") return preview;
      return {
        kind: "pdf",
        bytes: rawBytes(await call("chat_attachment_pdf", args), "PDF"),
      };
    },
    async exportAttachment(id, file) {
      const destination = await bridge.saveFile(file.name);
      if (destination)
        await run("chat_export_attachment", {
          chatId: id,
          id: file.id,
          destination,
        });
    },
    queue: (
      id,
      text,
      links = [],
      attachments,
      queueEdit,
      recipient,
      excluded,
      notes,
      commentGuard,
    ) =>
      run("chat_send", {
        chatId: id,
        text,
        queue: true,
        links,
        ...(attachments && { attachments }),
        ...(queueEdit && { queueEdit }),
        ...(recipient && { recipient }),
        ...(excluded?.length && { excluded }),
        ...(notes?.length && { notes }),
        ...(commentGuard && { commentGuard }),
      }),
    sharedNotes: async (chatId) =>
      z
        .array(sharedNotesSchema)
        .parse(await call("chat_shared_notes", { chatId })),
    sentDesigns: (chatId) => designRequests.sentLines(chatId),
    linkedTo: async (link) =>
      z.array(chatSummarySchema).parse(await call("chat_linked_to", { link })),
    ticketAgents: async (ticketId) =>
      ticketAgentsSchema.parse(await call("chat_ticket_agents", { ticketId })),
    dismissTicketWork: (id) => run("chat_dismiss_ticket_work", { id }),
    retryMessage: (id, turnId, messageId, attachmentIds) =>
      run("chat_retry_message", {
        chatId: id,
        turnId,
        messageId,
        attachmentIds,
      }),
    dismissTurnAttention: (id, turnId, undo) =>
      run("chat_dismiss_turn_attention", {
        chatId: id,
        turnId,
        ...(undo !== undefined && { undo }),
      }),
    continueInterrupted: (id, turnId) =>
      run("chat_continue_interrupted", { chatId: id, turnId }),
    folderFiles: async (folder, query) =>
      z
        .array(folderFileSchema)
        .parse(await call("chat_files", { path: folder, query })),
    removeQueued: (id, queuedId) =>
      run("chat_remove_queued", { chatId: id, queuedId }),
    reorderQueued: (id, expectedOrder, order) =>
      run("chat_reorder_queued", { chatId: id, expectedOrder, order }),
    editQueued: async (id, queuedId) =>
      z
        .object({
          text: z.string(),
          attachments: z.array(
            z.object({ name: z.string(), dataUrl: z.string() }),
          ),
        })
        .parse(
          await call("chat_remove_queued", {
            chatId: id,
            queuedId,
            edit: true,
          }),
        ),
    checkQueueEdits: async (id, saves, removals) =>
      z
        .object({ saved: z.array(z.string()), removed: z.array(z.string()) })
        .parse(
          await call("chat_check_queue_edits", { chatId: id, saves, removals }),
        ),
    confirmQueueEdit: async (id, queuedId, transferId) =>
      z.boolean().parse(
        await call("chat_confirm_queue_edit", {
          chatId: id,
          queuedId,
          transferId,
        }),
      ),
    resumeQueue: (id) => run("chat_resume_queue", { chatId: id }),
    sendQueuedNow: (id, queuedId) =>
      run("chat_send_queued_now", { chatId: id, queuedId }),
    stop: (id) => run("chat_stop", { chatId: id }),
    stopSubAgent: (id, subAgent) =>
      run("chat_stop_sub_agent", { chatId: id, subAgent }),
    stopBackgroundTask: (id, task) =>
      run("chat_stop_background_task", { chatId: id, taskId: task }),
    backgroundTaskOutput: async (id, task, offset) =>
      backgroundTaskOutputSchema.parse(
        await call("chat_background_task_output", {
          chatId: id,
          taskId: task,
          offset: offset ?? null,
        }),
      ),
    sendSubAgent: (id, subAgent, text, commentGuard) =>
      run("chat_send_sub_agent", {
        chatId: id,
        subAgent,
        text,
        ...(commentGuard && { commentGuard }),
      }),
    answer: (id, requestId, answer) =>
      run("chat_answer", { chatId: id, requestId, answer }),
    resolveUncertain: (id, messageId, decision) =>
      run("chat_resolve_uncertain", { chatId: id, messageId, decision }),
    checkAgain: (id) => run("chat_check_again", { chatId: id }),
    scheduleContinue: (id, continueAt) =>
      run("chat_schedule_continue", { chatId: id, continueAt }),
    cancelContinue: (id) => run("chat_cancel_continue", { chatId: id }),
    setFolder: (id, path) => run("chat_set_folder", { chatId: id, path }),
    rename: (id, title) => run("chat_rename", { chatId: id, title }),
    archive: (id) =>
      run("chat_set_retention", { chatId: id, retention: "archive" }),
    unarchive: (id) =>
      run("chat_set_retention", { chatId: id, retention: "unarchive" }),
    trash: (id) =>
      run("chat_set_retention", { chatId: id, retention: "trash" }),
    restore: (id) =>
      run("chat_set_retention", { chatId: id, retention: "restore" }),
    searchRecords: async (query) => {
      const text = query.trim();
      const [found, exact] = await Promise.all([
        call("chat_search_records", { query }).then((reply) =>
          z.array(linkedRecordSchema).parse(reply),
        ),
        // The host's search matches names, not references (CH-47); a typed
        // reference such as T-FV1 is looked up as well, as ticket pickers do.
        typedReference.test(text)
          ? call("show_ticket", { reference: text.toUpperCase() }).then(
              (reply) => exactTicketSchema.parse(reply),
              () => null,
            )
          : null,
      ]);
      return referenceFirst(found, exact);
    },
    addLink: (id, link) =>
      run("chat_set_link", { chatId: id, link, present: true }),
    removeLink: (id, link) =>
      run("chat_set_link", { chatId: id, link, present: false }),
    setSubAgentTicketLink: (chatId, subAgentId, ticketId, present) =>
      run("chat_set_sub_agent_ticket_link", {
        chatId,
        subAgentId,
        ticketId,
        present,
      }),
    resume: (id, history) => run("chat_resume", { chatId: id, history }),
    changeSetting: async (id, setting, value) =>
      settingChangeSchema.parse(
        await call("chat_change_setting", { chatId: id, setting, value }),
      ),
    openFile: (id, path, reveal, recordingId, refreshId) =>
      run("chat_open_file", {
        chatId: id,
        path,
        ...(recordingId && { recordingId }),
        ...(refreshId && { refreshId }),
        ...(reveal && { reveal }),
      }),
    listStepPictures: async (chatId) =>
      z
        .array(z.union([z.string().uuid(), stepPictureLossSchema]))
        .max(200)
        .parse(await call("chat_list_step_pictures", { chatId })),
    readStepPicture: async (chatId, id, original) =>
      rawBytes(
        await call("chat_read_step_picture", { chatId, id, original }),
        "Step picture",
      ),
    turnScreenshots: async (chatId, stepId) =>
      turnScreenshotSchema.parse(
        await call("chat_turn_screenshots", { chatId, stepId }),
      ),
    compareStepPictures: async (chatId, stepId, before, after) =>
      pictureComparisonSchema.parse(
        await call("chat_compare_step_pictures", {
          chatId,
          stepId,
          before,
          after,
        }),
      ),
    readLocalImage: async (id, path) =>
      chatImageSource.parse(
        await call("chat_read_local_image", { chatId: id, path }),
      ),
    hasLocalFile: async (id, path) =>
      z
        .union([z.boolean(), z.literal("ask")])
        .parse(await call("chat_has_local_file", { chatId: id, path })),
    previewClickedFile: async (id, path) =>
      localFilePreviewSchema
        .nullable()
        .parse(await call("chat_preview_clicked_file", { chatId: id, path })),
    previewLocalFile: async (id, path) =>
      localFilePreviewSchema.parse(
        await call("chat_preview_local_file", { chatId: id, path }),
      ),
    checkFileCommentRevision: (chatId, path, revision) =>
      run("chat_check_file_comment_revision", { chatId, path, revision }),
    validateLineComments: async (chatId, comments, recipient) =>
      z
        .string()
        .nullable()
        .parse(
          await call("chat_validate_line_comments", {
            chatId,
            comments,
            recipient,
          }),
        ),
    previewArchiveEntry: async (chatId, archiveId, path) =>
      localFilePreviewSchema.parse(
        await call("chat_preview_archive_entry", { chatId, archiveId, path }),
      ),
    openRecording: async (chatId, recordingId) =>
      z
        .string()
        .regex(/^http:\/\/127\.0\.0\.1:[0-9]{1,5}\/recording\/[a-f0-9]{32}$/)
        .parse(await call("chat_open_recording", { chatId, recordingId })),
    closeRecording: (recordingId) =>
      run("chat_close_recording", { recordingId }),
    closeFilePreview: (chatId, refreshId) =>
      run("chat_close_file_preview", { chatId, refreshId }),
    refreshFile: async (chatId, refreshId, before, viewedVersion) =>
      localFilePreviewSchema.nullable().parse(
        await call("chat_refresh_file", {
          chatId,
          refreshId,
          ...(before !== undefined && { before }),
          ...(viewedVersion !== undefined && { viewedVersion }),
        }),
      ),
    fileDiff: async (id, path, toolId) =>
      chatFileDiffSchema.parse(
        await call("chat_file_diff", {
          chatId: id,
          path,
          ...(toolId !== undefined && { toolId }),
        }),
      ),
    turnChanges: async (id, toolId, scope) =>
      turnChangesSchema.parse(
        await call("chat_turn_changes", { chatId: id, toolId, scope }),
      ),
    ticketCommitChanges: async (ticketId, evidenceId) =>
      turnChangesSchema.parse(
        await call("ticket_commit_changes", { ticketId, evidenceId }),
      ),
    stepOutput: async (id, toolId) =>
      z
        .string()
        .nullable()
        .parse(await call("chat_step_output", { chatId: id, toolId })),
    openFolder: (id) => run("chat_open_folder", { chatId: id }),
    gitStatus: async (id) =>
      chatGitStatusSchema.parse(await call("chat_git_status", { chatId: id })),
    gitCommit: async (id, message) =>
      chatGitCommitResultSchema.parse(
        await call("chat_git_commit", { chatId: id, message }),
      ),
    gitOpenPr: async (id, branch) =>
      z.string().parse(
        await call("chat_git_open_pr", {
          chatId: id,
          ...(branch !== undefined && { branch }),
        }),
      ),
    saveAsDocument: async (id, itemId, title, selection) =>
      z.string().parse(
        await call("chat_save_as_document", {
          chatId: id,
          itemId,
          title,
          selection:
            selection.kind === "response"
              ? {
                  kind: selection.kind,
                  text: selection.text,
                  ...(selection.sourceIds && {
                    source_ids: [...selection.sourceIds],
                  }),
                }
              : {
                  kind: selection.kind,
                  steps: selection.steps,
                  explanation: selection.explanation,
                },
        }),
      ),
    suggestions: async (folder, linked) =>
      z
        .array(suggestionSchema)
        .parse(await call("chat_suggestions", { folder, linked })),
    markRead: (id) => run("chat_mark_read", { chatId: id }),
    markUnread: (id) => run("chat_mark_unread", { chatId: id }),
    readThrough: (id, itemId) =>
      run("chat_read_through", { chatId: id, itemId }),
    setMuted: (id, muted) => run("chat_set_muted", { chatId: id, muted }),
    setPinned: (id, pinned) => run("chat_set_pinned", { chatId: id, pinned }),
    setNotify: (enabled) => run("chat_set_notify", { enabled }),
    onOpenRequested: (listener) =>
      subscribeTo("chat-open-requested", openRequestSchema, listener),
    onQuitRequested: (listener) =>
      subscribeTo("chat-quit-requested", stoppingSchema, listener),
    answerQuit: (quit) => run("chat_answer_quit", { quit }),
  };
}
