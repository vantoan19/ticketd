import { z } from "zod";
import { designSchema } from "@/lib/api/artifact-design";
import {
  artifactFileSchema,
  artifactTypeSchema,
  libraryEntrySchema,
  type ArtifactLibraryQuery,
} from "@/lib/api/artifacts";
import { attachments } from "@/lib/api/attachments";
import { htmlPreviewSessionSchema } from "@/lib/api/attachments-schemas";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { ArtifactAttempt as WireAttempt } from "./bindings/ArtifactAttempt";
import type { ArtifactAttemptChoice } from "./bindings/ArtifactAttemptChoice";
import type { ArtifactAttemptDetail as WireDetail } from "./bindings/ArtifactAttemptDetail";
import type { ArtifactAttemptSaved as WireSaved } from "./bindings/ArtifactAttemptSaved";
import type { ArtifactCombined as WireCombined } from "./bindings/ArtifactCombined";
import type { CombineChoice } from "./bindings/CombineChoice";
import type { CombineSide } from "./bindings/CombineSide";
import type { ArtifactLibraryAttempt as WireLibraryAttempt } from "./bindings/ArtifactLibraryAttempt";
import type { ValidatedWire } from "./validated-wire";

export type { ArtifactAttemptChoice, CombineChoice, CombineSide };

/** The side a person chose for each overlap, by its ID. */
export type CombineDecisions = Record<string, CombineSide>;

const attemptShape = {
  id: z.string(),
  artifact_id: z.string().nullable(),
  title: z.string(),
  artifact_type: artifactTypeSchema,
  number: z.number().int(),
  starting_version_id: z.string().nullable(),
  state: z.enum(["writing", "unfinished", "finished"]),
  reason: z
    .enum(["stopped", "chat_ended", "save_failed", "quiet", "restored"])
    .nullable(),
  error: z.string().nullable(),
  error_code: z.string().nullable(),
  note: z.string().nullable(),
  agent: z.string().nullable(),
  chat_id: z.string().nullable(),
  started_at: z.string(),
  last_activity_at: z.string(),
  planned: z.number().int().nonnegative(),
  done: z.number().int().nonnegative(),
  unit: z.string().nullable(),
  missing: z.array(z.string()),
  version_id: z.string().nullable(),
};
const attemptSchema = lazySchema(() => z.object(attemptShape));
export type ArtifactAttempt = ValidatedWire<typeof attemptSchema, WireAttempt>;

const detailSchema = lazySchema(() =>
  z.object({
    ...attemptShape,
    parts: z.array(
      z.object({
        screen: designSchema.shape.screens.element,
        delivered: z.boolean(),
        files: z.array(z.string()),
      }),
    ),
    files: z.array(artifactFileSchema),
    design: designSchema.nullable(),
    chat: z
      .object({ chat_id: z.string(), title: z.string().nullable() })
      .nullable(),
  }),
);
export type ArtifactAttemptDetail = ValidatedWire<
  typeof detailSchema,
  WireDetail
>;

const libraryAttemptSchema = lazySchema(() =>
  z.object({ attempt: attemptSchema, entry: libraryEntrySchema.nullable() }),
);
export type ArtifactLibraryAttempt = ValidatedWire<
  typeof libraryAttemptSchema,
  WireLibraryAttempt
>;

const savedSchema = lazySchema(() =>
  z.object({
    status: z.enum(["saved", "unchanged", "conflict"]),
    artifact_id: z.string(),
    version_id: z.string(),
  }),
);
export type ArtifactAttemptSaved = ValidatedWire<typeof savedSchema, WireSaved>;

const sideSchema = lazySchema(() => z.enum(["yours", "theirs"]));
const combinedSchema = lazySchema(() =>
  z.object({
    current_version_id: z.string(),
    current_number: z.number().int(),
    current_agent: z.string().nullable(),
    starting_number: z.number().int(),
    candidate: z.string(),
    choices: z.array(
      z.object({
        id: z.string(),
        screens: z.array(z.string()),
        title: z.string(),
        subject: z.string(),
        yours: z.string(),
        theirs: z.string(),
        can_yours: z.boolean(),
        can_theirs: z.boolean(),
        chosen: sideSchema.nullable(),
      }),
    ),
    removed: z.array(z.string()),
    design: designSchema,
    whole: z.record(z.string(), sideSchema),
  }),
);
export type ArtifactCombined = ValidatedWire<
  typeof combinedSchema,
  WireCombined
>;

const retriedSchema = lazySchema(() =>
  z.object({ status: z.enum(["saved", "unchanged", "conflict"]) }),
);

/** A version while it is written, and what a person can do about it. */
export const artifactAttempts = {
  async list(artifactId: string): Promise<ArtifactAttempt[]> {
    return z
      .array(attemptSchema)
      .parse(await invoke("artifact_attempts", { artifactId }));
  },
  async library(
    query: ArtifactLibraryQuery,
  ): Promise<ArtifactLibraryAttempt[]> {
    return z
      .array(libraryAttemptSchema)
      .parse(await invoke("artifact_library_attempts", { query }));
  },
  async open(id: string): Promise<ArtifactAttemptDetail> {
    return detailSchema.parse(await invoke("artifact_attempt", { id }));
  },
  async stop(id: string): Promise<void> {
    await invoke("stop_artifact_attempt", { id });
  },
  /** `conflict` when current moved on: nothing was saved and the attempt is kept. */
  async saveAgain(id: string) {
    return retriedSchema.parse(await invoke("retry_artifact_attempt", { id }))
      .status;
  },
  async finish(
    requestId: string,
    id: string,
    choice: ArtifactAttemptChoice,
  ): Promise<ArtifactAttemptSaved> {
    return savedSchema.parse(
      await invoke("finish_artifact_attempt", { requestId, id, choice }),
    );
  },
  async discard(id: string): Promise<void> {
    await invoke("discard_artifact_attempt", { id });
  },
  async openPreview(attemptId: string) {
    return htmlPreviewSessionSchema.parse(
      await invoke("open_artifact_attempt_preview", { attemptId }),
    );
  },
  async openPlayPreview(attemptId: string) {
    return htmlPreviewSessionSchema.parse(
      await invoke("open_artifact_attempt_preview", {
        attemptId,
        forPlay: true,
      }),
    );
  },
  /** Write what the work and current make together, and say what is left to choose. */
  async combine(
    id: string,
    decisions: CombineDecisions,
  ): Promise<ArtifactCombined> {
    return combinedSchema.parse(
      await invoke("combine_artifact_attempt", { id, decisions }),
    );
  },
  async openCombinedPreview(attemptId: string, candidate: string) {
    return htmlPreviewSessionSchema.parse(
      await invoke("open_artifact_combined_preview", { attemptId, candidate }),
    );
  },
  closePreview(token: string) {
    return attachments.closeHtmlPreview(token);
  },
};
