import { g, type Infer } from "@/lib/wire-guard";
import { invoke, structured } from "./bridge-failure";
import {
  publicationAttemptSchema,
  publicationReviewSchema,
  type PublicationResolution,
  type ResolveConfirmation,
} from "./publication";
import {
  choiceOptionSchema,
  previewSchema,
  registeredExtensionSchema,
  savedSourceSchema,
  type SourceConfig,
} from "./sources";

const summaryPartSchema = g.object({
  text: g.string(),
  emphasis: g.boolean(),
});
export type SummaryPart = Infer<typeof summaryPartSchema>;

/** A folder read but not run, and the one approval that adds exactly it. */
const extensionConsentSchema = g.object({
  token: g.string(),
  extension: registeredExtensionSchema,
  executable: g.string(),
  args: g.array(g.string()),
});
export type ExtensionConsent = Infer<typeof extensionConsentSchema>;

const sourceRepositoryRouteSchema = g.object({
  repository: g.string(),
  project_remote: g.string().nullable(),
  project: g.object({ id: g.string(), name: g.string() }).nullable(),
  archived_project_name: g.string().nullable().default(null),
});
export type SourceRepositoryRoute = Infer<typeof sourceRepositoryRouteSchema>;

const projectSourceCandidateSchema = g.object({
  source: g.string(),
  provider: g.string(),
  connection_id: g.string().nullable(),
  name: g.string(),
});
export type ProjectSourceCandidate = Infer<typeof projectSourceCandidateSchema>;

const saveOutcomeSchema = g.object({
  source: savedSourceSchema,
  preview: previewSchema,
});

const connectSourcePreviewSchema = g.object({
  project_id: g.string(),
  project_remote: g.string(),
  provider: g.string(),
  connection_id: g.string().nullable(),
  repository: g.string(),
  source: g.enum(["not_connected", "add_repository", "already_listed"]),
  tickets: g.array(g.string()),
  fingerprint: g.string(),
});
export type ConnectSourcePreview = Infer<typeof connectSourcePreviewSchema>;

const connectSourceMatchCountSchema = g
  .object({ matched: g.number(), complete: g.boolean() })
  .nullable();
export type ConnectSourceMatchCount = NonNullable<
  Infer<typeof connectSourceMatchCountSchema>
>;

const connectSourceOutcomeSchema = g.object({
  repository_added: g.boolean(),
  linked_tickets: g.array(g.string()),
});

const connectionSchema = g.object({ account: g.string() });

const eligibilitySchema = g.discriminatedUnion("kind", [
  g.object({ kind: g.literal("eligible") }),
  g.object({
    kind: g.literal("ineligible"),
    reason: g.enum([
      "trashed",
      "externally_owned",
      "provenance_retained",
      "status",
      "source_not_connected",
      "unsupported",
      "attempt_open",
      "internal_attachments",
      "invalid_destination",
      "destination_not_allowed",
      "preview_required",
    ]),
    message: g.string(),
  }),
]);

/** What publishing would send, exactly, and whether it is allowed. */
const publicationPreviewSchema = g.object({
  reference: g.string(),
  provider: g.string(),
  provider_name: g.string(),
  destination: g.string().nullable(),
  destinations: g.array(g.string()),
  destination_labels: g.record(g.string(), g.string()).optional(),
  title: g.string(),
  body: g.string(),
  /** Identifies this title, description and destination; handed back to publish exactly this. */
  fingerprint: g.string(),
  local: g
    .object({
      activities: g.number().int().nonnegative(),
      plan: g.string().nullable(),
      tags: g.array(g.string()),
      subtickets: g.array(g.string()),
      attachments: g.number().int().nonnegative().default(0),
    })
    .optional(),
  eligibility: eligibilitySchema,
  internal_attachments: g
    .array(g.object({ uri: g.string(), display_name: g.string().nullable() }))
    .default([]),
  attempt: publicationAttemptSchema.nullable(),
});
export type PublicationPreview = Infer<typeof publicationPreviewSchema>;

const publishOutcomeSchema = g.object({
  attempt: publicationAttemptSchema,
  replayed: g.boolean(),
});

export const sourcesLazyParsers = {
  publicationPreview: (reply: unknown) => publicationPreviewSchema.parse(reply),
  publicationReview: (reply: unknown) => publicationReviewSchema.parse(reply),
  repositoryRoutes: (reply: unknown) =>
    g.array(sourceRepositoryRouteSchema).parse(reply),
  connection: (reply: unknown) => connectionSchema.parse(reply),
  configurationSummary: (reply: unknown) =>
    g.array(summaryPartSchema).parse(reply),
  projectSourceCandidates: (reply: unknown) =>
    g.array(projectSourceCandidateSchema).parse(reply),
  connectSourcePreview: (reply: unknown) =>
    connectSourcePreviewSchema.parse(reply),
  connectSourceMatchCount: (reply: unknown) =>
    connectSourceMatchCountSchema.parse(reply),
  connectSourceOutcome: (reply: unknown) =>
    connectSourceOutcomeSchema.parse(reply),
  saveOutcome: (reply: unknown) => saveOutcomeSchema.parse(reply),
  extensionConsent: (reply: unknown) => extensionConsentSchema.parse(reply),
};

