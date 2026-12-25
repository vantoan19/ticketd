import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { ArtifactView as WireArtifactView } from "./bindings/ArtifactView";
import type { ArtifactViewVersion as WireArtifactVersion } from "./bindings/ArtifactViewVersion";
import type { ArtifactSaveOptions as WireArtifactSaveOptions } from "./bindings/ArtifactSaveOptions";
import type { ArtifactSaveInput as WireArtifactSaveInput } from "./bindings/ArtifactSaveInput";
import type { ArtifactEditInput as WireArtifactEditInput } from "./bindings/ArtifactEditInput";
import type { ArtifactSourceInput as WireArtifactSourceInput } from "./bindings/ArtifactSourceInput";
import type { ArtifactLibraryEntry as WireArtifactLibraryEntry } from "./bindings/ArtifactLibraryEntry";
import type { ArtifactLibraryFilters as WireArtifactLibraryFilters } from "./bindings/ArtifactLibraryFilters";
import type { ArtifactLibraryPage as WireArtifactLibraryPage } from "./bindings/ArtifactLibraryPage";
import type { ArtifactLibraryQuery as WireArtifactLibraryQuery } from "./bindings/ArtifactLibraryQuery";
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

const artifactFileSchema = lazySchema(() =>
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
    approved: z.boolean(),
  }),
);
export type ArtifactVersionSummary = ValidatedWire<
  typeof artifactVersionSchema,
  WireArtifactVersion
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
  }),
);

export type ArtifactSource = WireArtifactSourceInput;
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

const artifactLibraryEntrySchema = lazySchema(() =>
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
  typeof artifactLibraryEntrySchema,
  WireArtifactLibraryEntry
>;

const artifactLibraryPageSchema = lazySchema(() =>
  z.object({
    entries: z.array(artifactLibraryEntrySchema),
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
  async edit(id: string, edit: ArtifactEditInput): Promise<ArtifactView> {
    return artifactViewSchema.parse(
      await invoke("edit_artifact", { id, edit }),
    );
  },
};
