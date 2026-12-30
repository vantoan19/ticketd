import { invoke } from "@/lib/api/bridge-failure";
import { projectStatusRefSchema } from "@/lib/api/project-status-ref";
import { historyEntrySchema } from "@/lib/api/history";
import { lazySchema } from "@/lib/api/lazy-schema";
import { askForNotifications } from "@/lib/notification-permission";
import { ticketStatuses } from "@/lib/statuses";
import { z } from "zod";
import type { InboxAttention as WireInboxAttention } from "./bindings/InboxAttention";
import type { InboxEntry as WireInboxEntry } from "./bindings/InboxEntry";
import type { ValidatedWire } from "./validated-wire";

const entrySchema = lazySchema(() =>
  z.object({
    id: z.number(),
    reference: z.string(),
    title: z.string(),
    kind: z.string(),
    from_value: z.string(),
    to_value: z.string(),
    from_project_status: projectStatusRefSchema.optional(),
    to_project_status: projectStatusRefSchema.optional(),
    timestamp: z.string(),
    read: z.boolean(),
    deleted: z.boolean().optional(),
    review_cycle: z
      .object({
        id: z.string(),
        plan_id: z.string().nullable(),
        plan_name: z.string().nullable(),
        started_at: z.string().nullable(),
        deferred_until: z.iso.date().nullable(),
      })
      .optional(),
    run_needs_you: z.boolean().optional(),
    editing_agent: z
      .string()
      .nullish()
      .transform((agent) => agent ?? null),
  }),
);

export type Entry = ValidatedWire<typeof entrySchema, WireInboxEntry>;

const reviewStateSchema = lazySchema(() =>
  z.object({
    reference: z.string(),
    status: z.enum(ticketStatuses),
    project_status: projectStatusRefSchema.optional(),
    latest_status_change: historyEntrySchema.nullable(),
    status_history_number: z.number().int().positive().optional(),
    current_review_entry_id: z.number().int().nullish(),
    current_review_transition: historyEntrySchema.nullish(),
  }),
);

const reminderStateSchema = lazySchema(() =>
  z.object({
    reference: z.string(),
    due_at: z.string(),
  }),
);

const attentionSchema = lazySchema(() =>
  z.object({
    entries: z.array(entrySchema),
    reviews: z.array(reviewStateSchema),
    reminders: z.array(reminderStateSchema),
    busy_tickets: z.array(z.string()).optional(),
    closed_chat_tickets: z.array(z.string()).optional(),
    closed_today_todos: z.array(z.string()).optional(),
    open_today_ticket_todos: z.array(z.string()).optional(),
  }),
);

export type InboxAttention = ValidatedWire<
  typeof attentionSchema,
  WireInboxAttention
>;

export const inboxClient = {
  async attention(): Promise<InboxAttention> {
    return attentionSchema.parse(await invoke("inbox_attention"));
  },
  async list(options: { offset: number; limit: number; unreadOnly: boolean }) {
    return z.array(entrySchema).parse(await invoke("inbox", options));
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
    return z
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
    return z.boolean().parse(await invoke("is_following", { reference }));
  },
  async setFollowing(reference: string, following: boolean) {
    await invoke("set_following", {
      reference,
      following,
      requestId: crypto.randomUUID(),
    });
  },
};
