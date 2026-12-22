import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { ChangeRequest as WireChange } from "./bindings/ChangeRequest";
import type { ValidatedWire } from "./validated-wire";

const changeSchema = lazySchema(() =>
  z.object({
    request: z.object({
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
    target: z.discriminatedUnion("kind", [
      z.object({ kind: z.literal("document"), id: z.string() }),
      z.object({ kind: z.literal("folder"), path: z.string() }),
    ]),
    check: z.discriminatedUnion("state", [
      z.object({ state: z.literal("unchanged") }),
      z.object({ state: z.literal("document_changed"), revision: z.string() }),
      z.object({
        state: z.literal("folder_changed"),
        revision: z.string(),
        commits: z.array(z.string()),
        committed: z.array(z.string()),
        uncommitted: z.array(z.string()),
      }),
      z.object({ state: z.literal("unverifiable"), reason: z.string() }),
    ]),
  }),
);

const changesSchema = lazySchema(() => z.array(changeSchema));

export type ChangeTarget = ChangeRequest["target"];

/** What `agent_request_send` takes for a change. */
export type NewChange = {
  request_id: string;
  discussion_id: string;
  agent_id: string;
  question: string;
  excluded: string[];
  target: ChangeTarget;
};

export type ChangeRequest = ValidatedWire<typeof changeSchema, WireChange>;

export const changes = {
  list: async (discussionId: string) =>
    changesSchema.parse(
      await invoke("discussion_change_requests", { discussionId }),
    ),
  /** The person's explicit send. Repeating `request_id` cannot send it twice. */
  request: async (send: NewChange): Promise<void> => {
    await invoke("agent_request_send", { send });
  },
  /** The person's confirmation of the revision they were shown. */
  record: async (
    requestId: string,
    revision: string,
    partial: boolean,
  ): Promise<void> => {
    await invoke("discussion_record_change", { requestId, revision, partial });
  },
};
