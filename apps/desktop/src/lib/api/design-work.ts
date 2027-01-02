/** Who works on a Design, what waits after that and how the last request ended. */
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { DesignWork as WireWork } from "./bindings/DesignWork";
import type { ValidatedWire } from "./validated-wire";

const workSchema = lazySchema(() =>
  z.object({
    jobs: z.array(
      z.object({
        chat_id: z.string(),
        request_id: z.string().nullable(),
        message_id: z.string().nullable(),
        agent_id: z.string().nullable(),
        state: z.enum([
          "waiting",
          "working",
          "unconfirmed",
          "answered",
          "unanswered",
          "stopped",
        ]),
        turn_id: z.string().nullable(),
        since: z.string().nullable(),
        turn_state: z
          .enum(["active", "completed", "failed", "interrupted", "unknown"])
          .nullable(),
        comments: z.array(z.string()),
        words: z.array(z.string()),
        again: z.boolean(),
        screens: z.array(z.string()),
        handed: z.array(z.string()),
        attempt_id: z.string().nullable(),
        kept: z.boolean(),
        unchanged: z.boolean(),
        answer: z.string().nullable(),
      }),
    ),
  }),
);

export type DesignWork = ValidatedWire<typeof workSchema, WireWork>;
export type DesignWorkJob = DesignWork["jobs"][number];

export const designWork = {
  get: async (artifactId: string) =>
    workSchema.parse(await invoke("design_work", { artifactId })),
};
