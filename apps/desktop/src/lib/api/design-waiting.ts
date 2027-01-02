/** Comments on a Design that wait on this computer until they are sent. */
import { listen } from "@tauri-apps/api/event";
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import { discussionSchema, fileLocatorSchema } from "./discussions";
import type { DesignDraft } from "./bindings/DesignDraft";
import type { DesignWaiting as WireWaiting } from "./bindings/DesignWaiting";
import type { ValidatedWire } from "./validated-wire";

export type { DesignDraft };

const waitingSchema = lazySchema(() =>
  z.object({
    discussion_id: z.string(),
    artifact_id: z.string(),
    version_id: z.string(),
    version_number: z.number().nullable(),
    member: z.string(),
    locator: fileLocatorSchema,
    words: z.string(),
    note: z.boolean(),
    reply: z.boolean(),
    revision: z.number(),
    sending: z
      .object({ chat_id: z.string(), unconfirmed: z.boolean() })
      .nullable(),
    gone: z.boolean(),
  }),
);

export type DesignWaiting = ValidatedWire<typeof waitingSchema, WireWaiting>;

export const designWaiting = {
  list: async (artifactId: string) =>
    z
      .array(waitingSchema)
      .parse(await invoke("design_waiting", { artifactId })),
  /** The number of each comment, by its Discussion's ID. The Workspace gives them. */
  numbers: async (artifactId: string) =>
    z
      .record(z.string(), z.number())
      .parse(await invoke("design_comment_numbers", { artifactId })),
  keep: async (draft: DesignDraft) =>
    waitingSchema.parse(await invoke("design_waiting_keep", { draft })),
  remove: async (discussionId: string) =>
    waitingSchema
      .nullable()
      .parse(await invoke("design_waiting_delete", { discussionId })),
  /** "Only a note": shares the comment without asking anyone. */
  note: async (discussionId: string) =>
    discussionSchema.parse(await invoke("design_note_keep", { discussionId })),
  /** A window changed what waits on the Design it names. */
  changed: (onChanged: (artifactId: string) => void) =>
    listen<string>("design-waiting-changed", (event) =>
      onChanged(event.payload),
    ),
};
