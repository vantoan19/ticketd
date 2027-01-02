import { connectorCallSummarySchema } from "@/lib/api/connector-call";
import { wordPageSchema } from "@/features/attachments/word-page-data";
import {
  presentationSchema,
  spreadsheetSchema,
} from "@/lib/api/artifact-viewers";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { DesignSentLine } from "@/lib/api/design-requests";
import {
  projectStatusRefZodSchema as projectStatusRefSchema,
  retentionZodSchema,
} from "@/lib/api/zod-shared";
import {
  type ChatAttachment,
  chatAttachmentSchema,
} from "@/features/chats/chat-attachment";
import type {
  HandoverCheck,
  HandoverChoices,
  HandoverPreview,
  HandoverSent,
  HandoverSetAside,
  PreviewHandover,
  SendHandover,
  TakenBack,
} from "@/features/chats/handover/commands";
import {
  heldMessageSchema,
  type SendHeld,
} from "@/features/chats/handover/held";
import {
  handoverPartySchema,
  nameSchema,
} from "@/features/chats/handover/party";
import { waitingReplySchema } from "@/features/chats/handover/replies";
import { handoverStateSchema } from "@/features/chats/handover/state";
import type { ContinueChatInput } from "@/lib/api/bindings/ContinueChatInput";
import type { StartTicketInput } from "@/lib/api/bindings/StartTicketInput";
import type { ChatAgents, ContextAsk } from "@/features/chats/recipient";
import type { LineCommentAnchor } from "./comment-anchors";
import type { CommentSendGuard } from "./prepare-comment-send";
import type { ContextSection } from "@/lib/api/agent-requests";
import type { Call as WireCall } from "@/lib/api/bindings/Call";
import type { ChatStep as WireStep } from "@/lib/api/bindings/ChatStep";
import type { FileView as WireFile } from "@/lib/api/bindings/FileView";
import type { HarnessInfo as WireHarnessInfo } from "@/lib/api/bindings/HarnessInfo";
import type { HarnessOptionsView as WireHarnessOptionsView } from "@/lib/api/bindings/HarnessOptionsView";
import type { HarnessReadiness as WireHarnessReadiness } from "@/lib/api/bindings/HarnessReadiness";
import type { HarnessSnapshotView as WireHarnessSnapshotView } from "@/lib/api/bindings/HarnessSnapshotView";
import type { HarnessStatus as WireHarnessStatus } from "@/lib/api/bindings/HarnessStatus";
import type { HarnessUsage as WireHarnessUsage } from "@/lib/api/bindings/HarnessUsage";
import type { HarnessUsageUpdate as WireHarnessUsageUpdate } from "@/lib/api/bindings/HarnessUsageUpdate";
import type { ModelChoiceView as WireModelChoiceView } from "@/lib/api/bindings/ModelChoiceView";
import type { SettingChangeView as WireSettingChangeView } from "@/lib/api/bindings/SettingChangeView";
import type { SettingOptionView as WireSettingOptionView } from "@/lib/api/bindings/SettingOptionView";
import type { SettingView as WireSettingView } from "@/lib/api/bindings/SettingView";
import type { TargetCatalogView as WireTargetCatalogView } from "@/lib/api/bindings/TargetCatalogView";
import type { TargetUsageView as WireTargetUsageView } from "@/lib/api/bindings/TargetUsageView";
import type { TurnOriginView as WireOrigin } from "@/lib/api/bindings/TurnOriginView";
import type { Word as WireWord } from "@/lib/api/bindings/Word";
import { z } from "zod";
import { guideSourceSchema } from "@/features/instructions/guide-source";
import { attachmentZodSchema as attachmentSchema } from "@/lib/api/attachments-schemas";
import type { ChatHistoryChange as WireChatHistoryChange } from "@/lib/api/bindings/ChatHistoryChange";
import type { ValidatedWire } from "@/lib/api/validated-wire";
import type { TicketAgent } from "@/features/chats/ticket-agents";
import type { ChatAttachmentInput } from "@/features/chats/composer-attachments";
import {
  ChatClientContext,
  ChatError,
  openRequestSchema,
  retentionSchema,
  unavailableChatClient,
  useChatClient,
  type ChatOverview,
  type OpenRequest,
  type Retention,
  type Stopping,
  type Unsubscribe,
} from "./client-core";

export {
  ChatClientContext,
  ChatError,
  openRequestSchema,
  retentionSchema,
  unavailableChatClient,
  useChatClient,
  type ChatOverview,
  type OpenRequest,
  type Retention,
  type Stopping,
  type Unsubscribe,
};

/**
 * What the desktop host tells the Chat screens, and what they may ask of it.
 * Nothing here is a harness wire format: the host translates provider traffic
 * into these shapes, and every value crossing the bridge is parsed by a schema
 * below before a component reads it.
 */

/** Observed activity (spec 21.3). Saved history never implies `working`. */
export const activitySchema = z.enum([
  "idle",
  "working",
  "waiting",
  "interrupted",
  "failed",
]);
export type Activity = z.infer<typeof activitySchema>;

export const problemKindSchema = z.enum([
  "not_installed",
  "incompatible",
  /** ticketd's own part for this harness is missing from the installation. */
  "unavailable",
  "probe_failed",
  "not_signed_in",
  /** Signed in with an API key or cloud provider: usable, billed there. */
  "not_subscription",
  /** ticketd cannot tell whether the harness is signed in. */
  "sign_in_unknown",
  "usage_limit",
  "sandbox_unavailable",
  "uncertain_delivery",
  "folder_missing",
  "history_lost",
  "session_in_use",
  "stop_unconfirmed",
  "failed",
]);
export type ProblemKind = z.infer<typeof problemKindSchema>;

/** Why a Chat cannot continue as it is, with what the person needs to recover. */
export const problemSchema = z.object({
  kind: problemKindSchema,
  /** The notice's title, worded by the host in the harness's name. */
  title: z.string(),
  /** Observed now, it keeps the Chat from taking a new message (the host decides). */
  blocks_send: z.boolean(),
  /** The host's plain explanation, for kinds whose wording depends on what was observed. */
  message: z.string().nullish(),
  /** Recovery offered when the harness's native history is unavailable. */
  history_recovery: z.enum(["start_fresh", "select_history"]).nullish(),
  /** A terminal command to copy, such as the harness's own sign-in. */
  command: z.string().nullish(),
  help_url: z.string().nullish(),
  /** When the provider said a usage limit resets, in seconds since the Unix epoch. Absent when it did not say. */
  resets_at: z.number().nullish(),
  path: z.string().nullish(),
  /** The submission whose delivery is uncertain. */
  message_id: z.string().nullish(),
  /** Why the last turn stopped, not a condition observed now: told, and it does not block Send. */
  past: z.boolean().nullish(),
});
export type Problem = z.infer<typeof problemSchema>;

export const linkedRecordSchema = z.discriminatedUnion("kind", [
  z.object({
    kind: z.literal("ticket"),
    id: z.string(),
    reference: z.string(),
    title: z.string(),
    status: z.string(),
    project_status: projectStatusRefSchema.optional(),
  }),
  z.object({
    kind: z.literal("document"),
    id: z.string(),
    title: z.string(),
    origin_ticket: z.string().nullish(),
  }),
  z.object({ kind: z.literal("plan"), id: z.string(), title: z.string() }),
  z.object({
    kind: z.literal("project"),
    id: z.string(),
    title: z.string(),
    archived: z.boolean().optional(),
  }),
]);
export type LinkedRecord = z.infer<typeof linkedRecordSchema>;

export function isArchivedProjectRecord(record: LinkedRecord): boolean {
  return record.kind === "project" && record.archived === true;
}

/** A record that is no longer there to open: named, not linked. */
export const goneSchema = z.enum(["trashed", "deleted"]);
export type Gone = z.infer<typeof goneSchema>;

export const recordChangeSchema = z.discriminatedUnion("kind", [
  z.object({
    kind: z.literal("status"),
    reference: z.string(),
    title: z.string(),
    from: z.string(),
    to: z.string(),
    from_project_status: projectStatusRefSchema.optional(),
    to_project_status: projectStatusRefSchema.optional(),
    gone: goneSchema.nullish(),
  }),
  z.object({
    kind: z.literal("update"),
    reference: z.string(),
    excerpt: z.string(),
    gone: goneSchema.nullish(),
  }),
  z.object({
    kind: z.literal("document"),
    document_id: z.string(),
    title: z.string(),
    gone: goneSchema.nullish(),
  }),
  z.object({
    kind: z.literal("notes_added"),
    board_id: z.string(),
    note_ids: z.array(z.string()),
    beside: z.boolean(),
    gone: goneSchema.nullish(),
  }),
  z.object({
    kind: z.literal("notes_rewritten"),
    board_id: z.string(),
    notes: z.array(
      z.object({
        id: z.string(),
        before: z.string(),
        after: z.string(),
        mark: z.object({
          author: z.string().nullable(),
          chat_id: z.string().nullable(),
        }),
      }),
    ),
    gone: goneSchema.nullish(),
  }),
]);
export type RecordChange = z.infer<typeof recordChangeSchema>;

export const interruptionSchema = z.enum(["stopped", "quit", "unconfirmed"]);

/** Highest first: a Chat shows only its top status (spec 21.3). */
export const rankSchema = z.enum([
  "approval",
  "question",
  "blocked",
  "working",
  "failed",
  /** The turn ended cleanly while finite background tasks still run. */
  "monitoring",
  "done",
  "idle",
]);
export type Rank = z.infer<typeof rankSchema>;

/** A Chat's ranked status and its row's second line, worded by the host. */
export const chatStatusSchema = z.object({
  rank: rankSchema,
  /** The last turn ended after the person last saw the Chat, or they marked it unread. */
  unseen: z.boolean(),
  /** "Approval needed", "Working"; for Idle, the plain last line. */
  word: z.string(),
  /** The word naming the rank, for one-line summaries: Idle after a reply says "Done". */
  label: z.string().nullish(),
  detail: z.string().nullish(),
  attention_turn: z.string().optional(),
  can_continue: z.boolean().optional(),
});
export type ChatStatus = z.infer<typeof chatStatusSchema>;

/** A Project as a Chat names it: the folder's Project, else a linked one. */
export const projectRefSchema = z.object({ id: z.string(), title: z.string() });
export type ProjectRef = z.infer<typeof projectRefSchema>;
export type ProjectFolder = { project: ProjectRef; path: string };
export const worktreeFolderSchema = z.object({
  id: z.uuid(),
  ticket_id: z.string().nullable(),
  path: z.string(),
  branch: z.string(),
});
export type WorktreeFolder = z.infer<typeof worktreeFolderSchema>;
export type PreparedWorktree = Pick<WorktreeFolder, "id" | "path">;
export const worktreeBranchChoicesSchema = z.object({
  default_ref: z.string(),
  local_branches: z.array(z.string()),
});
export type WorktreeBranchChoices = z.infer<typeof worktreeBranchChoicesSchema>;
export type NewWorktree = { base_ref: string; branch: string };

/** How a sub-agent, or one run of it, stands. */
export const subAgentStatusSchema = z.enum([
  "running",
  "completed",
  "failed",
  "stopped",
  /** ticketd quit while it ran: nothing says whether it still does. */
  "lost",
]);
export type SubAgentStatus = z.infer<typeof subAgentStatusSchema>;

