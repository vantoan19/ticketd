import { invoke } from "@/lib/api/bridge-failure";
import { projectStatusRefSchema } from "@/lib/api/project-status-ref";
import { historyEntrySchema } from "@/lib/api/history";
import { askForNotifications } from "@/lib/notification-permission";
import { ticketStatuses } from "@/lib/statuses";
import { g, type Infer } from "@/lib/wire-guard";
import type { InboxAttention as WireInboxAttention } from "./bindings/InboxAttention";
import type { InboxEntry as WireInboxEntry } from "./bindings/InboxEntry";
import type { ValidatedWire } from "./validated-wire";

const ISO_DATE_RE = /^(\d{4})-(\d{2})-(\d{2})$/;

function isIsoDate(value: string): boolean {
  const match = ISO_DATE_RE.exec(value);
  if (!match) return false;
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  if (month < 1 || month > 12 || day < 1) return false;
  const maxDay =
    month === 2
      ? (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0
        ? 29
        : 28
      : month === 4 || month === 6 || month === 9 || month === 11
        ? 30
        : 31;
  return day <= maxDay;
}

const entrySchema = g.object({
  id: g.number(),
  reference: g.string(),
  title: g.string(),
  kind: g.string(),
  from_value: g.string(),
  to_value: g.string(),
  from_project_status: projectStatusRefSchema.optional(),
  to_project_status: projectStatusRefSchema.optional(),
  timestamp: g.string(),
  read: g.boolean(),
  deleted: g.boolean().optional(),
  review_cycle: g
    .object({
      id: g.string(),
      plan_id: g.string().nullable(),
      plan_name: g.string().nullable(),
      started_at: g.string().nullable(),
      deferred_until: g
        .string()
        .refine(isIsoDate, "Invalid ISO date")
        .nullable(),
    })
    .optional(),
  run_needs_you: g.boolean().optional(),
  agent_id: g.string().optional(),
  editing_agent: g
    .string()
    .nullish()
    .transform((agent) => agent ?? null),
});

export type Entry = ValidatedWire<typeof entrySchema, WireInboxEntry>;

const reviewStateSchema = g.object({
  reference: g.string(),
  status: g.enum(ticketStatuses),
  project_status: projectStatusRefSchema.optional(),
  latest_status_change: historyEntrySchema.nullable(),
  status_history_number: g.number().int().positive().optional(),
  current_review_entry_id: g.number().int().nullish(),
  current_review_transition: historyEntrySchema.nullish(),
});

const reminderStateSchema = g.object({
  reference: g.string(),
  due_at: g.string(),
});

const needsInfoSchema = g.object({
  id: g.string(),
  reference: g.string(),
  title: g.string(),
  visit: g.string(),
  since: g.string(),
  question: g.string().nullish(),
  asked_by: g.string().optional(),
  agent_id: g.string().optional(),
});

export type NeedsInfoAttention = Infer<typeof needsInfoSchema>;

const attentionSchema = g.object({
  entries: g.array(entrySchema),
  reviews: g.array(reviewStateSchema),
  reminders: g.array(reminderStateSchema),
  needs_info: g.array(needsInfoSchema).optional(),
  busy_tickets: g.array(g.string()).optional(),
  closed_chat_tickets: g.array(g.string()).optional(),
  closed_today_todos: g.array(g.string()).optional(),
  open_today_ticket_todos: g.array(g.string()).optional(),
});

export type InboxAttention = ValidatedWire<
  typeof attentionSchema,
  WireInboxAttention
>;

export const inboxClient = {
  async attention(): Promise<InboxAttention> {
    return attentionSchema.parse(await invoke("inbox_attention"));
  },
  async list(options: { offset: number; limit: number; unreadOnly: boolean }) {
    return g.array(entrySchema).parse(await invoke("inbox", options));
  },
  async setRead(
    ids: number[],
    read: boolean,
    requestId: string = crypto.randomUUID(),
  ) {
    await invoke("set_inbox_read", {
      ids,
      read,
      requestId,
    });
  },
  async dismissReviews(
    ids: string[],
    dismissed: boolean,
    requestId = crypto.randomUUID(),
  ) {
    await invoke("set_reviews_dismissed", { ids, dismissed, requestId });
  },
  async reminder(reference: string) {
    return g
      .string()
      .nullable()
      .parse(await invoke("reminder", { reference }));
  },
  async snooze(
    reference: string,
    dueAt: string | null,
    requestId: string = crypto.randomUUID(),
  ) {
    await invoke("set_reminder", {
      reference,
      dueAt,
      requestId,
    });
    // A first reminder is the moment ticketd asks to notify; the system keeps
    // the answer, so this asks once.
    if (dueAt) void askForNotifications();
  },
  async isFollowing(reference: string) {
    return g.boolean().parse(await invoke("is_following", { reference }));
  },
  async setFollowing(reference: string, following: boolean) {
    await invoke("set_following", {
      reference,
      following,
      requestId: crypto.randomUUID(),
    });
  },
};
