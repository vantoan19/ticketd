/** New Design: a Chat asked for a Design that does not exist yet. */
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import { read } from "@/lib/workspace-reads";
import type { DesignNew as WireDesignNew } from "./bindings/DesignNew";
import type { ValidatedWire } from "./validated-wire";

const designNewSchema = lazySchema(() =>
  z.object({
    asked: z.boolean(),
    title: z.string().nullable(),
    attempt_id: z.string().nullable(),
    artifact_id: z.string().nullable(),
    screens: z.number(),
    stopped: z.boolean(),
  }),
);

export type DesignNew = ValidatedWire<typeof designNewSchema, WireDesignNew>;

export const designNew = {
  /** Null where the Chat never started one. */
  open: async (chatId: string) =>
    designNewSchema.nullable().parse(await invoke("design_new", { chatId })),
  /** In a Chat that exists: its next message is the request. */
  start: async (chatId: string) => {
    await invoke("design_new_start", { chatId });
  },
  /** Its tab was closed. True when nothing had been made of it. */
  close: async (chatId: string) =>
    z.boolean().parse(await invoke("design_new_close", { chatId })),
};

export const designNewRead = read({
  key: "design-new",
  call: (chatId: string) => designNew.open(chatId),
  failure: "open the New Design",
});