export const linkedSubAgentSchema = z.object({
  id: z.string(),
  title: z.string(),
  status: subAgentStatusSchema,
});
export type LinkedSubAgent = z.infer<typeof linkedSubAgentSchema>;

export const chatSummarySchema = z.object({
  id: z.string(),
  title: z.string(),
  /** Absent from older hosts; the mark then reads as an unknown harness. */
  harness_id: z.string().nullish(),
  harness_name: z.string(),
  /** Absent while the folder is missing. */
  folder_name: z.string().nullish(),
  /** The main agent’s reported model and whether its turn is running. */
  model: z.string().nullish(),
  turn_running: z.boolean().optional(),
  tracked_main_turn: z.boolean().optional(),
  today_todo_id: z.string().optional(),
  today_answer: z
    .object({
      turn: z.string(),
      ended_at: z.string(),
      background_failed: z.boolean(),
    })
    .optional(),
  planning: z.boolean().optional(),
  /** Its question is a handoff that waits for the person. */
  handoff_waits: z.boolean().optional(),
  started_agent_name: z.string().nullish(),
  for_this_chat_only: z.boolean().optional(),
  first_ticket_title: z.string().nullish(),
  turn_started_at: z.string().nullish(),
  continue_at: z.string().nullish(),
  legacy_ticket_request: z.enum(["approval", "question"]).nullish(),
  first_ticket: z.string().nullish(),
  project: projectRefSchema.nullish(),
  /** The linked tickets, in link order: the row's context item. */
  tickets: z
    .array(
      z.object({
        reference: z.string(),
        status: z.string(),
        project_status: projectStatusRefSchema.optional(),
      }),
    )
    .default([]),
  retention: retentionZodSchema,
  activity: activitySchema,
  /** A live approval or question, or a delivery the person must decide about. */
  needs_you: z.boolean(),
  problem: problemKindSchema.nullish(),
  /** `problem` is why the last turn stopped, not a condition observed now. */
  problem_past: z.boolean().nullish(),
  interruption: interruptionSchema.nullish(),
  /** The first record the agent changed in its latest turn. */
  first_change: recordChangeSchema.nullish(),
  /** The start of the last response. */
  preview: z.string().nullish(),
  created_at: z.string(),
  updated_at: z.string(),
  status: chatStatusSchema,
  /**
   * Running monitors and long-running tasks: the quiet count beside a Done or
   * Idle row. They never hold Done or Monitoring.
   */
  quiet_tasks: z.number().int().nonnegative().optional(),
  current_step: z.string().optional(),
  /** When the usage limit behind this Chat resets, in seconds since the Unix epoch. */
  limit_resets_at: z.number().optional(),
  muted: z.boolean(),
  sub_agent: linkedSubAgentSchema.optional(),
  pinned: z.boolean().optional(),
});
export type ChatSummary = z.infer<typeof chatSummarySchema>;

export const attentionChatsSchema = z.object({
  active: z.array(chatSummarySchema),
  archived: z.array(chatSummarySchema),
});
export type AttentionChats = z.infer<typeof attentionChatsSchema>;

export const harnessStatusSchema = z.object({
  id: z.string(),
  name: z.string(),
  mark_id: z.string().optional(),
  sync_status_mark_id: z.string().nullish(),
  supports_usage: z.boolean().optional(),
  usage_generation: z.number().int().nonnegative().optional(),
  status: z.enum([
    "ready",
    "not_installed",
    "incompatible",
    /** ticketd's own part for this harness is missing; reinstalling restores it. */
    "unavailable",
    "not_signed_in",
    /** Usable, but not on the harness subscription; `message` says how it bills. */
    "not_subscription",
    /** Usable as far as ticketd can tell; sign-in could not be checked. */
    "sign_in_unknown",
    "unknown",
  ]),
  /** Chats can be started on it (the host decides). */
  usable: z.boolean(),
  /** The word shown beside its name when it isn't ready; `dot` when it needs the person. */
  word: z.object({ word: z.string(), dot: z.boolean() }).nullish(),
  /** What New Chat's notice tells when it isn't ready. */
  problem: problemSchema.nullish(),
  /** What was found or why the probe is uncertain: executable, version, requirement. */
  message: z.string().nullish(),
  /** The command that fixes it, when there is one: the sign-in, never for a ready harness. */
  command: z.string().nullish(),
  /** How the harness signs in or switches accounts ("claude /login"), whatever its state. */
  sign_in_command: z.string().nullish(),
  /** The oldest version Chats run on ("1.5.2"), when ticketd knows one. */
  minimum_version: z.string().nullish(),
  help_url: z.string().nullish(),
  /** The executable that was found, to show as a path. */
  path: z.string().nullish(),
  /** The version number it reported ("2.1.322"). */
  version: z.string().nullish(),
});
export type HarnessStatus = z.infer<typeof harnessStatusSchema> & {
  account_id?: string;
};

export const harnessReadinessSchema = z.object({
  harness_id: z.string(),
  account_id: z.string().uuid().optional(),
  removed: z.boolean().optional(),
  status: harnessStatusSchema.nullable(),
});
export type HarnessReadiness = z.infer<typeof harnessReadinessSchema>;

export const harnessInfoSchema = z.object({
  id: z.string(),
  name: z.string(),
  mark_id: z.string(),
  supports_profiles: z.boolean(),
  editing_agent_aliases: z.array(z.string()),
  unattended: z
    .object({
      commands: z.enum(["allowlist_or_any", "off_or_any"]),
      reads: z.enum(["independent", "requires_commands"]),
      edits_in_step_folder_only: z.boolean(),
      tool_note: z.string().nullable(),
      native_turn_limit: z.boolean(),
    })
    .nullable(),
  permissions: z.array(
    z.object({
      id: z.string(),
      label: z.string(),
      description: z.string().nullable(),
      semantics: z.enum([
        "own_settings",
        "ask",
        "accept_edits",
        "read_only",
        "full_access",
      ]),
      availability: z.enum(["adapter", "native"]),
      is_default: z.boolean(),
    }),
  ),
});
export type HarnessInfo = z.infer<typeof harnessInfoSchema>;

const unixSecondsSchema = z.number().int().min(0).max(253402300799);
export const usageWindowSchema = z.object({
  label: z.string().min(1),
  used_percent: z.number().min(0).max(100),
  resets_at: unixSecondsSchema.nullable(),
  scope: z
    .union([
      z.literal("account"),
      z.object({ model: z.string().min(1).nullable() }),
    ])
    .optional(),
});
export type UsageWindow = z.infer<typeof usageWindowSchema>;

export const harnessUsageSchema = z.object({
  state: z.enum([
    "reported",
    "not_reported",
    "unavailable",
    "signed_out",
    "identity_unknown",
  ]),
  identity: z.string().optional(),
  account: z.string().nullable(),
  plan: z.string().nullable(),
  read_at: unixSecondsSchema.nullable(),
  windows: z.array(usageWindowSchema),
});
export type HarnessUsage = z.infer<typeof harnessUsageSchema>;

export const harnessUsageUpdateSchema = z.object({
  harness_id: z.string().min(1),
  account_id: z.string().uuid().optional(),
  generation: z.number().int().nonnegative().optional(),
  usage: harnessUsageSchema,
  previous: harnessUsageSchema.optional(),
});
export type HarnessUsageUpdate = z.infer<typeof harnessUsageUpdateSchema>;

export const targetUsageSchema = z.object({
  generation: z.number().int().nonnegative(),
  usage: harnessUsageSchema,
  previous: harnessUsageSchema.optional(),
});

const stepTargetSchema = z.object({
  /** A path relative to the Chat's folder, a pattern, a query or a page. */
  text: z.string(),
  /** The lines read, first and last. */
  lines: z.tuple([z.number(), z.number()]).nullish(),
  /** Where a search looked. */
  scope: z.string().nullish(),
});
export type StepTarget = z.infer<typeof stepTargetSchema>;

/** One word of a ticketd call's sentence; a `record` word is an id shown by its title. */
const ticketdWordSchema = z.object({
  text: z.string(),
  code: z.boolean().optional(),
  record: z.enum(["project", "document", "plan"]).nullish(),
});

const connectorApprovalSchema = z.object({
  connector: z.string().optional(),
  service: z.string().optional(),
  /** The account the call signs in with. */
  account: z.string().optional(),
  /** The exact identifier or link; `place_title` names it when it is known. */
  place: z.string(),
  place_title: z.string().optional(),
  before: z.string().nullable(),
  exact: z.string(),
  irreversible: z.boolean().optional(),
  preview: z
    .discriminatedUnion("kind", [
      z.object({
        kind: z.literal("page"),
        title: z.string(),
        markdown: z.string(),
      }),
      z.object({ kind: z.literal("comment"), markdown: z.string() }),
      z.object({ kind: z.literal("change"), replacement: z.string() }),
      z.object({
        kind: z.literal("comparison"),
        passages: z.array(
          z.object({
            /** A field's name, or the heading above a page's passage. */
            label: z.string().optional(),
            before: z.string(),
            after: z.string(),
          }),
        ),
      }),
      z.object({ kind: z.literal("delete") }),
    ])
    .optional(),
});
const connectorChangeReceiptSchema = z.object({
  summary: connectorCallSummarySchema,
  approved_input: connectorApprovalSchema.nullable(),
  allowed_at: z.string().nullable(),
});
export type ConnectorChangeReceipt = z.infer<
  typeof connectorChangeReceiptSchema
>;

/** A ticketd CLI call as a sentence: the verb, put in the step's tense, then its words. */
export const ticketdCallSchema = z.object({
  verb: z.enum([
    "read",
    "list",
    "search",
    "create",
    "change",
    "set",
    "post",
    "comment",
    "add",
    "move",
    "restore",
    "tag",
    "untag",
    "run",
  ]),
  words: z.array(ticketdWordSchema),
  connector: z.string().optional(),
  connector_tool: z.string().optional(),
  receipt: connectorChangeReceiptSchema.optional(),
  recovery: z.enum(["connect", "sign_in_again"]).optional(),
  /** The service's own limit, and when it ends if the service said so. */
  limit: z.object({ retry_at: z.string().optional() }).optional(),
});
export type TicketdCall = z.infer<typeof ticketdCallSchema>;

const stepPictureCaptureSchema = z.object({
  page_id: z.string().uuid().optional(),
  viewport: z
    .object({
      width: z.number().int().min(1).max(65535),
      height: z.number().int().min(1).max(65535),
    })
    .optional(),
  captured_at_ms: z.number().int().min(0).max(8_640_000_000_000_000).optional(),
  theme: z.enum(["light", "dark"]).optional(),
});

const stepPictureSchema = z
  .object({
    id: z.string().uuid(),
    kind: z.enum([
      "screenshot",
      "opened_image",
      "generated_image",
      "tool_image",
    ]),
    width: z.number().int().min(1).max(4096).nullable(),
    height: z.number().int().min(1).max(4096).nullable(),
    source: z.enum(["inline", "verified_file", "unverified_file"]).optional(),
    capture: stepPictureCaptureSchema.catch({}).optional(),
  })
  .refine(({ width, height, source }) =>
    width === null || height === null
      ? width === height
      : source !== "unverified_file" && width * height <= 8 * 1024 * 1024,
  );
