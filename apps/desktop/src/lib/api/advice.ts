/** The advice behind an Agent's answer. The person reads it and can ask again. */
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { Advice as WireAdvice } from "./bindings/Advice";
import type { ValidatedWire } from "./validated-wire";

const adviceSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    lead_chat_id: z.string(),
    lead_message_id: z.string(),
    discussion_request_id: z.string().nullable(),
    lead_agent_id: z.string(),
    adviser_id: z.string(),
    adviser_name: z.string(),
    question: z.string(),
    chat_id: z.string().nullable(),
    attempt: z.number(),
    state: z.enum([
      "waiting",
      "asking",
      "answered",
      "timed_out",
      "failed",
      "cancelled",
      "interrupted",
    ]),
    answer: z.string().nullable(),
    stop_unconfirmed: z.boolean(),
    with_next_message: z.boolean(),
  }),
);

export type Advice = ValidatedWire<typeof adviceSchema, WireAdvice>;

export const adviceClient = {
  asked: async (chatId: string) =>
    z.array(adviceSchema).parse(await invoke("chat_advice", { chatId })),
  retry: async (adviceId: string) =>
    adviceSchema.parse(await invoke("advice_retry", { adviceId })),
  /** Also resumes the Chat's queue. */
  resume: async (chatId: string) => {
    await invoke("chat_resume_queue", { chatId });
  },
};
