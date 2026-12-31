import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { ArtifactView as WireArtifactView } from "./bindings/ArtifactView";
import type { ArtifactViewVersion as WireArtifactVersion } from "./bindings/ArtifactViewVersion";
import type { ArtifactCleanup as WireArtifactCleanup } from "./bindings/ArtifactCleanup";
import type { ArtifactReleaseOutcome as WireArtifactReleaseOutcome } from "./bindings/ArtifactReleaseOutcome";
import type { ArtifactSaveOptions as WireArtifactSaveOptions } from "./bindings/ArtifactSaveOptions";
import type { ArtifactSaveInput as WireArtifactSaveInput } from "./bindings/ArtifactSaveInput";
import type { ArtifactEditInput as WireArtifactEditInput } from "./bindings/ArtifactEditInput";
import type { ArtifactSourceInput as WireArtifactSourceInput } from "./bindings/ArtifactSourceInput";
import type { ArtifactLibraryEntry as WireArtifactLibraryEntry } from "./bindings/ArtifactLibraryEntry";
import type { ArtifactLibraryFilters as WireArtifactLibraryFilters } from "./bindings/ArtifactLibraryFilters";
import type { ArtifactLibraryPage as WireArtifactLibraryPage } from "./bindings/ArtifactLibraryPage";
import type { ArtifactLibraryQuery as WireArtifactLibraryQuery } from "./bindings/ArtifactLibraryQuery";
import type { ArtifactCard as WireArtifactCard } from "./bindings/ArtifactCard";
import type { ChatArtifact as WireChatArtifact } from "./bindings/ChatArtifact";
import type { ChatArtifactFile as WireChatArtifactFile } from "./bindings/ChatArtifactFile";
import type { ValidatedWire } from "./validated-wire";

export const artifactTypes = [
  "design",
  "image",
  "video",
  "audio",
  "presentation",
  "spreadsheet",
  "file",
] as const;

export const artifactTypeSchema = lazySchema(() => z.enum(artifactTypes));
export type ArtifactType = z.infer<typeof artifactTypeSchema>;

export const artifactFileSchema = lazySchema(() =>
  z.object({
    name: z.string(),
    role: z.string(),
    primary: z.boolean(),
    file_id: z.string(),
    filename: z.string(),
    size_bytes: z.number().nonnegative(),
    locator: z.string(),
    target: z.string().nullable(),
    missing: z.string().nullable(),
    // Always sent; optional for the fixtures that predate it.
    removed: z.boolean().optional(),
  }),
);
export type ArtifactFile = z.infer<typeof artifactFileSchema>;

export const artifactViewSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    title: z.string(),
    summary: z.string().nullable(),
    artifact_type: artifactTypeSchema,
    tags: z.array(z.string()),
    created_by: z.string().nullable(),
    updated_at: z.string(),
    current_version_id: z.string(),
    current_number: z.number().int(),
    next_number: z.number().int(),
    version_id: z.string(),
    number: z.number().int(),
    approved: z
      .object({ version_id: z.string(), number: z.number().int() })
      .nullable(),
    unresolved: z.boolean(),
    favorite: z.boolean(),
    archived: z.boolean(),
    files: z.array(artifactFileSchema),
    links: z.array(
      z.object({
        kind: z.enum(["ticket", "plan", "document"]),
        record: z.string(),
        label: z.string(),
        pinned: z
          .object({ version_id: z.string(), number: z.number().int() })
          .nullable(),
        removable: z.boolean(),
      }),
    ),
    chat: z
      .object({ chat_id: z.string(), title: z.string().nullable() })
      .nullable(),
  }),
);
export type ArtifactView = ValidatedWire<
  typeof artifactViewSchema,
  WireArtifactView
>;

const artifactVersionSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    number: z.number().int(),
    current: z.boolean(),
    saved_at: z.string(),
    saved_by: z.string().nullable(),
    device: z.string().nullable(),
    note: z.string().nullable(),
    restored_from: z.number().int().nullable(),
    approvals: z.array(z.object({ by: z.string().nullable(), at: z.string() })),
    removed: z.boolean(),
    contender: z.boolean(),
    shared_base: z.boolean(),
    draft_base: z.number().int().nullable(),
    passed_over: z.array(z.string()),
  }),
);
export type ArtifactVersionSummary = ValidatedWire<
  typeof artifactVersionSchema,
  WireArtifactVersion
>;

const cleanupVersionSchema = lazySchema(() =>
  z.object({
    version_id: z.string(),
    number: z.number().int(),
    status: z.enum(["eligible", "protected", "released"]),
    reasons: z.array(
      z.object({
        code: z.enum([
          "current",
          "contender",
          "shared_base",
          "accepted",
          "pinned",
          "discussed",
          "draft",
          "released",
        ]),
        message: z.string(),
      }),
    ),
    kept: z.array(
      z.object({ member: z.string(), held_by: z.array(z.string()) }),
    ),
    reclaimable: z.array(z.string()),
  }),
);
const artifactCleanupSchema = lazySchema(() =>
  z.object({ id: z.string(), versions: z.array(cleanupVersionSchema) }),
);
export type ArtifactCleanup = ValidatedWire<
  typeof artifactCleanupSchema,
  WireArtifactCleanup
