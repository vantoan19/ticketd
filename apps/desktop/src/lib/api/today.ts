import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { ticketStatuses } from "@/lib/statuses";
import { lazySchema } from "@/lib/api/lazy-schema";

const bucketSchema = lazySchema(() =>
  z.union([z.object({ date: z.iso.date() }), z.literal("later")]),
);
const recordKindSchema = lazySchema(() =>
  z.enum(["ticket", "plan", "document", "artifact", "whiteboard", "chat"]),
);
const targetSchema = lazySchema(() =>
  z.discriminatedUnion("type", [
    z.object({ type: z.literal("text"), words: z.string() }),
    z.object({
      type: z.literal("record"),
      kind: recordKindSchema,
      id: z.string(),
    }),
  ]),
);
const delegationSchema = lazySchema(() =>
  z.object({
    agent_id: z.string().nullable(),
    agent_label: z.string(),
    device_id: z.string(),
    device_label: z.string(),
    answered: z.boolean().optional(),
    since: z.string(),
  }),
);
const todoSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    target: targetSchema,
    note: z.string().nullable(),
    bucket: bucketSchema,
    rank: z.number().int(),
    origin: z.object({
      id: z.string(),
      created_at: z.string(),
      actor: z.string().nullable(),
      device_label: z.string().nullable(),
      checkout_label: z.string().nullable(),
      channel: z.enum(["desktop", "command_line", "automation"]).nullable(),
      source_label: z.string().nullable(),
    }),
    delegation: delegationSchema.nullable(),
    updated_at: z.string(),
    revision: z.string(),
    deleted_at: z.string().nullable(),
  }),
);
const tickSchema = lazySchema(() =>
  z.object({
    todo_id: z.string(),
    day: z.iso.date(),
    done: z.boolean(),
    automatic: z.boolean().optional(),
    updated_at: z.string(),
    revision: z.string(),
    snapshot: todoSchema,
  }),
);
const rowSchema = lazySchema(() =>
  z.object({
    todo: todoSchema,
    tick: tickSchema.nullable(),
    reminder: z
      .object({ due_at: z.string(), standalone: z.boolean(), due: z.boolean() })
      .nullish(),
    source: z.object({
      title: z.string(),
      reference: z.string().nullable(),
      trashed: z.boolean(),
      missing: z.boolean(),
      archived: z.boolean().optional(),
      externally_owned: z.boolean().optional(),
      blocked: z.boolean().optional(),
      status: z.enum(ticketStatuses).nullable(),
    }),
  }),
);
const ticketWorkSchema = lazySchema(() =>
  z.object({
    reference: z.string(),
    title: z.string(),
    agent: z.string(),
    device: z.string().nullable(),
    since: z.string(),
    last_word: z.string(),
  }),
);
export type TodayTicketWork = z.infer<typeof ticketWorkSchema>;

const completedTicketSchema = lazySchema(() =>
  z.object({
    reference: z.string(),
    title: z.string(),
    agent: z.string().nullish(),
  }),
);
const listSchema = lazySchema(() =>
  z.object({
    day: z.iso.date(),
    next_read_ms: z.number().int().positive(),
    device_id: z.string().optional(),
    device_label: z.string().nullable().optional(),
    ticket_work: z.array(ticketWorkSchema).optional(),
    completed_tickets: z.array(completedTicketSchema).optional(),
    rows: z.array(rowSchema),
  }),
);
const pastDaySchema = lazySchema(() =>
  z.object({
    day: z.iso.date(),
    rows: z.array(rowSchema),
    completed_tickets: z.array(completedTicketSchema).optional(),
  }),
);
const upcomingDaySchema = lazySchema(() =>
  z.object({
    bucket: bucketSchema,
    rows: z.array(rowSchema),
    runs: z.array(
      z.object({ id: z.string(), name: z.string(), time: z.string() }),
    ),
  }),
);
export type TodayPastDay = z.infer<typeof pastDaySchema>;
export type TodayUpcomingDay = z.infer<typeof upcomingDaySchema>;

