/** What saved Agents were asked, and what went with each message. Reads only. */
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import { requestSchema, sectionSchema } from "./agent-requests";
import type { AgentWork as WireWork } from "./bindings/AgentWork";
import type { DiscussionSource } from "./bindings/DiscussionSource";
import type { MessageReferences as WireReferences } from "./bindings/MessageReferences";
import { discussionSourceSchema } from "./discussions";
import type { ValidatedWire } from "./validated-wire";

const workSchema = lazySchema(() =>
  z.object({
    request: requestSchema,
    question: z.string(),
    asked_at: z.string(),
    source: discussionSourceSchema,
    title: z.string().nullable(),
    ticket_reference: z.string().nullable(),
    passage: z.string().nullable(),
  }),
);

const referencesSchema = lazySchema(() =>
  z.object({
    message_id: z.string(),
    agent_id: z.string(),
    items: z.array(
      z.object({
        section_id: z.string(),
        kind: sectionSchema.shape.kind,
        memory: z.string().nullable(),
      }),
    ),
  }),
);

/** A question to a saved Agent from a discussion, with the place it was asked. */
export type AgentWork = Omit<
  ValidatedWire<typeof workSchema, WireWork>,
  "source"
> & { source: DiscussionSource };
export type MessageReferences = ValidatedWire<
  typeof referencesSchema,
  WireReferences
>;

export const agentWork = {
  /** Questions from discussions on this computer, newest first. */
  list: async (): Promise<AgentWork[]> =>
    z.array(workSchema).parse(await invoke("agent_work")),
  /** What each addressed message of a Chat supplied to its Agent. */
  references: async (chatId: string): Promise<MessageReferences[]> =>
    z
      .array(referencesSchema)
      .parse(await invoke("chat_message_references", { chatId })),
};
