import { invoke } from "@/lib/api/bridge-failure";
import { creditedSubAgentSchema } from "@/lib/api/credit";
import { lazySchema } from "@/lib/api/lazy-schema";
import { recordOriginSchema } from "@/lib/api/provenance";
import { askForNotifications } from "@/lib/notification-permission";
import { ticketStatuses } from "@/lib/statuses";
import { z } from "zod";

const entrySchema = lazySchema(() =>
  z.object({
    id: z.number(),
    reference: z.string(),
    title: z.string(),
    kind: z.string(),
    from_value: z.string(),
    to_value: z.string(),
    timestamp: z.string(),
    read: z.boolean(),
    deleted: z.boolean().optional(),
    editing_agent: z
      .string()
      .nullish()
      .transform((agent) => agent ?? null),
  }),
);

export type Entry = z.infer<typeof entrySchema>;

const historyEntrySchema = lazySchema(() =>
  z.object({
    kind: z.string(),
    from_value: z.string(),
    to_value: z.string(),
    timestamp: z.string(),
    editing_agent: z.string().nullable(),
    credited_to: creditedSubAgentSchema.nullish(),
    origin: recordOriginSchema.nullish(),
  }),
);

const reviewStateSchema = lazySchema(() =>
  z.object({
    reference: z.string(),
    status: z.enum(ticketStatuses),
    latest_status_change: historyEntrySchema.nullable(),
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
  }),
);

export type InboxAttention = z.infer<typeof attentionSchema>;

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