const changeSchema = lazySchema(() =>
  rowSchema.extend({
    previous_todo: todoSchema.nullable(),
    previous_tick: tickSchema.nullable(),
  }),
);

export type TodayBucket = z.infer<typeof bucketSchema>;
export type TodayTarget = z.infer<typeof targetSchema>;
export type TodayRow = z.infer<typeof rowSchema>;
export type TodayList = z.infer<typeof listSchema>;
export type TodayAction =
  | {
      operation: "add";
      target: TodayTarget;
      note?: string;
      day?: TodayBucket;
      tomorrow?: boolean;
    }
  | {
      operation: "change";
      row: string;
      words?: string;
      note?: string;
      day?: TodayBucket;
      tomorrow?: boolean;
      before?: string;
      after?: string;
    }
  | { operation: "done"; row: string; day?: TodayBucket; undo: boolean }
  | ({ operation: "reorder"; row: string; day: string } & (
      { before: string } | { after: string }
    ))
  | { operation: "remove"; row: string }
  | {
      operation: "delegate";
      row: string;
      delegation: z.infer<typeof delegationSchema> | null;
    }
  | { operation: "undo"; request_id: string };

export type TodayRecipient = { kind: "agent" | "app"; id: string };
export type TodayGiveInput = {
  request_id: string;
  row: string | null;
  earlier_chat: string | null;
  to: TodayRecipient;
  model: string | null;
  effort: string | null;
  permission: string | null;
};

const givenSchema = lazySchema(() =>
  z.object({
    chat_id: z.string(),
    row: z.string(),
    notice: z.string().nullable(),
  }),
);

const startStatusSchema = lazySchema(() =>
  z.discriminatedUnion("state", [
    z.object({ state: z.literal("starting") }),
    z.object({ state: z.literal("started") }),
    z.object({ state: z.literal("failed"), message: z.string() }),
  ]),
);

export type TodayReminderChange = {
  reference: string;
  expected: string | null;
  due_at: string | null;
  tick_joined?: boolean;
};

const planningHelperSchema = lazySchema(() =>
  z.object({ kind: z.enum(["agent", "app"]), id: z.string() }),
);
const planningSettingsSchema = lazySchema(() =>
  z.object({
    helper: planningHelperSchema.nullable(),
    fallback_app: z.string().nullable(),
    weekday: z.boolean(),
    weekday_minute: z.number().int(),
    hidden: z.boolean(),
    start_on_today: z.boolean().optional(),
    migration_hint_day: z.string().nullable().optional(),
  }),
);
const planningViewSchema = lazySchema(() =>
  z.object({
    settings: planningSettingsSchema,
    turn: z
      .object({
        id: z.string(),
        chat_id: z.string(),
        state: z.enum([
          "working",
          "finished",
          "failed",
          "limit",
          "stopped",
          "interrupted",
          "dismissed",
        ]),
        started_at: z.number(),
        question: z.string().nullable(),
        suggested: z.boolean(),
        helper: planningHelperSchema.optional(),
        message: z.string().nullable().optional(),
      })
      .nullable(),
    suggestions: z.array(
      z.object({
        id: z.string(),
        chat_id: z.string(),
        target: targetSchema,
        title: z.string(),
        reason: z.string(),
        recipient: z.string().nullable(),
        helper_name: z.string(),
        row: z.string().nullable().optional(),
      }),
    ),
    has_pending_suggestions: z.boolean(),
    step: z.string().nullable(),
    resets_at: z.number().nullable(),
    conversation: z
      .object({
        reply: z.string().nullable(),
        options: z.array(z.string()),
        next_step: z.string().nullable(),
        changes: z.array(z.string()),
        actions: z.array(z.string()),
        can_undo: z.boolean(),
      })
      .optional(),
  }),
);
export type PlanningSettings = z.infer<typeof planningSettingsSchema>;
export type PlanningView = z.infer<typeof planningViewSchema>;
export type DaySuggestion = PlanningView["suggestions"][number];

export type PlanningPlace = "today" | "past" | "upcoming";
export type PlanningMessage =
  | { kind: "text"; message: string }
  | { kind: "choice"; claim: string; option: number | null };

