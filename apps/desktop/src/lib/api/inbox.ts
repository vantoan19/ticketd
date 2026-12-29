import { invoke } from "@/lib/api/bridge-failure";
import { projectStatusRefSchema } from "@/lib/api/project-status-ref";
import { historyEntrySchema } from "@/lib/api/history";
import { askForNotifications } from "@/lib/notification-permission";
import { ticketStatuses } from "@/lib/statuses";
import { g } from "@/lib/wire-guard";
import type { InboxAttention as WireInboxAttention } from "./bindings/InboxAttention";
import type { InboxEntry as WireInboxEntry } from "./bindings/InboxEntry";
import type { ValidatedWire } from "./validated-wire";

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
  current_review_entry_id: g.number().int().positive().nullish(),
  current_review_transition: historyEntrySchema.nullish(),
});

const reminderStateSchema = g.object({
  reference: g.string(),
  due_at: g.string(),
});

const attentionSchema = g.object({
  entries: g.array(entrySchema),
  reviews: g.array(reviewStateSchema),
  reminders: g.array(reminderStateSchema),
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