>;
export type ArtifactVersionCleanup = ArtifactCleanup["versions"][number];
const releaseOutcomeSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    status: z.enum(["released", "refused"]),
    released: z.array(z.string()),
    refused: z.array(cleanupVersionSchema),
  }),
);
export type ArtifactReleaseOutcome = ValidatedWire<
  typeof releaseOutcomeSchema,
  WireArtifactReleaseOutcome
>;

const artifactSaveOptionsSchema = lazySchema(() =>
  z.object({
    filename: z.string(),
    suggested_type: artifactTypeSchema,
    owner: z.string().nullable(),
    continuations: z.array(
      z.object({
        artifact_id: z.string(),
        title: z.string(),
        artifact_type: artifactTypeSchema,
        current_version_id: z.string(),
      }),
    ),
    links: z.array(
      z.object({
        kind: z.enum(["ticket", "plan"]),
        record: z.string(),
        label: z.string(),
      }),
    ),
  }),
);
export type ArtifactSaveOptions = ValidatedWire<
  typeof artifactSaveOptionsSchema,
  WireArtifactSaveOptions
>;

const artifactVersionSaveSchema = lazySchema(() =>
  z.object({
    status: z.enum(["saved", "unchanged", "conflict"]),
    view: artifactViewSchema,
    draft_version_id: z.string().nullable(),
  }),
);

const artifactCardSchema = lazySchema(() =>
  z.object({
    artifact_id: z.string(),
    version_id: z.string(),
    title: z.string(),
    artifact_type: artifactTypeSchema,
    number: z.number().int(),
    current_version_id: z.string(),
    released: z.boolean(),
    incomplete: z.boolean(),
    primary: z.string(),
    primary_filename: z.string(),
    thumbnail: z
      .object({
        attachment_id: z.string(),
        target: z.string().nullable(),
        locator: z.string(),
      })
      .nullable(),
  }),
);
export type ArtifactCard = ValidatedWire<
  typeof artifactCardSchema,
  WireArtifactCard
>;
const chatArtifactSchema = lazySchema(() =>
  z.object({
    turn_id: z.string().nullable(),
    saved_at: z.string(),
    card: artifactCardSchema,
  }),
);
export type ChatArtifact = ValidatedWire<
  typeof chatArtifactSchema,
  WireChatArtifact
>;

export type ArtifactSource = WireArtifactSourceInput;
export type ChatArtifactFile = WireChatArtifactFile;
export type ArtifactSaveInput = WireArtifactSaveInput;
export type ArtifactEditInput = WireArtifactEditInput;

export type ArtifactLibraryQuery = WireArtifactLibraryQuery;
export type ArtifactLibraryView = ArtifactLibraryQuery["view"];

const namedSchema = lazySchema(() =>
  z.object({ id: z.string(), name: z.string() }),
);
const ticketLinkSchema = lazySchema(() =>
  z.object({ id: z.string(), reference: z.string() }),
);

export const libraryEntrySchema = lazySchema(() =>
  z.object({
    id: z.string(),
    title: z.string(),
    summary: z.string().nullable(),
    artifact_type: artifactTypeSchema,
    current_version_id: z.string(),
    number: z.number().int(),
    changed_at: z.string(),
    author: z.string().nullable(),
    projects: z.array(namedSchema),
    plans: z.array(namedSchema),
    tickets: z.array(ticketLinkSchema),
    tags: z.array(z.string()),
    favorite: z.boolean(),
    archived: z.boolean(),
    unresolved: z.boolean(),
    incomplete: z.boolean(),
    member_count: z.number().int(),
    primary: z.string(),
    primary_filename: z.string(),
    thumbnail: z
      .object({
        attachment_id: z.string(),
        target: z.string().nullable(),
        locator: z.string(),
      })
      .nullable(),
  }),
);
export type ArtifactLibraryEntry = ValidatedWire<
  typeof libraryEntrySchema,
  WireArtifactLibraryEntry
>;

const artifactLibraryPageSchema = lazySchema(() =>
  z.object({
    entries: z.array(libraryEntrySchema),
    total: z.number().int().nonnegative(),
  }),
);
export type ArtifactLibraryPage = ValidatedWire<
  typeof artifactLibraryPageSchema,
  WireArtifactLibraryPage
>;

const artifactLibraryFiltersSchema = lazySchema(() =>
  z.object({
    authors: z.array(z.string()),
    by_person: z.boolean(),
    tags: z.array(z.string()),
    tickets: z.array(ticketLinkSchema),
    plans: z.array(namedSchema),
    projects: z.array(namedSchema),
  }),
);
export type ArtifactLibraryFilterValues = ValidatedWire<
  typeof artifactLibraryFiltersSchema,
  WireArtifactLibraryFilters