export const stepPictureLossSchema = z.object({
  id: z.string().uuid(),
  status: z.enum(["gone", "changed", "unavailable"]),
});
export type StepPictureAvailability =
  string | z.infer<typeof stepPictureLossSchema>;

export type StepPicture = z.infer<typeof stepPictureSchema>;

export const turnScreenshotSchema = z
  .object({
    pictures: z.array(stepPictureSchema),
    before: stepPictureSchema.nullable(),
    after: stepPictureSchema,
    changed_since: z.number().int().nonnegative(),
  })
  .nullable();
export type TurnScreenshotReport = z.infer<typeof turnScreenshotSchema>;

const pixelCoordinate = z.number().int().min(0).max(4096);
export const pictureComparisonSchema = z
  .object({
    same: z.boolean(),
    region: z
      .tuple([
        pixelCoordinate,
        pixelCoordinate,
        pixelCoordinate.min(1),
        pixelCoordinate.min(1),
      ])
      .nullable(),
  })
  .nullable();
export type PictureComparison = z.infer<typeof pictureComparisonSchema>;

/** The host classifies every step; the view only words it (`stepWords`). */
const stepSchema = z.object({
  kind: z.enum([
    "read",
    "search",
    "edit",
    "create",
    "delete",
    "run",
    "web",
    "other",
  ]),
  /** `list`: Listed; `fetch`: Fetched a page; `script`: Ran a `python3` script; `plan`: Wrote its plan. */
  variant: z.enum(["list", "fetch", "script", "plan"]).nullish(),
  /** Readable text for a step without targets: the command, tool or note. */
  target: z.string(),
  targets: z.array(stepTargetSchema).optional(),
  pictures: z
    .unknown()
    .transform((value): StepPicture[] | undefined =>
      Array.isArray(value)
        ? value.slice(0, 16).flatMap((item) => {
            const parsed = stepPictureSchema.safeParse(item);
            return parsed.success ? [parsed.data] : [];
          })
        : undefined,
    )
    .optional(),
  /** Omitted file paths, with a count when the stored evidence includes it. */
  omitted_files: z
    .object({ count: z.number().int().positive().nullable() })
    .optional(),
  /** The command without its shell wrappers. */
  command: z.string().nullish(),
  /** A command's description from the harness or a plain-language tool label from the host. */
  description: z.string().nullish(),
  exit_code: z.number().int().nullish(),
  /** Where the command ran, when that is not the Chat's folder. */
  folder: z.string().nullish(),
  timed_out: z.boolean().optional(),
  duration_ms: z.number().nullish(),
  /** A search that finished and found nothing. */
  no_matches: z.boolean().optional(),
  /**
   * Whether the step has finished. Absent from older records: read as `done`.
   * `not_finished`: the turn ended first; `unknown`: contact was lost.
   */
  state: z
    .enum([
      "running",
      "done",
      "failed",
      "declined",
      "not_finished",
      "unknown",
      "blocked",
    ])
    .optional(),
  /** A note about the output, already readable. */
  result: z.string().nullish(),
  /** The output's last lines, all a view carries until the row opens. */
  output: z.string().nullish(),
  /** Set when `output` is only the last lines: where to read all of it. */
  full_output: z
    .object({ tool_id: z.string(), bytes: z.number().int().nonnegative() })
    .nullish(),
  /** Set when ticketd kept less output than the harness produced. */
  truncated: z
    .object({ kept_bytes: z.number(), total_bytes: z.number() })
    .nullish(),
  /** When the host recorded the call, for a running step's clock. */
  started_at: z.string().nullish(),
  /** Lines the step added and removed, when the harness said: its diffstat. */
  added_lines: z.number().int().nonnegative().nullish(),
  removed_lines: z.number().int().nonnegative().nullish(),
  /** The decision on the approval the harness asked for this step ("You declined this"). */
  decision: z.string().nullish(),
  /** A command that only calls ticketd, told as sentences; `command` is what runs. */
  ticketd: z.array(ticketdCallSchema).nullish(),
  /** Its approval waits in the dock, which is its only row until decided. */
  awaiting: z.boolean().optional(),
});
export type Step = z.infer<typeof stepSchema>;

const requestOptionSchema = z.object({
  id: z.string(),
  label: z.string(),
  description: z.string().nullish(),
  warning: z.string().nullish(),
  approval_scope: z
    .enum([
      "allow_once",
      "allow_for_session",
      "allow_always",
      "deny_once",
      "deny_always",
    ])
    .optional(),
});

/** One part of a question that has several, or that allows several answers. */
const requestPartSchema = z.object({
  id: z.string(),
  prompt: z.string(),
  /** Empty when the answer is written. */
  options: z.array(requestOptionSchema),
  multi_select: z.boolean(),
});
export type RequestPart = z.infer<typeof requestPartSchema>;

/**
 * `turn_id`: the turn that owns the item, when one does (a sub-agent's run is a
 * turn of its own, so its items carry the run's id). `owner`: the id of the
 * sub-agent (`SubAgent.id`) whose work the item is; absent or null means the
 * Chat's main agent. The main transcript shows only the main agent's items.
 */
const item = {
  id: z.string(),
  at: z.string(),
  turn_id: z.string().nullish(),
  owner: z.string().nullish(),
};

/** Who ended a stopped sub-agent. */
export const subAgentStopperSchema = z.enum([
  "person",
  "ticketd",
  "main_agent",
]);

/** What the Chat's harness lets ticketd show of its sub-agents. Defaults are a full-featured harness. */
export const subAgentCapabilitiesSchema = z.object({
  /** The harness reports the prompt the sub-agent was given (Codex does not). */
  brief: z.boolean().default(true),
  /** It reports the sub-agent's own messages (Antigravity does not). */
  text: z.boolean().default(true),
  /** It reports the sub-agent's own reasoning (Codex and Antigravity do not). */
  reasoning: z.boolean().default(true),
  /** It reports the model the sub-agent runs on. */
  model: z.boolean().default(true),
  /** It reports when the sub-agent finishes (Antigravity does not: it ends with the turn). */
  end: z.boolean().default(true),
  /** One sub-agent can be stopped alone (Stop one). */
  stop: z.boolean().default(false),
  /** A lost sub-agent can be resumed by the main agent (Claude Code). */
  resume: z.boolean().default(false),
  /** The loaded sub-agent explicitly accepts messages and steering from the person. */
  direct_message: z.boolean().default(false),
});
export type SubAgentCapabilities = z.infer<typeof subAgentCapabilitiesSchema>;

export const subAgentLinkedTicketSchema = z.object({
  id: z.string(),
  reference: z.string(),
  title: z.string(),
  status: z.string(),
  project_status: projectStatusRefSchema.optional(),
  trashed: z.boolean(),
});
export type SubAgentLinkedTicket = z.infer<typeof subAgentLinkedTicketSchema>;

const changedFileSchema = z.object({
  /** Relative to the Chat's folder, or with `~` for the home folder. */
  path: z.string(),
  /** The absolute path the host opens. */
  open_path: z.string(),
  kind: z.enum(["added", "modified", "deleted", "renamed"]),
  /** A renamed file's earlier path. */
  from: z.string().nullish(),
  /** Absent when the harness reported no line counts. */
  added_lines: z.number().int().nullish(),
  removed_lines: z.number().int().nullish(),
  /** The harness reported the change as made. */
  confirmed: z.boolean(),
});
export type ChangedFile = z.infer<typeof changedFileSchema>;

/**
 * One sub-agent of a Chat: started by the Chat's harness, not by the person. It
 * keeps one record across its runs (a resume adds a run); `status`, `started_at`
 * and `ended_at` are those of its latest run.
 */
export const subAgentSchema = z.object({
  /** Stable within the Chat; what `owner` and `parent` name. */
  id: z.string(),
  /** The harness's own id for it. */
  native_id: z.string().nullish(),
  /** The sub-agent that started this one; null or absent when the main agent did. */
  parent: z.string().nullish(),
  /** What the sub-agent is called: the harness's own description of the work. */
  title: z.string(),
  /** The kind the harness gave it ("Explore"). */
  type: z.string().nullish(),
  /** The model it ran, as readable words ("Claude Haiku 5.5"). */
  model: z.string().nullish(),
  status: subAgentStatusSchema,
  /** Who stopped it, when `status` is `stopped`. */
  stopped_by: subAgentStopperSchema.nullish(),
  /**
   * Why ticketd stopped it (`stopped_by` is `ticketd`): the host's StopReason
   * key, such as `turned_off`, `restore`, `time_limit`, `run_ended`, `trashed`,
   * `explicit_resume` or `storage_failed`. Absent: no reason is said.
   */
  stop_reason: z.string().nullish(),
  /** Why the latest run failed, when `status` is `failed` and the harness reported a reason. */
  detail: z.string().nullish(),
  /** The finished sub-agent's last complete answer, when reported. */
  result: z.string().nullish(),
  started_at: z.string(),
  ended_at: z.string().nullish(),
  /** How many runs it has had: 2 or more once it was resumed. */
  runs: z.number().int().positive().default(1),
  current_step: z.string().optional(),
  /** Both absent while steps it ran before the history shown are still being counted. */
  steps_count: z.number().int().nonnegative().optional(),
  files_changed: z.number().int().nonnegative().optional(),
  /** Working folder reported by the sub-agent's steps, only when it differs from the Chat's folder. */
  folder: z.string().nullish(),
  /** Files changed by this sub-agent, derived from its file records and completed edit steps. */
  files: z.array(changedFileSchema).optional(),
  usage: z.object({ total_tokens: z.number().int().nonnegative() }).optional(),
  /** What it was asked. `text` is absent when the harness does not report it. */
  brief: z
    .object({
      text: z.string().nullish(),
      /** Who asked: the main agent, or the sub-agent named by `parent`. */
      source: z.enum(["main_agent", "sub_agent"]),
    })
    .nullish(),
  /** Whether this sub-agent runs in the background beside the main agent's turn. */
  background: z.boolean().optional(),
  capabilities: subAgentCapabilitiesSchema.default({
    brief: true,
    text: true,
    reasoning: true,
    model: true,
    end: true,
    stop: false,
    resume: false,
    direct_message: false,
  }),
  linked_tickets: z.array(subAgentLinkedTicketSchema).optional(),
});
export type SubAgent = z.infer<typeof subAgentSchema>;

/** What a background task is: Shell, Monitor, MCP task, Workflow, Long-running, other. */
export const backgroundTaskKindSchema = z.enum([
  "command",
  "monitor",
  "mcp_task",
  "workflow",
  "daemon",
  "other",
]);
export type BackgroundTaskKind = z.infer<typeof backgroundTaskKindSchema>;

/** How a background task stands. */
export const backgroundTaskStateSchema = z.enum([
  "running",
  "completed",
  "failed",
  "stopped",
  /** ticketd quit while it ran: nothing says whether it still does. */
  "lost",
]);
export type BackgroundTaskState = z.infer<typeof backgroundTaskStateSchema>;

/** Who ended a stopped background task. */
export const backgroundTaskStopperSchema = z.enum([
  "person",
  "ticketd",
  "main_agent",
  "harness",
]);

/** Where a task's log comes from: stored by ticketd, a bounded file read, or nowhere. */
export const backgroundTaskOutputSourceSchema = z.enum(["rpc", "file", "none"]);

