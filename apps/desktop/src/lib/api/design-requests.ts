/** Sending a Design's comments as one request, and where each stands. */
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { DesignRequests as WireRequests } from "./bindings/DesignRequests";
import type { ValidatedWire } from "./validated-wire";

const requestsSchema = lazySchema(() =>
  z.object({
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
      }),
    ),
    maker: z
      .object({ chat_id: z.string(), title: z.string().nullable() })
      .nullable(),
  }),
);

const sentSchema = lazySchema(() =>
  z.object({ chat_id: z.string(), send_error: z.string().nullish() }),
);

export type DesignRequests = ValidatedWire<typeof requestsSchema, WireRequests>;
export type DesignRequest = DesignRequests["requests"][number];

export type DesignSend = {
  request_id: string;
  artifact_id: string;
  version_id: string;
  discussion_ids: string[];
  /** An existing Chat to ask. Without one, `agent_id` starts a new Chat. */
  chat_id: string | null;
  agent_id: string | null;
  /** The words typed with it, and the design question they answer. */
  words?: string;
  answers?: string;
};

export const designRequests = {
  list: async (artifactId: string) =>
    requestsSchema.parse(await invoke("design_requests", { artifactId })),
  send: async (send: DesignSend) =>
    sentSchema.parse(await invoke("design_send", { send })),
};
