/** Everything said about a Design, as one conversation with a chapter for each version. */
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import { questionSchema } from "@/lib/api/design-questions";
import { fileRevisionSchema } from "@/lib/api/discussions";
import type { DesignTalkPage as WirePage } from "./bindings/DesignTalkPage";
import type { ValidatedWire } from "./validated-wire";

const pageSchema = lazySchema(() => {
  const reply = z.object({
    by: z.string().nullable(),
    text: z.string(),
    at: z.string(),
  });
  const pin = z.object({
    discussion_id: z.string(),
    words: z.string(),
    pinned: fileRevisionSchema.nullable(),
    resolved: z.boolean(),
    shared: z.boolean(),
    reply: z.string().nullable(),
    more: z.array(reply),
  });
  const change = z.object({
    version_id: z.string(),
    number: z.number(),
    before_version_id: z.string().nullable(),
    screens: z.array(
      z.object({ id: z.string(), title: z.string(), added: z.boolean() }),
    ),
    more: z.number(),
  });
  const message = z.object({
    chat_id: z.string(),
    chat_title: z.string().nullable(),
    message_id: z.string().nullable(),
    request_id: z.string().nullable(),
    words: z.string().nullable(),
    trashed: z.boolean(),
    attachments: z.array(z.string()),
    pins: z.array(pin),
    about: fileRevisionSchema.nullable(),
    state: z
      .enum([
        "waiting",
        "working",
        "unconfirmed",
        "answered",
        "unanswered",
        "stopped",
      ])
      .nullable(),
    answer: z
      .object({
        by: z.string(),
        at: z.string().nullable(),
        agent_id: z.string().nullable(),
        harness: z.string(),
        text: z.string().nullable(),
        change: change.nullable(),
        kept: z.boolean(),
        question: questionSchema.nullable(),
      })
      .nullable(),
  });
  const body = z.discriminatedUnion("kind", [
    z.object({ kind: z.literal("chapter") }),
    z.object({ kind: z.literal("message"), message }),
    z.object({
      kind: z.literal("comment"),
      comment: z.object({
        pin,
        by: z.string().nullable(),
        question: questionSchema.nullable(),
      }),
    }),
    z.object({ kind: z.literal("approved"), by: z.string().nullable() }),
    z.object({
      kind: z.literal("restored"),
      from: z.number().nullable(),
      by: z.string().nullable(),
    }),
  ]);
  return z.object({
    entries: z.array(
      z.object({
        key: z.string(),
        cursor: z.string(),
        version_id: z.string().nullable(),
        at: z.string(),
        body,
      }),
    ),
    before: z.string().nullable(),
    chapters: z.array(
      z.object({
        version_id: z.string(),
        number: z.number(),
        note: z.string().nullable(),
        at: z.string(),
        by: z.string().nullable(),
      }),
    ),
    open: z.number(),
  });
});

export type DesignTalkPage = ValidatedWire<typeof pageSchema, WirePage>;
export type TalkEntry = DesignTalkPage["entries"][number];
export type TalkChapter = DesignTalkPage["chapters"][number];
export type TalkMessage = Extract<
  TalkEntry["body"],
  { kind: "message" }
>["message"];
export type TalkAnswer = NonNullable<TalkMessage["answer"]>;
export type TalkPin = TalkMessage["pins"][number];
export type TalkChange = NonNullable<TalkAnswer["change"]>;
export type TalkQuestion = NonNullable<TalkAnswer["question"]>;

export type TalkFilter = "all" | "open" | "resolved";

export type TalkQuery = {
  artifact_id: string;
  filter: TalkFilter;
  /** The page before this cursor. */
  before?: string;
  /** Everything from this cursor on. */
  from?: string;
  limit?: number;
};

export const designConversation = {
  page: async (query: TalkQuery) =>
    pageSchema.parse(await invoke("design_conversation", { query })),
};