/**
 * One background task of a Chat: non-agent work the harness runs beside a turn.
 * Kinds `command`, `mcp_task` and `workflow` hold the Chat in Monitoring while they
 * run; `monitor` and `daemon` are a quiet indicator only.
 */
export const backgroundTaskSchema = z.object({
  /** Stable within the Chat. */
  id: z.string(),
  native_id: z.string(),
  kind: backgroundTaskKindSchema,
  state: backgroundTaskStateSchema,
  /** `SubAgent.id` of the owning sub-agent; null or absent for the Main Chat. */
  owner: z.string().nullish(),
  /** The Step (transcript item id) that started it, when known. */
  tool_id: z.string().nullish(),
  title: z.string(),
  command: z.string().nullish(),
  summary: z.string().nullish(),
  /** Who stopped it, when `state` is `stopped`. */
  stopped_by: backgroundTaskStopperSchema.nullish(),
  stop_reason: z.string().nullish(),
  started_at: z.string(),
  ended_at: z.string().nullish(),
  elapsed_ms: z.number().int().nonnegative().nullish(),
  /** Running, and the Chat's harness can stop one task alone: offer Stop. */
  stoppable: z.boolean().default(false),
  /** The log tab has output to show. */
  output_available: z.boolean().default(false),
  output_source: backgroundTaskOutputSourceSchema.default("none"),
  /** Claude Code's recorded output file: shown in the log footer, never read from here. */
  output_file: z.string().nullish(),
  /** The exit code, when the harness reported one. */
  exit_code: z.number().int().nullish(),
  /** The Harness that ran it, by name, when not the one the Chat is on now. */
  harness_name: z.string().optional(),
});
export type BackgroundTask = z.infer<typeof backgroundTaskSchema>;

/** One read of a task's log: `text` from `offset` on; ask again from `next_offset`. */
export const backgroundTaskOutputSchema = z.object({
  text: z.string(),
  /** Byte offset `text` starts at. */
  offset: z.number().int().nonnegative(),
  next_offset: z.number().int().nonnegative(),
  /** Bytes of output known now. */
  size: z.number().int().nonnegative(),
  /** The start was dropped to stay within the viewer's limit. */
  truncated: z.boolean(),
  /** The task ended and `next_offset` is its end: no more will come. */
  complete: z.boolean(),
});
export type BackgroundTaskOutput = z.infer<typeof backgroundTaskOutputSchema>;

const planStepSchema = z.object({
  text: z.string(),
  status: z.enum(["pending", "in_progress", "completed"]),
  /** What the harness shows while the step runs ("Running tests"). */
  active_label: z.string().nullish(),
});
export type PlanStep = z.infer<typeof planStepSchema>;

export type { ChatAttachment };

// The host classifies passive image bytes before constructing these URLs.
export const chatImageSource = z
  .string()
  .regex(/^data:image\/(?:png|jpeg|gif|webp|bmp);base64,[A-Za-z0-9+/]+={0,2}$/);

export const localFilePreviewSchema = lazySchema(() =>
  z
    .discriminatedUnion("kind", [
      z.object({ kind: z.literal("image"), src: chatImageSource }),
      z.object({ kind: z.literal("svg"), text: z.string() }),
      z.object({ kind: z.literal("text"), text: z.string() }),
      z.object({
        kind: z.literal("log"),
        text: z.string(),
        start: z.number().int().nonnegative(),
        total_bytes: z.number().int().nonnegative(),
        continued_from: z.number().int().nonnegative().optional(),
      }),
      z.object({
        kind: z.literal("recording"),
        media_type: z.string().regex(/^(?:audio|video)\/[a-z0-9+.-]+$/),
        recording_id: z.string().regex(/^[a-f0-9]{32}$/),
        total_bytes: z.number().int().positive(),
      }),
      z.object({ kind: z.literal("html"), text: z.string() }),
      z.object({ kind: z.literal("csv"), text: z.string() }),
      z
        .object({ kind: z.literal("pdf"), data_base64: z.base64() })
        .transform(({ kind, data_base64 }) => ({
          kind,
          bytes: Uint8Array.from(atob(data_base64), (byte) =>
            byte.charCodeAt(0),
          ),
        })),
      z.object({ kind: z.literal("spreadsheet"), content: spreadsheetSchema }),
      z.object({ kind: z.literal("word"), page: wordPageSchema }),
      z.object({
        kind: z.literal("archive"),
        entries: z
          .array(
            z.object({
              path: z.string(),
              size: z.number().int().nonnegative(),
              modified_date: z.string().optional(),
            }),
          )
          .max(2000),
      }),
      z.object({
        kind: z.literal("presentation"),
        content: presentationSchema,
      }),
      z.object({ kind: z.literal("unreadable"), reason: z.string() }),
      z.object({ kind: z.literal("unsupported") }),
    ])
    .and(
      z.object({
        refresh_id: z.string().optional(),
        archive_id: z
          .string()
          .regex(/^[a-f0-9]{32}$/)
          .optional(),
        refresh_version: z.number().int().nonnegative().optional(),
        refresh_paused: z.boolean().optional(),
        size: z.number().int().nonnegative().optional(),
        modified_ms: z.number().int().optional(),
        revision: z.string().optional(),
      }),
    ),
);
export type LocalFilePreview = z.infer<typeof localFilePreviewSchema>;

export const chatFileDiffSchema = z.object({
  path: z.string(),
  binary: z.boolean(),
  revision: z.string().optional(),
  baseline_missing: z.boolean().optional(),
  change: z.enum(["added", "deleted"]).optional(),
  hunks: z.array(
    z.object({
      old_start: z.number().int().nonnegative(),
      old_count: z.number().int().nonnegative(),
      new_start: z.number().int().nonnegative(),
      new_count: z.number().int().nonnegative(),
      lines: z.array(
        z.object({
          kind: z.enum(["context", "add", "remove"]),
          text: z.string(),
          no_newline: z.boolean().optional(),
        }),
      ),
    }),
  ),
});
export type ChatFileDiff = z.infer<typeof chatFileDiffSchema>;

export const turnChangesSchema = z.object({
  files: z.array(
    z.object({
      path: z.string(),
      paths: z.array(z.string()),
      anchor: z.string().optional(),
      from: z.string().nullable(),
      incomplete: z.boolean(),
      changed_again: z.boolean().optional(),
      change: z.enum(["added", "deleted"]).optional(),
      fold_reason: z.enum(["font", "generated", "lock_file"]).optional(),
      pictures: z
        .object({ before: chatImageSource, after: chatImageSource })
        .optional(),
      diffs: z.array(chatFileDiffSchema),
    }),
  ),
  commands: z.array(z.string().nullable()),
  incomplete: z.boolean(),
  choices: z.array(z.object({ id: z.string(), label: z.string() })).optional(),
  selected: z.string().optional(),
});
export type TurnChanges = z.infer<typeof turnChangesSchema>;

export const chatGitStatusSchema = z.object({
  is_git_repo: z.boolean(),
  branch: z.string().nullable(),
  detached: z.boolean(),
  ahead: z.number().int().nonnegative(),
  behind: z.number().int().nonnegative(),
  dirty_count: z.number().int().nonnegative(),
  staged_count: z.number().int().nonnegative(),
  dirty_added: z.number().int().nonnegative().default(0),
  dirty_removed: z.number().int().nonnegative().default(0),
  pr_url: z.string().nullable(),
});
export type ChatGitStatus = z.infer<typeof chatGitStatusSchema>;

export const chatGitCommitResultSchema = z.object({
  sha: z.string(),
  short_sha: z.string(),
  summary: z.string(),
  files_changed: z.number().int().nonnegative(),
  added: z.number().int().nonnegative(),
  removed: z.number().int().nonnegative(),
  status: chatGitStatusSchema,
});
export type ChatGitCommitResult = z.infer<typeof chatGitCommitResultSchema>;

export const chatAttachmentPreviewSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("view"), view: localFilePreviewSchema }),
  z.object({ kind: z.literal("image"), src: chatImageSource }),
  z.object({ kind: z.literal("pdf") }),
  z.object({ kind: z.literal("html"), text: z.string() }),
  z.object({ kind: z.literal("svg"), text: z.string() }),
  z.object({ kind: z.literal("text"), text: z.string() }),
  z.object({ kind: z.literal("unsupported") }),
]);

export type ChatAttachmentPreview =
  | Exclude<z.infer<typeof chatAttachmentPreviewSchema>, { kind: "pdf" }>
  | { kind: "pdf"; bytes: Uint8Array };
/**
 * A turn the person did not start (T-UB270): the harness resumed the main agent
 * after a sub-agent finished ("Started by Claude Code: sub-agent finished"), or
 * ticketd woke it ("Started by ticketd: sub-agent finished").
 */
export const turnOriginSchema = z.object({
  by: z.enum(["harness", "ticketd", "ticketd_continue"]),
  /** The `SubAgent.id` whose finishing started the turn; the line's title opens it. */
  sub_agent: z.string().nullish(),
});
export type TurnOrigin = z.infer<typeof turnOriginSchema>;

/**
 * What ticketd added to a message the person sent. `lost_sub_agents`: the sub-agents
 * that lost contact when ticketd quit, and the exact `text` it told the harness.
 */
export const messageNoteSchema = z.object({
  /** `lost_background_tasks` when only background tasks lost contact; `branched_files_changed` when branched from an earlier message. */
  kind: z.enum([
    "lost_sub_agents",
    "lost_background_tasks",
    "branched_files_changed",
  ]),
  /** `SubAgent.id`s the note names, in the order it names them. */
  sub_agents: z.array(z.string()).default([]),
  /** `BackgroundTask.id`s the note names, in the order it names them. */
  background_tasks: z.array(z.string()).default([]),
  text: z.string(),
});
export type MessageNote = z.infer<typeof messageNoteSchema>;

