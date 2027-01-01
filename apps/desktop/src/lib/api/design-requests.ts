/** Sending a Design's comments as one request, and where each stands. */
import { z } from "zod";
import type { ChatAttachmentInput } from "@/features/chats/composer-attachments";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { DesignAnswerersView as WireAnswerers } from "./bindings/DesignAnswerersView";
import type { DesignRequests as WireRequests } from "./bindings/DesignRequests";
import type { DesignSentLine as WireLine } from "./bindings/DesignSentLine";
import type { FileLocator } from "./bindings/FileLocator";
import type { ValidatedWire } from "./validated-wire";

const requestsSchema = lazySchema(() =>
  z.object({
    at_work: z.boolean(),
    requests: z.array(
      z.object({
        request_id: z.string(),
        chat_id: z.string(),
        message_id: z.string(),
        version_id: z.string(),
        state: z.enum([
          "waiting",
          "working",
          "unconfirmed",
          "answered",
          "unanswered",
          "stopped",
        ]),
        paused: z.boolean(),
        result: z
          .object({
            version_id: z.string().nullable(),
            number: z.number().nullable(),
          })
          .nullable(),
        waiting_version: z.number().nullable(),
        comments: z.array(
          z.object({
            discussion_id: z.string(),
            reply_entry_id: z.string().nullable(),
            general: z.boolean(),
          }),
        ),
        again: z.boolean(),
        ask: z.boolean(),
        answered_by: z.string(),
        harness: z.string(),
        agent_id: z.string().nullable(),
        note: z.string().nullable(),
        answer: z.string().nullable(),
        changed: z.array(z.object({ id: z.string(), title: z.string() })),
      }),
    ),
    maker: z
      .object({ chat_id: z.string(), title: z.string().nullable() })
      .nullable(),
    held: z.array(z.object({ discussion_id: z.string(), words: z.string() })),
  }),
);

const answerersSchema = lazySchema(() =>
  z.object({
    list: z.array(
      z.object({
        value: z.string(),
        kind: z.enum(["chat", "harness", "agent"]),
        name: z.string(),
        about: z.string(),
        harness: z.string(),
        agent_id: z.string().nullable(),
        uses: z.string().nullable(),
        off: z.string().nullable(),
      }),
    ),
    default: z.string().nullable(),
    continues: z.object({ chat_id: z.string(), title: z.string() }).nullable(),
    away: z.string().nullable(),
  }),
);

const linesSchema = lazySchema(() =>
  z.array(
    z.object({
      message_id: z.string(),
      artifact_id: z.string(),
      version_id: z.string(),
      title: z.string(),
      number: z.number(),
      line: z.string(),
    }),
  ),
);

const sentSchema = lazySchema(() =>
  z.object({ chat_id: z.string(), send_error: z.string().nullish() }),
);

export type DesignRequests = ValidatedWire<typeof requestsSchema, WireRequests>;
export type DesignRequest = DesignRequests["requests"][number];
export type DesignHeldComment = DesignRequests["held"][number];

export type DesignAnswerers = ValidatedWire<
  typeof answerersSchema,
  WireAnswerers
>;
export type Answerer = DesignAnswerers["list"][number];
export type DesignSentLine = ValidatedWire<
  typeof linesSchema,
  WireLine[]
>[number];

/** What the person had in front of them when they typed on the canvas. */
export type DesignLooking = {
  spot: { member: string; locator: FileLocator } | null;
  page: string | null;
  screens: string[];
  all: boolean;
};

export type DesignSend = {
  request_id: string;
  artifact_id: string;
  version_id: string;
  discussion_ids: string[];
  /** An existing Chat to ask. Without one, `agent_id` or `harness_id` starts a new one. */
  chat_id: string | null;
  agent_id: string | null;
  harness_id?: string;
  /** The Chat the new one continues. */
  continues?: string | null;
  words?: string;
  looking?: DesignLooking;
  model?: string;
  effort?: string;
  permission?: string;
  /** The design question that `words` answer. */
  answers?: string;
  /** Pictures and sketches added in the field. */
  attachments?: ChatAttachmentInput[];
  /**
   * Send this request again as the app stored it, to `chat_id`, `agent_id` or
   * `harness_id`: the words, comments and files above say nothing then.
   */
  again?: string;
};

export const designRequests = {
  list: async (artifactId: string) =>
    requestsSchema.parse(await invoke("design_requests", { artifactId })),
  answerers: async (artifactId: string) =>
    answerersSchema.parse(await invoke("design_answerers", { artifactId })),
  sentLines: async (chatId: string) =>
    linesSchema.parse(await invoke("design_sent_lines", { chatId })),
  send: async (send: DesignSend) =>
    sentSchema.parse(await invoke("design_send", { send })),
};