>;

export const artifacts = {
  async chatArtifacts(chatId: string): Promise<ChatArtifact[]> {
    return z
      .array(chatArtifactSchema)
      .parse(await invoke("chat_artifacts", { chatId }));
  },
  async card(id: string, versionId: string): Promise<ArtifactCard | null> {
    return artifactCardSchema
      .nullable()
      .parse(await invoke("artifact_card", { id, versionId }));
  },
  async library(query: ArtifactLibraryQuery): Promise<ArtifactLibraryPage> {
    return artifactLibraryPageSchema.parse(
      await invoke("artifact_library", { query }),
    );
  },
  async filterValues(): Promise<ArtifactLibraryFilterValues> {
    return artifactLibraryFiltersSchema.parse(
      await invoke("artifact_library_filters"),
    );
  },
  async open(id: string, versionId?: string): Promise<ArtifactView> {
    return artifactViewSchema.parse(
      await invoke("artifact_open", { id, versionId: versionId ?? null }),
    );
  },
  async versions(id: string): Promise<ArtifactVersionSummary[]> {
    return z
      .array(artifactVersionSchema)
      .parse(await invoke("artifact_versions", { id }));
  },
  async saveOptions(source: ArtifactSource): Promise<ArtifactSaveOptions> {
    return artifactSaveOptionsSchema.parse(
      await invoke("artifact_save_options", { source }),
    );
  },
  async save(
    requestId: string,
    input: ArtifactSaveInput,
  ): Promise<ArtifactView> {
    return artifactViewSchema.parse(
      await invoke("save_artifact", { requestId, input }),
    );
  },
  async addVersion(
    requestId: string,
    id: string,
    expectedVersionId: string,
    source: ArtifactSource,
  ) {
    return artifactVersionSaveSchema.parse(
      await invoke("add_artifact_version", {
        requestId,
        id,
        expectedVersionId,
        source,
      }),
    );
  },
  async setFavorite(id: string, favorite: boolean): Promise<ArtifactView> {
    return artifactViewSchema.parse(
      await invoke("set_artifact_favorite", { id, favorite }),
    );
  },
  async setArchived(id: string, archived: boolean): Promise<ArtifactView> {
    return artifactViewSchema.parse(
      await invoke("set_artifact_archived", { id, archived }),
    );
  },
  async approve(
    requestId: string,
    id: string,
    versionId: string,
  ): Promise<ArtifactView> {
    return artifactViewSchema.parse(
      await invoke("artifact_approve", { requestId, id, versionId }),
    );
  },
  async restore(
    requestId: string,
    id: string,
    versionId: string,
    expectedVersionId: string,
  ): Promise<ArtifactView> {
    return artifactViewSchema.parse(
      await invoke("artifact_restore", {
        requestId,
        id,
        versionId,
        expectedVersionId,
      }),
    );
  },
  async applyDraft(
    requestId: string,
    id: string,
    draftVersionId: string,
    expectedVersionId: string,
  ): Promise<ArtifactView> {
    return artifactViewSchema.parse(
      await invoke("artifact_apply_draft", {
        requestId,
        id,
        draftVersionId,
        expectedVersionId,
      }),
    );
  },
  /** Fetches the Files of one version that are not on this computer. */
  async download(id: string, versionId: string): Promise<ArtifactView> {
    return artifactViewSchema.parse(
      await invoke("artifact_download", { id, versionId }),
    );
  },
  async choose(
    requestId: string,
    id: string,
    versionId: string,
    seen: string[],
  ): Promise<ArtifactView> {
    return artifactViewSchema.parse(
      await invoke("artifact_choose", { requestId, id, versionId, seen }),
    );
  },
  async saveAlternative(
    requestId: string,
    id: string,
    versionId: string,
    title: string,
  ): Promise<ArtifactView> {
    return artifactViewSchema.parse(
      await invoke("artifact_save_alternative", {
        requestId,
        id,
        versionId,
        title,
      }),
    );
  },
  async cleanup(id: string): Promise<ArtifactCleanup> {
    return artifactCleanupSchema.parse(
      await invoke("artifact_cleanup", { id }),
    );
  },
  async releaseSize(id: string, versionIds: string[]): Promise<number> {
    return z
      .number()
      .nonnegative()
      .parse(await invoke("artifact_release_size", { id, versionIds }));
  },
  async release(
    requestId: string,
    id: string,
    versionIds: string[],
  ): Promise<ArtifactReleaseOutcome> {
    return releaseOutcomeSchema.parse(
      await invoke("artifact_release", { requestId, id, versionIds }),
    );
  },
  async edit(id: string, edit: ArtifactEditInput): Promise<ArtifactView> {
    return artifactViewSchema.parse(
      await invoke("edit_artifact", { id, edit }),
    );
  },
};