export const transcriptItemSchema = z.discriminatedUnion("kind", [
  z.object({
    ...item,
    kind: z.literal("user"),
    text: z.string(),
    /** `sending` is saved locally only; it is not evidence the harness has it. */
    /** `set_aside`: delivery stayed unknown and the person chose not to resend. */
    delivery: z.enum([
      "sending",
      "delivered",
      "not_sent",
      "uncertain",
      "set_aside",
    ]),
    /** Sent to steer a turn in progress: what follows is a new segment of it. */
    steer: z.boolean().optional(),
    /** Images sent with the message, kept as Attachments. */
    images: z.array(attachmentSchema).optional(),
    attachments: z.array(chatAttachmentSchema).optional(),
    /** What ticketd added to this message, shown under it ("With a note on 2 lost sub-agents"). */
    note: messageNoteSchema.nullish(),
    /** Set when a handoff sent this and nobody knows whether it arrived. */
    handoff: z
      .object({ to: handoverPartySchema, set_aside: z.boolean() })
      .optional(),
  }),
  z.object({
    ...item,
    kind: z.literal("response"),
    text: z.string(),
    /** `partial`: a crash lost the rest; never shown as a complete response. */
    state: z.enum(["streaming", "complete", "partial"]),
  }),
  z.object({ ...item, kind: z.literal("steps"), steps: z.array(stepSchema) }),
  z.object({
    ...item,
    kind: z.literal("records"),
    changes: z.array(recordChangeSchema),
    /** For each change, whether its record is now trashed or deleted. */
    gone: z.array(goneSchema.nullable()).nullish(),
    /**
     * The turn's changes up to this call, netted by the host (a ticket's status
     * moves become one move): what the receipt row says. `changes` stay raw, for
     * the fold's step rows. Absent from older hosts: the row says `changes`.
     */
    net: z.array(recordChangeSchema).nullish(),
    /** For each net change, as `gone` is for `changes`. */
    net_gone: z.array(goneSchema.nullable()).nullish(),
  }),
  /** When a turn started and ended, and how. It has no row of its own. */
  z.object({
    ...item,
    kind: z.literal("turn"),
    turn_id: z.string(),
    started_at: z.string(),
    ended_at: z.string().nullish(),
    /** The Harness that ran it. Absent from older hosts: the Chat's then counts. */
    harness: nameSchema.optional(),
    /** The model that answered it, by name; absent while it runs or when untold. */
    model: z.string().optional(),
    /** `stopped` by the person, `quit` with ticketd, `lost`: contact was lost. */
    outcome: z.enum([
      "active",
      "completed",
      "stopped",
      "quit",
      "failed",
      "lost",
    ]),
    /**
     * Who started the turn when the person did not. Absent: the person did, with
     * the message that opens the turn.
     */
    origin: turnOriginSchema.nullish(),
  }),
  z.object({
    ...item,
    kind: z.literal("request"),
    request: z.enum(["approval", "question"]),
    /** Worded by the host for the current state ("wants to" / "wanted to"). */
    title: z.string(),
    subject: z.string().nullish(),
    /** For an approval: why the harness asks, apart from what would run. */
    reason: z.string().nullish(),
    options: z.array(requestOptionSchema),
    free_text: z.boolean().default(false),
    /** A pending question's parts, when one choice or one text cannot answer it. */
    parts: z.array(requestPartSchema).nullish(),
    state: z.enum(["pending", "answered", "expired"]),
    /** For an answered request: "You allowed this once". */
    outcome: z.string().nullish(),
    /** For an answered question, the answer as given. */
    answer: z.string().nullish(),
    resolved_at: z.string().nullish(),
    /** An answered approval: the host tells its decision on the step it was asked for, so it has no row. */
    folded: z.boolean().nullish(),
    /** Exactly what would run, when the subject shortens it or says it as sentences. */
    command: z.string().nullish(),
    /** An execution folder that differs from the Chat’s folder. */
    folder: z.string().nullish(),
    /** A command that only calls ticketd, said after the title ("wants to"). */
    ticketd: z.array(ticketdCallSchema).nullish(),
    connector_approval: connectorApprovalSchema.optional(),
    proposed_edits: z.array(chatFileDiffSchema).optional(),
  }),
  z.object({
    ...item,
    kind: z.literal("marker"),
    /** `warning`: said by the harness; it folds with its turn. `note`: ticketd's own. */
    reason: z.enum([
      "stopped",
      // ticketd stopped the turn: it quit, Chat was turned off, a backup was
      // restored, the run was taken over, reached its time limit, or its step
      // ended; or the Chat was trashed, resumed, or its storage failed.
      "quit",
      "turned_off",
      "restore",
      "taken_over",
      "time_limit",
      "run_ended",
      "trashed",
      "explicit_resume",
      "storage_failed",
      "stop_unconfirmed",
      "failed",
      "note",
      "warning",
      /** The person stopped every running sub-agent while no turn ran. */
      "sub_agents_stopped",
    ]),
    /** Required reading for `failed` and `note`; optional detail otherwise. */
    message: z.string().nullish(),
    /** With `sub_agents_stopped`: how many sub-agents it stopped ("You stopped 2 sub-agents."). */
    count: z.number().int().positive().nullish(),
    /** A turn that failed at the provider's usage limit. */
    usage_limit: z.boolean().optional(),
  }),
  z.object({
    ...item,
    kind: z.literal("session"),
    history: z.enum([
      "none",
      "last_response",
      "last_messages",
      "all",
      "picked",
    ]),
    count: z.number().int().nonnegative(),
  }),
  /** Where the work changed hands, right before the message that did it. */
  z.object({
    ...item,
    kind: z.literal("handover"),
    handover_id: z.string(),
    from: handoverPartySchema,
    to: handoverPartySchema,
    /** How many parts went with the message. */
    parts: z.number().int().nonnegative(),
  }),
  /** One reasoning item. Times are milliseconds since the Unix epoch, as reported. */
  z.object({
    ...item,
    kind: z.literal("reasoning"),
    turn_id: z.string(),
    /** `not_finished`: the turn ended first; `unknown`: contact was lost. */
    state: z.enum(["running", "done", "not_finished", "unknown"]),
    started_at: z.number().nullish(),
    ended_at: z.number().nullish(),
    /** Only what the harness showed; absent when it showed nothing or redacted it. */
    text: z.string().nullish(),
    /** A heading the harness itself marked. */
    heading: z.string().nullish(),
  }),
  /**
   * One run of a sub-agent, as the row in its parent's transcript says it. The
   * row's `owner` is the parent sub-agent (absent: the main agent), so the main
   * transcript shows only direct sub-agents. A resumed sub-agent has one row
   * for each run, in the turn that started it.
   */
  z.object({
    ...item,
    kind: z.literal("sub_agent"),
    /** `SubAgent.id`; the record is in `ChatState.sub_agents`. */
    sub_agent: z.string(),
    /** Which run of the sub-agent this row is: 1, or 2 after a resume. */
    run: z.number().int().positive().default(1),
    /** Where this run stands. */
    status: subAgentStatusSchema,
    stopped_by: subAgentStopperSchema.nullish(),
    stop_reason: z.string().nullish(),
    /** Why this run failed, when `status` is `failed` and the harness reported a reason. */
    detail: z.string().nullish(),
    started_at: z.string(),
    ended_at: z.string().nullish(),
  }),
  /** A turn's plan as the harness last reported it. */
  z.object({
    ...item,
    kind: z.literal("plan"),
    turn_id: z.string(),
    /** `unconfirmed`: Stop was asked for and did not confirm. */
    state: z.enum(["running", "ended", "unconfirmed"]),
    steps: z.array(planStepSchema),
    explanation: z.string().nullish(),
  }),
  /** The files a turn changed. */
  z.object({
    ...item,
    kind: z.literal("files"),
    turn_id: z.string(),
    state: z.enum(["running", "ended"]),
    files: z.array(changedFileSchema),
  }),
]);
export type TranscriptItem = z.infer<typeof transcriptItemSchema>;
/** The transcript item of one kind: `ItemOf<"step">`. */
export type ItemOf<K extends TranscriptItem["kind"]> = Extract<
  TranscriptItem,
  { kind: K }
>;
/** Response item rendered in the transcript; consecutive responses carry all merged source IDs. */
export type ViewResponse = ItemOf<"response"> & {
  sourceIds?: readonly string[];
};

const contextSchema = z.object({
  /** Tokens in use. */
  used: z.number(),
  /** The window's size in tokens. */
  window: z.number(),
  /** What the harness says fills the window. */
  categories: z.array(z.object({ name: z.string(), tokens: z.number() })),
  /** Where the harness compacts on its own, in tokens. */
  compacts_at: z.number().nullish(),
  /** When it was reported, in milliseconds since the Unix epoch. */
  at: z.number(),
  compacted_at: z.number().nullish(),
});
export type ContextUsage = z.infer<typeof contextSchema>;

export const settingChangeSchema = z.object({
  value: z.string(),
  /** `held`: waits for the turn to end; then `sent`, then the outcome. */
  state: z.enum([
    "held",
    "sent",
    "applied",
    "refused",
    "unconfirmed",
    "unsupported",
  ]),
  reason: z.string().nullish(),
});
export type SettingChange = z.infer<typeof settingChangeSchema>;

/** One harness setting, as the harness reported it and ticketd lets it be chosen. */
const settingSchema = z.object({
  current: z.string().nullish(),
  options: z.array(
    z.object({
      id: z.string(),
      label: z.string(),
      description: z.string().nullish(),
      is_default: z.boolean(),
      resolved: z.string().nullish(),
      permission: z
        .enum(["read_only", "ask", "accept_edits", "full_access"])
        .nullish(),
      allowed: z.boolean(),
    }),
  ),
  changeable: z.boolean(),
  /** Why it cannot be changed, when it cannot. */
  reason: z.string().nullish(),
  applies_from: z.enum(["next_turn", "next_request"]),
  /** The model the harness says answered, when not the chosen one. */
  answered_by: z.string().nullish(),
  change: settingChangeSchema.nullish(),
});
export type HarnessSetting = z.infer<typeof settingSchema>;

const settingOptionSchema = settingSchema.shape.options.element;
export type SettingOption = z.infer<typeof settingOptionSchema>;

/** What one harness offers before any session, as the installed harness reported it. */
export const harnessOptionsSchema = z.object({
  harness_id: z.string(),
  models: z.array(
    settingOptionSchema.extend({
      /** Lowest first; `is_default` marks the model's own default, when said. */
      efforts: z.array(settingOptionSchema),
      /** The model an alias row runs, by name ("Default" runs "Opus 5.5"). */
      runs_as: z.string().nullish(),
    }),
  ),
  /** `current` is unset: before a session only the harness's own setting applies. */
  permission: settingSchema.nullish(),
  /** Why it reported nothing; the picker then offers its Default only. */
  unavailable: z.string().nullish(),
});
export type HarnessOptions = z.infer<typeof harnessOptionsSchema>;

export const targetCatalogSchema = z.object({
  options: harnessOptionsSchema.nullable(),
  error: z.string().nullable(),
  stale: z.boolean(),
  version: z.string().nullable(),
});

export const harnessSnapshotSchema = z.object({
  seq: z.number().int().nonnegative(),
  target_seq: z.number().int().nonnegative(),
  harness_id: z.string().min(1),
  account_id: z.string().uuid().optional(),
  status: harnessStatusSchema.nullable(),
  usage: targetUsageSchema.nullable(),
  catalog: targetCatalogSchema,
  paused: z.boolean(),
  removed: z.boolean(),
});
export type HarnessSnapshot = z.infer<typeof harnessSnapshotSchema>;

type PermissionKindWire = NonNullable<SettingOption["permission"]>;
type NarrowedSettingOption = NarrowFields<
  WireSettingOptionView,
  { permission: PermissionKindWire | null }
>;
type NarrowedSettingChange = NarrowFields<
  WireSettingChangeView,
  { state: SettingChange["state"] }
>;
type NarrowedSettingView = NarrowFields<
  WireSettingView,
  {
    options: NarrowedSettingOption[];
    applies_from: HarnessSetting["applies_from"];
    change: NarrowedSettingChange | null;
  }
>;
type NarrowedModelChoice = NarrowFields<
  WireModelChoiceView,
  { permission: PermissionKindWire | null; efforts: NarrowedSettingOption[] }
>;
type NarrowedHarnessOptionsView = NarrowFields<
  WireHarnessOptionsView,
  {
    models: NarrowedModelChoice[];
    permission: NarrowedSettingView | null;
  }
>;
type NarrowedTargetCatalogView = NarrowFields<
  WireTargetCatalogView,
  { options: NarrowedHarnessOptionsView | null }