export const sourcesLazyClient = {
  /** What publishing a local ticket would send. Makes no network call. */
  async previewPublication(
    reference: string,
    provider: string,
    destination?: string,
  ) {
    return publicationPreviewSchema.parse(
      await structured(
        invoke("preview_publication", {
          reference,
          provider,
          destination: destination ?? null,
        }),
      ),
    );
  },
  async publish(
    reference: string,
    provider: string,
    destination: string | undefined,
    expectedFingerprint: string,
  ) {
    return publishOutcomeSchema.parse(
      await structured(
        invoke("publish_ticket", {
          reference,
          provider,
          destination: destination ?? null,
          expectedFingerprint,
        }),
      ),
    );
  },
  async reviewPublication(reference: string, search: boolean) {
    return publicationReviewSchema.parse(
      await structured(invoke("review_publication", { reference, search })),
    );
  },
  async resolvePublication(
    reference: string,
    resolution: PublicationResolution,
    confirmation: ResolveConfirmation = {},
  ) {
    return publishOutcomeSchema.parse(
      await structured(
        invoke("resolve_publication", {
          reference,
          resolution,
          acceptDifferentContent: confirmation.acceptDifferentContent ?? false,
        }),
      ),
    );
  },
  async repositoryRoutes(connection: string) {
    return g
      .array(sourceRepositoryRouteSchema)
      .parse(await invoke("source_repository_routes", { connection }));
  },
  async checkConnection(
    provider: string,
    config: SourceConfig,
    connection?: string,
  ) {
    return connectionSchema.parse(
      await structured(
        invoke("source_check_connection", {
          provider,
          config,
          ...(connection && { connection }),
        }),
      ),
    );
  },
  async configurationSummary(provider: string, config: SourceConfig) {
    return g
      .array(summaryPartSchema)
      .parse(
        await structured(
          invoke("source_configuration_summary", { provider, config }),
        ),
      );
  },
  async options(
    provider: string,
    field: string,
    query: string,
    config: SourceConfig,
    connection?: string,
  ) {
    return g.array(choiceOptionSchema).parse(
      await structured(
        invoke("source_options", {
          provider,
          field,
          query,
          config,
          ...(connection && { connection }),
        }),
      ),
    );
  },
  async projectSourceCandidates(projectId: string) {
    return g
      .array(projectSourceCandidateSchema)
      .parse(await invoke("project_source_candidates", { projectId }));
  },
  async previewConnectSource(source: string, projectId: string) {
    return connectSourcePreviewSchema.parse(
      await invoke("preview_connect_source", { source, projectId }),
    );
  },
  async connectSourceMatchCount(
    source: string,
    projectId: string,
    expectedFingerprint: string,
  ) {
    return connectSourceMatchCountSchema.parse(
      await invoke("connect_source_match_count", {
        source,
        projectId,
        expectedFingerprint,
      }),
    );
  },
  async connectSource(
    source: string,
    projectId: string,
    expectedFingerprint: string,
  ) {
    return connectSourceOutcomeSchema.parse(
      await invoke("connect_source", {
        source,
        projectId,
        expectedFingerprint,
      }),
    );
  },
  /** Lists what discovery would match. Imports and saves nothing. */
  async preview(provider: string, config: SourceConfig, connection?: string) {
    return previewSchema.parse(
      await structured(
        invoke("source_preview", {
          provider,
          config,
          ...(connection && { connection }),
        }),
      ),
    );
  },
  /** Validates, previews, and saves the discovery configuration. Imports nothing. */
  async save(provider: string, config: SourceConfig, connection?: string) {
    return saveOutcomeSchema.parse(
      await structured(
        invoke("save_source", {
          provider,
          config,
          ...(connection && { connection }),
        }),
      ),
    );
  },
  async add(
    provider: string,
    connection: string,
    name: string,
    config: SourceConfig,
  ) {
    return saveOutcomeSchema.parse(
      await structured(
        invoke("add_source_connection", {
          provider,
          connection,
          name,
          config,
        }),
      ),
    );
  },
  async rename(connection: string, name: string) {
    return savedSourceSchema.parse(
      await structured(
        invoke("rename_source_connection", { connection, name }),
      ),
    );
  },
  async signIn(connection: string, credentials: SourceConfig) {
    return savedSourceSchema.parse(
      await structured(
        invoke("update_source_credentials", { connection, credentials }),
      ),
    );
  },
  async remove(connection: string) {
    await structured(invoke("remove_source_connection", { connection }));
  },
  async prepareExtension(path: string) {
    return extensionConsentSchema.parse(
      await structured(invoke("source_extension_prepare", { path })),
    );
  },
  async addExtension(token: string) {
    return registeredExtensionSchema.parse(
      await structured(invoke("source_extension_add", { token })),
    );
  },
  async cancelExtension(token: string) {
    await structured(invoke("source_extension_cancel", { token }));
  },
  async removeExtension(id: string) {
    await structured(invoke("source_extension_remove", { id }));
  },
};
