import { z } from "zod";
import { artifactTypeSchema, artifactViewSchema } from "@/lib/api/artifacts";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { ArtifactGroupingResult as WireGroupingResult } from "./bindings/ArtifactGroupingResult";
import type { ArtifactGroupingUndo as WireGroupingUndo } from "./bindings/ArtifactGroupingUndo";
import type { ArtifactLinked as WireArtifactLinked } from "./bindings/ArtifactLinked";
import type { ArtifactLinkTarget as WireArtifactLinkTarget } from "./bindings/ArtifactLinkTarget";
import type { ArtifactOlderChoice } from "./bindings/ArtifactOlderChoice";
import type { ArtifactOlderCount as WireOlderCount } from "./bindings/ArtifactOlderCount";
import type { ArtifactOlderFiles as WireOlderFiles } from "./bindings/ArtifactOlderFiles";
import type { ArtifactOwnerInput } from "./bindings/ArtifactOwnerInput";
import type { ValidatedWire } from "./validated-wire";

export type { ArtifactOlderChoice, ArtifactOwnerInput };

const linkedSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    title: z.string().nullable(),
    artifact_type: artifactTypeSchema.nullable(),
    pinned: z.number().int().nullable(),
    uri: z.string(),
  }),
);
export type ArtifactLinked = ValidatedWire<
  typeof linkedSchema,
  WireArtifactLinked
>;

const versionNumber = lazySchema(() =>
  z.object({ version_id: z.string(), number: z.number().int() }),
);
const placeSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({
      kind: z.literal("range"),
      sheet: z.string(),
      range: z.string(),
    }),
    z.object({ kind: z.literal("screen"), id: z.string() }),
    z.object({
      kind: z.literal("slide"),
      number: z.number().int(),
      id: z.number().int(),
    }),
  ]),
);
const linkTargetSchema = lazySchema(() =>
  z.object({
    title: z.string().nullable(),
    current_version_id: z.string().nullable(),
    resolution: z.object({
      artifact_id: z.string(),
      pinned_version_id: z.string().nullable(),
      target: z.discriminatedUnion("state", [
        versionNumber.extend({ state: z.literal("version") }),
        versionNumber.extend({ state: z.literal("released") }),
        z.object({
          state: z.literal("unresolved"),
          candidates: z.array(versionNumber),
        }),
        z.object({ state: z.literal("missing") }),
      ]),
      place: placeSchema.nullable().optional(),
    }),
  }),
);
export type ArtifactLinkTarget = ValidatedWire<
  typeof linkTargetSchema,
  WireArtifactLinkTarget
>;

const olderCountSchema = lazySchema(() =>
  z.object({ files: z.number().int(), grouped: z.number().int() }),
);
export type ArtifactOlderCount = ValidatedWire<
  typeof olderCountSchema,
  WireOlderCount
>;

const memberSchema = lazySchema(() =>
  z.object({
    name: z.string(),
    role: z.string(),
    file_id: z.string(),
    revision_id: z.string(),
  }),
);
const proposalSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    title: z.string(),
    type: artifactTypeSchema,
    primary: z.string(),
    reason: z.string(),
    owner: z
      .object({ kind: z.string(), id: z.string(), label: z.string() })
      .nullable()
      .default(null),
    inputs: z.array(z.object({ file_id: z.string(), snapshot: z.string() })),
    versions: z.array(
      z.object({
        saved_at: z.string().nullable().default(null),
        members: z.array(memberSchema),
      }),
    ),
  }),
);
const stepSchema = lazySchema(() =>
  z.object({ member: memberSchema, filename: z.string() }),
);
const olderFilesSchema = lazySchema(() =>
  z.object({
    groups: z.array(
      z.object({
        proposal: proposalSchema,
        steps: z.array(stepSchema),
        uncertain: z.array(
          z.object({ proposal: proposalSchema, steps: z.array(stepSchema) }),
        ),
      }),
    ),
    groupings: z.array(
      z.object({
        id: z.string(),
        origin: z.object({ created_at: z.string() }),
        artifacts: z.array(
          z.object({
            artifact_id: z.string(),
            title: z.string(),
            undone_at: z.string().nullable(),
            kept: z.boolean(),
          }),
        ),
      }),
    ),
  }),
);
export type ArtifactOlderFiles = ValidatedWire<
  typeof olderFilesSchema,
  WireOlderFiles
>;
export type ArtifactOlderGroup = ArtifactOlderFiles["groups"][number];
export type ArtifactOlderStep = ArtifactOlderGroup["steps"][number];

const groupingResultSchema = lazySchema(() =>
  z.object({
    grouping_id: z.string().nullable(),
    groups: z.array(
      z.object({
        proposal_id: z.string(),
        title: z.string(),
        status: z.enum(["created", "refused"]),
        artifact_id: z.string().nullable(),
        current_version_id: z.string().nullable(),
        reason: z.string().nullable(),
      }),
    ),
  }),
);
export type ArtifactGroupingResult = ValidatedWire<
  typeof groupingResultSchema,
  WireGroupingResult
>;

const groupingUndoSchema = lazySchema(() =>
  z.object({
    grouping_id: z.string(),
    artifacts: z.array(
      z.object({
        artifact_id: z.string(),
        title: z.string(),
        status: z.enum(["removed", "already_removed", "kept"]),
        reason: z.string().nullable(),
      }),
    ),
  }),
);
export type ArtifactGroupingUndo = ValidatedWire<
  typeof groupingUndoSchema,
  WireGroupingUndo
>;

export const artifactOrganizeLazy = {
  async link(id: string, owner: ArtifactOwnerInput, versionId: string | null) {
    return artifactViewSchema.parse(
      await invoke("link_artifact", { id, owner, versionId }),
    );
  },
  /** `versionId` names a pinned link; empty for the one that follows current. */
  async unlink(id: string, owner: ArtifactOwnerInput, versionId: string) {
    return artifactViewSchema.parse(
      await invoke("unlink_artifact", { id, owner, versionId }),
    );
  },
  async linked(owner: ArtifactOwnerInput): Promise<ArtifactLinked[]> {
    return z
      .array(linkedSchema)
      .parse(await invoke("linked_artifacts", { owner }));
  },
  async resolve(uri: string): Promise<ArtifactLinkTarget> {
    return linkTargetSchema.parse(
      await invoke("resolve_artifact_link", { uri }),
    );
  },
  async olderCount(): Promise<ArtifactOlderCount> {
    return olderCountSchema.parse(await invoke("artifact_older_count"));
  },
  async olderFiles(): Promise<ArtifactOlderFiles> {
    return olderFilesSchema.parse(await invoke("artifact_older_files"));
  },
  async group(
    requestId: string,
    choices: ArtifactOlderChoice[],
  ): Promise<ArtifactGroupingResult> {
    return groupingResultSchema.parse(
      await invoke("group_older_files", { requestId, choices }),
    );
  },
  async undo(id: string): Promise<ArtifactGroupingUndo> {
    return groupingUndoSchema.parse(
      await invoke("undo_artifact_grouping", { id }),
    );
  },
};