>;
type NarrowedHarnessSnapshotView = NarrowFields<
  WireHarnessSnapshotView,
  {
    usage: WireTargetUsageView | null;
    catalog: NarrowedTargetCatalogView;
  }
>;

// Compile-time checks pairing Zod schemas with the generated ts-rs wire types.
export type ValidatedHarnessStatusWire = ValidatedWire<
  typeof harnessStatusSchema,
  WireHarnessStatus
>;
export type ValidatedHarnessInfoWire = ValidatedWire<
  typeof harnessInfoSchema,
  WireHarnessInfo
>;
export type ValidatedHarnessReadinessWire = ValidatedWire<
  typeof harnessReadinessSchema,
  WireHarnessReadiness
>;
export type ValidatedHarnessUsageWire = ValidatedWire<
  typeof harnessUsageSchema,
  WireHarnessUsage
>;
export type ValidatedHarnessUsageUpdateWire = ValidatedWire<
  typeof harnessUsageUpdateSchema,
  WireHarnessUsageUpdate
>;
export type ValidatedHarnessOptionsWire = ValidatedWire<
  typeof harnessOptionsSchema,
  NarrowedHarnessOptionsView
>;
export type ValidatedHarnessSnapshotWire = ValidatedWire<
  typeof harnessSnapshotSchema,
  NarrowedHarnessSnapshotView
>;

export const harnessSkillSchema = z.object({
  name: z.string().min(1),
  description: z.string(),
});
export type HarnessSkill = z.infer<typeof harnessSkillSchema>;

export const codexAccountSchema = z.object({
  id: z.uuid(),
  name: z.string().min(1),
});
export type CodexAccount = z.infer<typeof codexAccountSchema>;

export const chatStateSchema = z.object({
  codex_account: codexAccountSchema
    .extend({ can_restore: z.boolean().optional() })
    .optional(),
  id: z.string(),
  title: z.string(),
  harness: z.object({
    id: z.string(),
    name: z.string(),
    mark_id: z.string().optional(),
    /** One sentence on the harness's own effective permission setting. */
    permissions: z.string().nullish(),
  }),
  folder: z.object({
    path: z.string(),
    name: z.string(),
    managed: z.boolean(),
    missing: z.boolean(),
    /** Titles of other Chats running in the same folder. */
    shared_with: z.array(
      z.object({
        id: z.string(),
        title: z.string(),
        retention: retentionZodSchema,
      }),
    ),
    /** The git branch checked out there, read by the host; absent outside a repository. */
    branch: z
      .object({
        kind: z.enum(["branch", "detached", "unreadable"]),
        name: z.string().nullish(),
      })
      .nullish(),
    project: projectRefSchema.nullish(),
  }),
  retention: retentionZodSchema,
  activity: activitySchema,
  problem: problemSchema.nullish(),
  storage_problem: problemSchema.nullish(),
  /** What the harness is doing now, for the working line. */
  doing: z.object({ label: z.string(), since: z.string() }).nullish(),
  /** Working, but the harness session is still opening: resuming the Chat's native session, or starting one. */
  opening: z.enum(["resume", "start"]).nullish(),
  /** The view reattached to live work and is still receiving what it missed. */
  catching_up: z.boolean().default(false),
  saving_history: z.boolean().optional(),
  /** Whether Send can reach the turn in progress; otherwise input is queued. */
  steering: z.object({
    available: z.boolean(),
    images_refused: z.boolean().optional(),
    /** What steering does to running work, as the harness defines it. */
    effect: z.string().nullish(),
    /** A steer aborts the tool the agent is running (Claude), not just joins after it. */
    interrupts_tools: z.boolean().optional(),
  }),
  /** Stop was asked for and the turn has not ended; Stop waits. Not set once unconfirmed. */
  stopping: z.boolean().default(false),
  /** The harness still has a retained shutdown to retry after the Chat goes idle. */
  can_retry_stop: z.boolean().default(false),
  links: z.array(linkedRecordSchema),
  queue: z.array(
    z.object({
      id: z.string(),
      text: z.string(),
      attachments: z.array(chatAttachmentSchema).optional(),
      editing: z.boolean().optional(),
      /** Sent to steer, and the harness did not take it: the host's reason. */
      refused_steer: z.string().nullish(),
      from_design: z.boolean().optional(),
    }),
  ),
  /** Messages a handoff left waiting, which the person sends by hand. */
  held: z.array(heldMessageSchema).optional(),
  queue_paused: z.boolean(),
  /** The live session's context window; absent until the harness reports it. */
  context: contextSchema.nullish(),
  /** The guide sent with this Chat's first message and its current availability. */
  workflow_guide: z
    .object({
      document_id: z.string(),
      title: z.string(),
      changed: z.boolean(),
      available: z.boolean(),
      project_id: z.string().optional(),
      project_name: z.string().optional(),
    })
    .nullable()
    .default(null),
  workflow_guide_source: guideSourceSchema.optional(),
  /** The live session's settings, for the composer's pickers (#368). */
  settings: z
    .object({
      model: settingSchema.nullish(),
      effort: settingSchema.nullish(),
      permission: settingSchema.nullish(),
    })
    .nullish(),
  unseen: z.boolean(),
  muted: z.boolean(),
  pinned: z.boolean().optional(),
  /** Whether this Chat offers a composer under its current capabilities. */
  has_composer: z.boolean(),
  /** An ended Automation step with no agent work to take over. */
  automation_ended_without_work: z.boolean().optional(),
  /** Linked records now in the trash: a mention of one reads "(in Trash)". */
  trashed_links: z.array(z.string()).default([]),
  /** The slash commands the live session's harness lists; `/` opens only with some. */
  commands: z
    .array(z.object({ name: z.string(), description: z.string().nullish() }))
    .default([]),
  /** The last transcript item the person had in view, kept by the host: the New marker goes after it. */
  read_through: z.string().nullish(),
  /** Every sub-agent the harness started in this Chat, oldest first. */
  sub_agents: z.array(subAgentSchema).default([]),
  /** Every background task of this Chat, oldest first; empty or absent when none. */
  background_tasks: z.array(backgroundTaskSchema).default([]),
  /**
   * Whether a main-agent turn is running. Absent or null: what `activity` says
   * (working or waiting means a turn runs). `false` while `activity` is working
   * or waiting means only sub-agents run: the composer says "Message {Harness}"
   * and sends a new turn, Stop all says "Stop 2 sub-agents", and the transcript
   * has no working line (the strip is the live signal).
   */
  turn_running: z.boolean().nullish(),
  /**
   * Set while ticketd keeps a note on lost sub-agents for the person's next
   * message: the tray says so. Cleared when the message is sent (the note then
   * shows on that message as `note`).
   */
  restart_notice: z
    .object({
      /** `SubAgent.id`s that lost contact when ticketd quit. */
      sub_agents: z.array(z.string()).default([]),
      /** `BackgroundTask.id`s that lost contact when ticketd quit. */
      background_tasks: z.array(z.string()).default([]),
      /** The harness can resume the sub-agents (Claude Code); Codex cannot. */
      resume: z.boolean(),
    })
    .nullish(),
  /** RFC 3339 UTC time when ticketd will continue this Chat after a usage limit resets. */
  continue_at: z.string().nullish(),
  /** The handoff that holds this Chat; absent without one. */
  handover: handoverStateSchema.optional(),
  /** Private replies nobody was given yet, without a handoff to hold them. */
  waiting_replies: z.array(waitingReplySchema).optional(),
  agent_name: z.string().optional(),
  for_this_chat_only: z.boolean().optional(),
  /** In a Chat that was handed over: the messages since, all a fresh session gets by itself. */
  messages_since_handover: z.number().int().nonnegative().optional(),
  /** Source Chat and message when this Chat branched from an earlier message. */
  continued_from: z
    .object({
      chat_id: z.string(),
      title: z.string(),
      message_id: z.string(),
      retention: z.enum(["active", "archived", "trashed"]),
      available: z.boolean(),
    })
    .nullish(),
  /** Main-lane turn-starting user message IDs that currently offer Edit. */
  editable_message_ids: z.array(z.string()).optional(),
});
export type ChatState = z.infer<typeof chatStateSchema>;

export const chatSnapshotSchema = z.object({
  chat: chatStateSchema,
  items: z.array(transcriptItemSchema),
  earlier: z.boolean().optional(),
  history_start: z.number().int().nullish(),
  /** Sequence number of the last change the snapshot includes. */
  cursor: z.number().int().nonnegative(),
});
export type ChatSnapshot = z.infer<typeof chatSnapshotSchema>;

/**
 * One entry of a Chat's ordered change log. `seq` rises by one per change; a
 * subscriber that sees a gap, or a `resync`, reopens the Chat for a snapshot.
 */
/** A page strictly before the view's previous history start. */
const chatHistoryChangeSchema = z.object({
  seq: z.number(),
  kind: z.literal("history"),
  history_start: z.number().int(),
  earlier: z.boolean(),
  items: z.array(transcriptItemSchema),
});

// These fields use documented string vocabularies in Rust, validated by the
// renderer. Every other wire field still passes through the regular check.
type NarrowFields<Wire, Fields> = {
  [K in keyof Wire]: K extends keyof Fields ? Wire[K] & Fields[K] : Wire[K];
};
type HistoryCall = NarrowFields<
  WireCall,
  {
    verb: TicketdCall["verb"];
    words: NarrowFields<
      WireWord,
      { record: NonNullable<TicketdCall["words"][number]["record"]> | null }
    >[];
  }
>;
type HistoryStep = NarrowFields<
  WireStep,
  {
    kind: Step["kind"];
    variant: NonNullable<Step["variant"]> | null;
    state: NonNullable<Step["state"]>;
    ticketd: HistoryCall[] | null;
  }
>;
type TranscriptInput = z.input<typeof transcriptItemSchema>;
type HistoryVariant<K extends TranscriptInput["kind"]> = Extract<
  TranscriptInput,
  { kind: K }
>;
type HistoryFields = {
  user: Pick<HistoryVariant<"user">, "delivery">;
  response: Pick<HistoryVariant<"response">, "state">;
  steps: { steps: HistoryStep[] };
  records: {
    gone: (z.infer<typeof goneSchema> | null)[];
    net_gone: (z.infer<typeof goneSchema> | null)[];
  };
  turn: Pick<HistoryVariant<"turn">, "outcome"> & {
    origin: NarrowFields<
      WireOrigin,
      Pick<NonNullable<HistoryVariant<"turn">["origin"]>, "by">
    >;
  };
  request: Pick<HistoryVariant<"request">, "request" | "state"> & {
    ticketd: HistoryCall[] | null;
  };
  marker: Pick<HistoryVariant<"marker">, "reason">;
  session: Pick<HistoryVariant<"session">, "history">;
  sub_agent: Pick<HistoryVariant<"sub_agent">, "status" | "stopped_by">;
  reasoning: Pick<HistoryVariant<"reasoning">, "state">;
  plan: Pick<HistoryVariant<"plan">, "state">;
  files: Pick<HistoryVariant<"files">, "state"> & {
    files: NarrowFields<WireFile, Pick<ChangedFile, "kind">>[];
  };
};
type HistoryItem<Wire extends WireChatHistoryChange["items"][number]> =
  Wire extends { kind: keyof HistoryFields }
    ? NarrowFields<Wire, HistoryFields[Wire["kind"]]>
    : Wire;
