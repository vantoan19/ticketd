/** Inviting a saved Agent from a discussion. Only `send` starts work. */
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { AgentRequest as WireRequest } from "./bindings/AgentRequest";
import type { ContextSection as WireSection } from "./bindings/ContextSection";
import type { DiscussionSource } from "./bindings/DiscussionSource";
import type { NewSelection } from "./bindings/NewSelection";
import type { ChangeTarget } from "./discussion-changes";
import { discussionSourceSchema, type FileLocator } from "./discussions";
import type { ValidatedWire } from "./validated-wire";

export const requestSchema = lazySchema(() =>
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
    resumable: z.boolean(),
    paused: z.boolean(),
  }),
);

export const sectionSchema = lazySchema(() =>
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
  /** Set when the source is on a Ticket, which opens by reference. */
  ticket_reference: string | null;
};

/** The location in a File a first question is about. */
export type FileAsk = {
  attachmentId: string;
  revisionId: string | null;
  locator: FileLocator;
  expectedLocator: string | null;
};

/** The place in one Artifact version a first question is about. */
export type ArtifactAsk = {
  artifactId: string;
  versionId: string;
  member: string;
  locator: FileLocator;
};

/** Where a question goes: an existing discussion, or a new one on a record. */
export type AskTarget = {
  discussionId: string | null;
  documentId: string | null;
  /** A Ticket, one of its updates or a Plan, for a new discussion there. */
  source?: DiscussionSource;
  selection: NewSelection | null;
  file?: FileAsk;
  artifact?: ArtifactAsk;
};

const wireArtifact = (at: ArtifactAsk) => ({
  artifact_id: at.artifactId,
  version_id: at.versionId,
  member: at.member,
  locator: at.locator,
});
const wireFile = (file: FileAsk) => ({
  attachment_id: file.attachmentId,
  revision_id: file.revisionId,
  locator: file.locator,
  expected_locator: file.expectedLocator,
});

export const agentRequests = {
  list: async (discussionId: string) =>
    z
      .array(requestSchema)
      .parse(await invoke("discussion_agent_requests", { discussionId })),
  preview: async (
    target: AskTarget,
    agentId: string,
    question: string,
    excluded: string[],
    change: ChangeTarget | null = null,
  ) =>
    z.array(sectionSchema).parse(
      await invoke("agent_context_preview", {
        discussionId: target.discussionId,
        documentId: target.documentId,
        selection: target.selection,
        ...(target.source && { source: target.source }),
        ...(target.file && { file: wireFile(target.file) }),
        ...(target.artifact && { artifact: wireArtifact(target.artifact) }),
        agentId,
        question,
        excluded,
        change,
      }),
    ),
  send: async (
    target: AskTarget,
    send: {
      requestId: string;
      agentId: string;
      question: string;
      excluded: string[];
      /** Asks for a change and names what its result is read from. */
      change?: ChangeTarget | null;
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
          ...(target.file && { file: wireFile(target.file) }),
          ...(target.artifact && { artifact: wireArtifact(target.artifact) }),
          agent_id: send.agentId,
          question: send.question,
          excluded: send.excluded,
          change: send.change ?? null,
        },
      }),
    ),
  stop: async (requestId: string) =>
    requestSchema.parse(await invoke("agent_request_stop", { requestId })),
  chatSource: async (chatId: string) =>
    sourceSchema.parse(await invoke("chat_source", { chatId })),
};
