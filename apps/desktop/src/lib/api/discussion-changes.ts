import { z } from "zod";
import { requestSchema } from "./agent-requests";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { ChangeRequest as WireChange } from "./bindings/ChangeRequest";
import type { ValidatedWire } from "./validated-wire";

const changeSchema = lazySchema(() =>
  z.object({
    request: requestSchema,
    target: z.discriminatedUnion("kind", [
      z.object({ kind: z.literal("document"), id: z.string() }),
      z.object({ kind: z.literal("folder"), path: z.string() }),
      z.object({
        kind: z.literal("artifact"),
        id: z.string(),
        version_id: z.string(),
      }),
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
      z.object({
        state: z.literal("artifact_saved"),
        artifact_id: z.string(),
        version_id: z.string(),
        number: z.number(),
      }),
      z.object({ state: z.literal("artifact_unchanged") }),
      z.object({
        state: z.literal("artifact_stale"),
        draft_version_id: z.string(),
      }),
      z.object({
        state: z.literal("artifact_waiting"),
        attempt_id: z.string(),
        number: z.number(),
      }),
      z.object({ state: z.literal("unverifiable"), reason: z.string() }),
    ]),
  }),
);

const changesSchema = lazySchema(() => z.array(changeSchema));

export type ChangeTarget = ChangeRequest["target"];

export type ChangeRequest = ValidatedWire<typeof changeSchema, WireChange>;

export const changes = {
  list: async (discussionId: string) =>
    changesSchema.parse(
      await invoke("discussion_change_requests", { discussionId }),
    ),
  /** The person's confirmation of the revision they were shown. */
  record: async (
    requestId: string,
    revision: string,
    partial: boolean,
  ): Promise<void> => {
    await invoke("discussion_record_change", { requestId, revision, partial });
  },
};