type ChatHistoryChange = ValidatedWire<
  typeof chatHistoryChangeSchema,
  NarrowFields<
    WireChatHistoryChange,
    {
      items: HistoryItem<WireChatHistoryChange["items"][number]>[];
    }
  >
>;

export const chatChangeSchema = z.discriminatedUnion("kind", [
  /** Adds the item, or replaces the one with the same id. */
  z.object({
    seq: z.number(),
    kind: z.literal("item"),
    item: transcriptItemSchema,
    /** A new row that stands before this one, not at the end. */
    before: z.string().optional(),
  }),
  /** Streamed text appended to a response. */
  z.object({
    seq: z.number(),
    kind: z.literal("text"),
    item_id: z.string(),
    text: z.string(),
  }),
  z.object({ seq: z.number(), kind: z.literal("chat"), chat: chatStateSchema }),
  chatHistoryChangeSchema,
  /** The cursor is older than the kept log, or the subscriber fell behind. */
  z.object({ seq: z.number(), kind: z.literal("resync") }),
]);
export type ChatChange =
  | Exclude<z.infer<typeof chatChangeSchema>, { kind: "history" }>
  | ChatHistoryChange;

export type LinkRef = { kind: LinkedRecord["kind"]; id: string };

/** A file or folder in a Chat's folder; `path` is relative, with `/` separators. */
export const folderFileSchema = z.object({
  path: z.string(),
  folder: z.boolean(),
});
export type FolderFile = z.infer<typeof folderFileSchema>;

/**
 * A created Chat. `send_error` says why its first message was not saved: the
 * Chat exists, so the interface opens it with the unsent text in its composer.
 */
export const createdChatSchema = z.object({
  chat_id: z.string(),
  send_error: z.string().nullish(),
});
export type CreatedChat = z.infer<typeof createdChatSchema>;

const linkedTicketSchema = linkedRecordSchema.options[0];
/** What New Chat offers while its box is empty, chosen by the host from local records. */
export const suggestionSchema = z.discriminatedUnion("kind", [
  z.object({
    kind: z.literal("continue"),
    ticket: linkedTicketSchema,
    at: z.string().nullish(),
  }),
  z.object({
    kind: z.literal("review"),
    ticket: linkedTicketSchema,
    at: z.string().nullish(),
  }),
  /** `count` unread Inbox entries about the linked tickets; `at` is the newest. */
  z.object({
    kind: z.literal("triage"),
    count: z.number().int().positive(),
    links: z.array(linkedTicketSchema),
    at: z.string(),
  }),
]);
export type Suggestion = z.infer<typeof suggestionSchema>;
export type RequestAnswer =
  | { option_id: string }
  | { text: string }
  | { answers: { question_id: string; values: string[] }[] };
export type HistorySelection =
  | { kind: "none" }
  | { kind: "last_response" }
  | { kind: "last_messages"; count: number }
  | { kind: "all" }
  | { kind: "picked"; ids: string[] };

export type DocumentSelection =
  | (Pick<ItemOf<"response">, "kind" | "text"> & {
      sourceIds?: readonly string[];
    })
  | Pick<ItemOf<"plan">, "kind" | "steps" | "explanation">;

export type QueueEditSave = { commandId: string; messageIds: string[] };
export type QueueEditStatus = { saved: string[]; removed: string[] };

export type DroppedChatFiles = {
  id: string;
  names: string[];
  position: { x: number; y: number };
};

export const codexSignInOutcomeSchema = z.enum([
  "different_account",
  "cleanup_failed",
  "name_in_use",
  "signed_in",
  "canceled",
  "failed",
  "browser_failed",
  "verification_failed",
  "timed_out",
  "unavailable",
  "update_required",
]);
export type CodexSignInOutcome = z.infer<typeof codexSignInOutcomeSchema>;
export const codexSignInProgressSchema = z.enum(["started", "browser_opened"]);
type CodexSignInProgress = z.infer<typeof codexSignInProgressSchema>;

export const sharedNotesSchema = z.object({
  message_id: z.string(),
  notes: z.array(
    z.object({
      note_id: z.string(),
      board_id: z.string(),
      body: z.string(),
      color: z.string().nullable(),
      changed: z.boolean(),
      gone: z.boolean(),
    }),
  ),
});
export type ChatSharedNotes = z.infer<typeof sharedNotesSchema>;
export type SharedNote = ChatSharedNotes["notes"][number];