export const planningClient = {
  async message(
    helper: TodayRecipient,
    message: PlanningMessage,
    place: PlanningPlace,
  ) {
    return z
      .string()
      .parse(
        await invoke("today_planning_message", { helper, message, place }),
      );
  },
  async undo(chat: string, claim: string) {
    return z
      .object({ restored: z.number().int(), skipped: z.number().int() })
      .parse(await invoke("today_planning_undo", { chat, claim }));
  },
  async view(day: string) {
    return planningViewSchema.parse(await invoke("today_planning", { day }));
  },
  async settings(settings?: PlanningSettings) {
    return planningSettingsSchema.parse(
      await invoke("today_planning_settings", { settings }),
    );
  },
  async migrationHint(dismiss = false) {
    return planningSettingsSchema.parse(
      await invoke("today_planning_settings", {
        prepareHint: !dismiss,
        dismissHint: dismiss,
      }),
    );
  },
  async start(temporaryHelper?: TodayRecipient) {
    await invoke("today_planning_start", { temporaryHelper });
  },
  async stop(day: string) {
    await invoke("today_planning_stop", { day });
  },
  async dismiss(turn: string) {
    await invoke("today_planning_dismiss", { turn });
  },
  async decide(id: string, accepted: boolean) {
    await invoke("today_suggestion_decide", { id, accepted });
  },
};

export const todayClient = {
  async give(input: TodayGiveInput) {
    return givenSchema.parse(await invoke("today_give", { input }));
  },
  async giveStatus(chatId: string) {
    return startStatusSchema.parse(
      await invoke("today_give_status", { chatId }),
    );
  },
  async changeReminder(
    change: TodayReminderChange,
    action: TodayAction | null,
    requestId: string,
  ) {
    return changeSchema
      .nullable()
      .parse(
        await invoke("today_change_reminder", { change, action, requestId }),
      );
  },
  async deferReviews(ids: string[], day: string, undo = false): Promise<void> {
    await invoke("today_defer_reviews", { ids, day, undo });
  },
  async past(
    before: string,
    offset: number,
    limit: number,
  ): Promise<TodayPastDay[]> {
    return pastDaySchema
      .array()
      .parse(await invoke("today_past", { before, offset, limit }));
  },
  async upcoming(after: string): Promise<TodayUpcomingDay[]> {
    return upcomingDaySchema
      .array()
      .parse(await invoke("today_upcoming", { after }));
  },
  async list(bucket?: TodayBucket): Promise<TodayList> {
    return listSchema.parse(await invoke("today_list", { bucket }));
  },
  async choices(
    query: string | null,
    ticketsOnly: boolean,
    offset: number,
    limit: number,
  ) {
    return choicesSchema.parse(
      await invoke("today_choices", { query, ticketsOnly, offset, limit }),
    );
  },
  async addMany(targets: TodayTarget[], day: TodayBucket, requestId: string) {
    return changeSchema
      .array()
      .parse(await invoke("today_add_many", { targets, day, requestId }));
  },
  async convert(row: string, ticket: string, requestId: string) {
    return changeSchema
      .array()
      .parse(await invoke("today_convert", { row, ticket, requestId }));
  },
  async undoMany(batch: string, requestId: string = crypto.randomUUID()) {
    return changeSchema.array().parse(
      await invoke("today_undo_many", {
        batch,
        requestId,
      }),
    );
  },
  async write(action: TodayAction, requestId: string = crypto.randomUUID()) {
    return changeSchema.parse(
      await invoke("today_write", { action, requestId }),
    );
  },
};

const choiceSchema = lazySchema(() =>
  z.object({
    target: z.object({
      type: z.literal("record"),
      kind: recordKindSchema,
      id: z.string(),
    }),
    title: z.string(),
    reference: z.string().nullable(),
    reason: z.string().nullable(),
  }),
);
const choicesSchema = lazySchema(() =>
  z.object({ items: z.array(choiceSchema), has_more: z.boolean() }),
);
export type TodayChoice = z.infer<typeof choiceSchema>;
export type TodayRecordTarget = TodayChoice["target"];
