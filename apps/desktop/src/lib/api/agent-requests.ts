/** Inviting a saved Agent from a discussion. Only `send` starts work. */
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { AgentRequest as WireRequest } from "./bindings/AgentRequest";
import type { ContextSection as WireSection } from "./bindings/ContextSection";
import type { DiscussionSource } from "./bindings/DiscussionSource";
import type { NewSelection } from "./bindings/NewSelection";
import { discussionSourceSchema } from "./discussions";
import type { ValidatedWire } from "./validated-wire";

const requestSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    discussion_id: z.string(),
    agent_id: z.string(),
    agent_name: z.string(),
    chat_id: z.string(),
    question_entry_id: z.string(),
    answer_entry_id: z.string().nullable(),
    message_id: z.string().nullable(),
    state: z.enum([
      "waiting",
      "working",
      "unconfirmed",
      "answered",
      "unanswered",
      "stopped",
    ]),
  }),
);

const sectionSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    version: z.string(),
    kind: z.enum(["agent_defaults", "memory", "task_context"]),
    body: z.string(),
  }),
);

const sourceSchema = lazySchema(() =>
  z
    .object({
      discussion_id: z.string(),
      source: discussionSourceSchema,
      ticket_reference: z.string().nullable(),
    })
    .nullable(),
);

export type AgentRequest = ValidatedWire<typeof requestSchema, WireRequest>;
export type ContextSection = ValidatedWire<typeof sectionSchema, WireSection>;
export type ChatSource = {
  discussion_id: string;
  source: DiscussionSource;
  ticket_reference: string | null;
};

/** Where a question goes: an existing discussion, or a new one on a record. */
export type AskTarget = {
  discussionId: string | null;
  documentId: string | null;
  /** A Ticket or one of its updates, for a new discussion there. */
  source?: DiscussionSource;
  selection: NewSelection | null;
};

export const agentRequests = {
  list: async (discussionId: string) =>
    z
      .array(requestSchema)
      .parse(await invoke("discussion_agent_requests", { discussionId })),
  preview: async (target: AskTarget, agentId: string, excluded: string[]) =>
    z.array(sectionSchema).parse(
      await invoke("agent_context_preview", {
        discussionId: target.discussionId,
        documentId: target.documentId,
        selection: target.selection,
        ...(target.source && { source: target.source }),
        agentId,
        excluded,
      }),
    ),
  send: async (
    target: AskTarget,
    send: {
      requestId: string;
      agentId: string;
      question: string;
      excluded: string[];
    },
  ) =>
    requestSchema.parse(
      await invoke("agent_request_send", {
        send: {
          request_id: send.requestId,
          discussion_id: target.discussionId,
          document_id: target.documentId,
          ...(target.source && { source: target.source }),
          selection: target.selection,
          agent_id: send.agentId,
          question: send.question,
          excluded: send.excluded,
        },
      }),
    ),
  stop: async (requestId: string) =>
    requestSchema.parse(await invoke("agent_request_stop", { requestId })),
  chatSource: async (chatId: string) =>
    sourceSchema.parse(await invoke("chat_source", { chatId })),
};