export interface ChatClient {
  overview(): Promise<ChatOverview>;
  /** Fires when any Chat's summary changes; never tied to the workspace poll. */
  subscribeOverview(listener: (overview: ChatOverview) => void): Unsubscribe;
  listChats(scope: Retention): Promise<ChatSummary[]>;
  listAttentionChats(): Promise<AttentionChats>;
  /** Reads shared installation and sign-in readiness, forcing a fresh check when requested. */
  harnesses(force?: boolean, readinessOnly?: boolean): Promise<HarnessStatus[]>;
  harnessSnapshots?(): Promise<HarnessSnapshot[]>;
  onHarnessSnapshot?(
    listener: (snapshot: HarnessSnapshot) => void,
  ): Unsubscribe;
  refreshHarnessTarget?(
    harnessId: string,
    options?: { accountId?: string; force?: boolean; withUsage?: boolean },
  ): Promise<HarnessSnapshot>;
  onHarnessReadiness?(
    listener: (update: HarnessReadiness) => void,
  ): Unsubscribe;
  trackCodexAccounts?(accountIds: string[]): Promise<HarnessReadiness[]>;
  signInToCodex(
    attempt: string,
    onProgress: (progress: CodexSignInProgress) => void,
    name?: string,
    accountId?: string,
    restoreChatId?: string,
  ): Promise<CodexSignInOutcome>;
  codexAccounts(): Promise<CodexAccount[]>;
  codexDefaultAccount(): Promise<string | null>;
  setCodexDefaultAccount(accountId: string | null): Promise<void>;
  removeCodexAccount(accountId: string): Promise<void>;
  retryCodexCleanup(accountId: string): Promise<void>;
  pendingCodexCleanup?(): Promise<string[]>;
  codexAccountReady(accountId: string): Promise<boolean | null>;
  cancelCodexSignIn(attempt: string): Promise<void>;
  /** Compiled-in harness data, without probing installations or starting Chat. */
  harnessCatalog(): Promise<HarnessInfo[]>;
  /** What a harness offers before a session; asked of the harness once per version. */
  harnessOptions(
    harnessId: string,
    codexAccountId?: string,
    force?: boolean,
  ): Promise<HarnessOptions>;
  harnessSkills(
    harnessId: string,
    folder: string | null,
    codexAccountId?: string,
  ): Promise<HarnessSkill[]>;
  /** The native folder dialog; null when dismissed. */
  pickFolder(): Promise<string | null>;
  /** Registered Project checkouts on this computer. */
  listProjectFolders(): Promise<ProjectFolder[]>;
  /** How many Chats already run in the folder. */
  folderUse(path: string): Promise<number>;
  /** The Project whose checkout holds `path`, for New Chat's folder button. */
  folderProject(path: string): Promise<ProjectRef | null>;
  /** Locally available refs for a registered Git checkout. */
  worktreeBranchChoices(path: string): Promise<WorktreeBranchChoices | null>;
  worktreeFolders(): Promise<WorktreeFolder[]>;
  /** A Project's folder on this computer, for New Chat when it is linked; null without one. */
  projectFolder(projectId: string): Promise<string | null>;
  /**
   * `folder: null` asks for a managed folder. `command_id` is a UUID made once
   * per request and repeated only when the very same request is sent again,
   * which then finds the same Chat; a changed request needs a new one.
   */
  createChat(input: {
    /** Set when this first message starts a saved Agent's Home Chat. */
    home?: {
      agent_id: string;
      replaces: string | null;
      /** Context sections the first message leaves out. */
      excluded?: string[];
    };
    command_id: string;
    harness_id: string;
    codex_account_id?: string;
    folder: string | null;
    new_worktree?: NewWorktree;
    worktree_id?: string;
    links: LinkRef[];
    message: string;
    attachments?: ChatAttachmentInput[];
    /** Whiteboard notes that go with the first message. */
    notes?: string[];
    /** New Design: the first message is its request. */
    new_design?: boolean;
    /** The Whiteboard board the Chat is started beside. */
    board?: string;
    /** The template draft the Chat builds, and can change nothing else of. */
    template_draft?: string;
    /** New Chat's picks: option ids the harness offered. Unset keeps its own setting. */
    model?: string;
    effort?: string;
    permission?: string;
  }): Promise<CreatedChat>;
  /** Branches an earlier turn-starting message into a new Chat without modifying the source Chat. */
  branchFromMessage?(input: {
    command_id: string;
    source_chat_id: string;
    message_id: string;
    message: string;
    links?: LinkRef[];
    source_attachment_ids?: string[];
    /** The Whiteboard notes that go with the message. */
    notes?: string[];
    attachments?: ChatAttachmentInput[];
    model?: string;
    effort?: string;
    permission?: string;
  }): Promise<CreatedChat>;
  /**
   * Asks an Agent on another Chat app, in a new Chat that continues `chat_id`.
   * `command_id` works as it does for {@link ChatClient.createChat}.
   */
  continueChat?(
    input: ContinueChatInput,
    commentGuard?: CommentSendGuard,
  ): Promise<CreatedChat>;
  /**
   * Starts the Agent assigned to a ticket, in a Chat of its own with the ticket
   * linked. One start is one Chat, so a repeat answers with it.
   */
  startTicketAgent?(input: StartTicketInput): Promise<CreatedChat>;
  /** Give each open request its own signal to cancel and claim its feed. */
  openChat(
    id: string,
    signal?: AbortSignal,
    history?: { start: number },
  ): Promise<ChatSnapshot>;
  /** Delivers one earlier page on the open view's feed. */
  loadEarlier(id: string, before: number, signal: AbortSignal): Promise<void>;
  /** Changes after `cursor`, in order. Use the same signal as the open. */
  subscribe(
    id: string,
    cursor: number,
    listener: (change: ChatChange) => void,
    signal?: AbortSignal,
  ): Unsubscribe;
  /**
   * Starts a turn, or steers the one in progress; the host queues it when steering is known not to have been accepted.
   * `links` are the records the message mentions or quotes: linked as it is sent (spec 21.4).
   */
  send(
    id: string,
    text: string,
    links?: LinkRef[],
    attachments?: ChatAttachmentInput[],
    queueEdit?: QueueEditSave,
    /** The saved Agent this message is for; the Chat's own Harness otherwise. */
    recipient?: string,
    /** Context sections this one message leaves out. */
    excluded?: string[],
    /** Whiteboard notes that go with it, as they are now. */
    notes?: string[],
    commentGuard?: CommentSendGuard,
  ): Promise<void>;
  /** Reuse the exact saved input and its attachments for the failed turn. */
  retryMessage?(
    id: string,
    turnId: string,
    messageId: string,
    attachmentIds: readonly string[],
  ): Promise<void>;
  /** The notes each message shared. Refetch on `revision`. */
  sharedNotes?(id: string): Promise<ChatSharedNotes[]>;
  /** Who has the Chat and who could take over, with what stands in the way. */
  handoverChoices?(chatId: string): Promise<HandoverChoices>;
  /** What the destination would get. Saves nothing, and works while a Turn runs. */
  previewHandover?(input: PreviewHandover): Promise<HandoverPreview>;
  /** Saves the message with its handoff and answers its ID. Safe to repeat. */
  sendHandover?(input: SendHandover): Promise<string>;
  /** Stops the outgoing side, so that the waiting message goes. */
  takeOverNow?(handoverId: string): Promise<void>;
  /** Start, Try again: agrees to everything as it is now. */
  startHandover?(handoverId: string, expectedRevision?: string): Promise<void>;
  /** The message with its files and choices, cancelling its handoff. */
  takeBackHandover?(handoverId: string): Promise<TakenBack>;
  /** Looks again at what the outgoing side still has running. Safe to repeat. */
  checkHandover?(chatId: string): Promise<HandoverCheck>;
  cancelHandover?(handoverId: string): Promise<void>;
  /** Gives up on a message nobody can say arrived. It is never sent again. */
  setAsideHandover?(handoverId: string): Promise<HandoverSetAside>;
  /** Stops one thing the outgoing side still runs. The handoff goes on. */
  stopHandoverWork?(chatId: string, workId: string): Promise<HandoverCheck>;
  /** What went with an accepted handoff's first message. */
  handoverSent?(handoverId: string): Promise<HandoverSent>;
  /** Sends a message a handoff left waiting. One `command_id` per click. */
  sendHeld?(input: SendHeld): Promise<void>;
  /** The text of a waiting reply. From then on it is the person's to pass on. */
  readWaitingReply?(chatId: string, adviceId: string): Promise<string>;
  /** What each message sent from a Design took along. */
  sentDesigns?(id: string): Promise<DesignSentLine[]>;
  /** Who this Chat can address and which of its inputs were addressed. */
  agents?(id: string): Promise<ChatAgents>;
  /** Exactly what a message typed now would be given, in order. Reads only. */
  previewContext?(ask: ContextAsk): Promise<ContextSection[]>;
  captureAttachment(file: File): Promise<ChatAttachmentInput>;
  onDroppedFiles(listener: (drop: DroppedChatFiles) => void): () => void;
  captureDroppedFile(
    batch: string,
    index: number,
  ): Promise<ChatAttachmentInput>;
  attachmentPreview(
    id: string,
    attachmentId: string,
  ): Promise<ChatAttachmentPreview>;
  exportAttachment(id: string, file: ChatAttachment): Promise<void>;
  queue(
    id: string,
    text: string,
    links?: LinkRef[],
    attachments?: ChatAttachmentInput[],
    queueEdit?: QueueEditSave,
    recipient?: string,
    excluded?: string[],
    notes?: string[],
    commentGuard?: CommentSendGuard,
  ): Promise<void>;
  /** The Chats outside the trash linked to one record. Refetch on `revision`. */
  linkedTo(link: LinkRef): Promise<ChatSummary[]>;
  /**
   * The agents at work on one ticket, in display order (T-UB271 reads it,
   * T-UB238 supplies it). Refetch on `revision`; an empty list is no agent at work.
   */
  ticketAgents(ticketId: string): Promise<TicketAgent[]>;
  dismissTicketWork(id: string): Promise<void>;
  /** Files and folders under `folder` matching `query`, for the composer's `@` menu. */
  folderFiles(folder: string, query: string): Promise<FolderFile[]>;
  removeQueued(id: string, queuedId: string): Promise<void>;
  reorderQueued(
    id: string,
    expectedOrder: string[],
    order: string[],
  ): Promise<void>;
  editQueued(
    id: string,
    queuedId: string,
  ): Promise<{ text: string; attachments: ChatAttachmentInput[] }>;
  /** Reads save receipts and checks whether explicitly removed originals still exist. */
  checkQueueEdits(
    id: string,
    saves: string[],
    removals: string[],
  ): Promise<QueueEditStatus>;
  /** Holds the original message for editing after the draft displays its snapshot. */
  confirmQueueEdit(
    id: string,
    queuedId: string,
    transferId: string,
  ): Promise<boolean>;
  resumeQueue(id: string): Promise<void>;
  /** Sends one queued message now, alone: it steers the turn or starts one; a paused queue stays paused. */
  sendQueuedNow(id: string, queuedId: string): Promise<void>;
  stop(id: string): Promise<void>;
  /** Stops one sub-agent, where its record's `capabilities.stop` allows. No confirmation. */
  stopSubAgent(id: string, subAgent: string): Promise<void>;
  /** Stops one background task, where its record's `stoppable` allows. No confirmation. */
  stopBackgroundTask(id: string, task: string): Promise<void>;
  /** Reads a task's log from `offset` (default 0); rejects `stale` for an unknown task. */
  backgroundTaskOutput(
    id: string,
    task: string,
    offset?: number,
  ): Promise<BackgroundTaskOutput>;
  /** Sends directly to a loaded sub-agent whose capability confirms support. */
  sendSubAgent(
    id: string,
    subAgent: string,
    text: string,
    commentGuard?: CommentSendGuard,
  ): Promise<void>;
  /** Rejects with a `stale` ChatError unless the request is the live one. */
  answer(id: string, requestId: string, answer: RequestAnswer): Promise<void>;
  /** The person's decision about a submission that may or may not have arrived. */
  resolveUncertain(
    id: string,
    messageId: string,
    decision: "resend" | "discard" | "undo_discard",
  ): Promise<void>;
  /** Re-probes whatever blocked the Chat. */
  checkAgain(id: string): Promise<void>;
  /** Schedules one continuation after a usage limit resets (RFC 3339 UTC in the future). */
  scheduleContinue(id: string, continueAt: string): Promise<void>;
  /** Cancels a scheduled continuation after a usage limit reset. */
  cancelContinue(id: string): Promise<void>;
  setFolder(id: string, path: string): Promise<void>;
  rename(id: string, title: string): Promise<void>;
  archive(id: string): Promise<void>;
  unarchive(id: string): Promise<void>;
  trash(id: string): Promise<void>;
  restore(id: string): Promise<void>;
  /** Title search over tickets, Documents and Projects. */
  searchRecords(query: string): Promise<LinkedRecord[]>;
  addLink(id: string, link: LinkRef): Promise<void>;
  removeLink(id: string, link: LinkRef): Promise<void>;
  setSubAgentTicketLink(
    chatId: string,
    subAgentId: string,
    ticketId: string,
    present: boolean,
  ): Promise<void>;
  /** Continues the same Chat in a fresh harness session started with the chosen history. */
  resume(id: string, history: HistorySelection): Promise<void>;
  /**
   * Uses `value` for a harness setting from the next turn. While a turn runs
   * the change is held until it ends. Resolves to where it stands.
   */
  changeSetting(
    id: string,
    setting: "model" | "effort" | "permission",
    value: string,
  ): Promise<SettingChange>;
  /** Opens the Chat's folder itself in the file manager. */
  openFolder(id: string): Promise<void>;
  /** Reads live Git branch, ahead/behind, dirty/staged counts, and safe HTTPS PR URL. */
  gitStatus(id: string): Promise<ChatGitStatus>;
  /** Stages and commits working tree changes without pushing. */
  gitCommit(id: string, message: string): Promise<ChatGitCommitResult>;
  /** Opens a hosted HTTPS compare/PR link in the default browser and returns the URL. */
  gitOpenPr(id: string, branch?: string): Promise<string>;
  /**
   * Opens a file in the Chat's folder in the system's default app: one a step
   * named (relative to the folder) or one a turn changed (absolute). Fails with
   * `gone` when the file is no longer there. With a recording ID only the checked
   * original is eligible, regardless of the supplied path.
   */
  openFile(
    id: string,
    path: string,
    reveal?: boolean,
    recordingId?: string,
    refreshId?: string,
  ): Promise<void>;
  /** A passive image inside this Chat's folder, validated by the host. */
  readLocalImage(id: string, path: string): Promise<string>;
  readStepPicture(
    chatId: string,
    id: string,
    original: boolean,
  ): Promise<Uint8Array>;
  listStepPictures(chatId: string): Promise<StepPictureAvailability[]>;
  turnScreenshots(
    chatId: string,
    stepId: string,
  ): Promise<TurnScreenshotReport>;
  compareStepPictures(
    chatId: string,
    stepId: string,
    before: string,
    after: string,
  ): Promise<PictureComparison>;
  hasLocalFile(id: string, path: string): Promise<boolean | "ask">;
  previewLocalFile(id: string, path: string): Promise<LocalFilePreview>;
  checkFileCommentRevision(
    chatId: string,
    path: string,
    revision: string,
  ): Promise<void>;
  validateLineComments(
    chatId: string,
    comments: LineCommentAnchor[],
    recipient?: string,
  ): Promise<string | null>;
  previewArchiveEntry(
    id: string,
    archiveId: string,
    path: string,
  ): Promise<LocalFilePreview>;
  openRecording(id: string, recordingId: string): Promise<string>;
  closeRecording(recordingId: string): Promise<void>;
  closeFilePreview(id: string, refreshId: string): Promise<void>;
  refreshFile(
    id: string,
    refreshId: string,
    before?: number,
    viewedVersion?: number,
  ): Promise<LocalFilePreview | null>;
  previewClickedFile(
    id: string,
    path: string,
  ): Promise<LocalFilePreview | null>;
  /** One bounded unified diff, preferring the captured patch of a Step or files report. */
  fileDiff(id: string, path: string, toolId?: string): Promise<ChatFileDiff>;
  turnChanges(
    id: string,
    toolId: string | null,
    scope?: string,
  ): Promise<TurnChanges>;
  ticketCommitChanges(
    ticketId: string,
    evidenceId: string,
  ): Promise<TurnChanges>;
  /** A step's whole output, which views carry only the last lines of; null when there is none. */
  stepOutput(id: string, toolId: string): Promise<string | null>;
  /** Save a response or checklist when its contents are committed. */
  saveAsDocument(
    id: string,
    itemId: string,
    title: string,
    selection: DocumentSelection,
  ): Promise<string>;
  /**
   * New Chat's suggestions for a folder (null: one ticketd keeps), skipping the
   * tickets already linked to it.
   */
  suggestions(folder: string | null, linked: string[]): Promise<Suggestion[]>;
  /** Mark as read clears an unseen outcome, never a live request. */
  markRead(id: string): Promise<void>;
  dismissTurnAttention?(
    id: string,
    turnId: string,
    undo?: boolean,
  ): Promise<void>;
  continueInterrupted?(id: string, turnId: string): Promise<void>;
  /** The last turn reads as unseen until the Chat is next opened. */
  markUnread(id: string): Promise<void>;
  /** The person had the transcript in view through `itemId`; kept with the Chat. */
  readThrough(id: string, itemId: string): Promise<void>;
  setMuted(id: string, muted: boolean): Promise<void>;
  setPinned(id: string, pinned: boolean): Promise<void>;
  /** Settings > Attention > Chat notifications, as the person last chose it. */
  setNotify(enabled: boolean): Promise<void>;
  /** The person clicked a Chat's system notification. */
  onOpenRequested(listener: (request: OpenRequest) => void): Unsubscribe;
  /** Quit was asked for; it would stop `stopping`. */
  onQuitRequested(listener: (stopping: Stopping) => void): Unsubscribe;
  answerQuit(quit: boolean): Promise<void>;
}
