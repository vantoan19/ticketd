import { Channel } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { g, type Infer } from "@/lib/wire-guard";
import { BridgeFailure, invoke, structured, toFailure } from "./bridge-failure";
import { publicationAttemptSchema } from "./publication";
import type { PublicationResolution, ResolveConfirmation } from "./publication";
import type {
  ConnectSourceMatchCount,
  ConnectSourcePreview,
  ExtensionConsent,
  ProjectSourceCandidate,
  PublicationPreview,
  SourceRepositoryRoute,
  SummaryPart,
  sourcesLazyClient,
} from "./sources-lazy";

export type {
  ConnectSourceMatchCount,
  ConnectSourcePreview,
  ExtensionConsent,
  ProjectSourceCandidate,
  PublicationPreview,
  SourceRepositoryRoute,
  SummaryPart,
};

export const choiceOptionSchema = g.object({
  value: g.string(),
  label: g.string(),
  description: g.string().nullish(),
});
export type ChoiceOption = Infer<typeof choiceOptionSchema>;

const fieldBase = () => ({
  key: g.string(),
  label: g.string(),
  help: g.string().nullish(),
  required: g.boolean(),
  placeholder: g.string().nullish(),
  pattern: g.object({ regex: g.string(), message: g.string() }).nullish(),
  advanced: g.boolean().optional(),
  show_if: g.string().nullish(),
});

const optionSourceSchema = g.discriminatedUnion("source", [
  g.object({
    source: g.literal("static"),
    options: g.array(choiceOptionSchema),
  }),
  g.object({
    source: g.literal("dynamic"),
    depends_on: g.array(g.string()),
  }),
]);

const schemaFieldSchema = g.discriminatedUnion("type", [
  g.object({
    ...fieldBase(),
    type: g.literal("text"),
    format: g.string().nullish(),
  }),
  g.object({
    ...fieldBase(),
    type: g.literal("multi_select"),
    options: optionSourceSchema,
    allow_custom: g.boolean(),
    min_items: g.number(),
    max_items: g.number(),
    format: g.string().nullish(),
  }),
  g.object({ ...fieldBase(), type: g.literal("link"), url: g.string() }),
  g.object({ ...fieldBase(), type: g.literal("secret") }),
]);
export type SchemaField = Infer<typeof schemaFieldSchema>;

const fieldPresentationSchema = g.object({
  placeholder: g.string().nullish(),
  additional_placeholder: g.string().nullish(),
});
export type FieldPresentation = Infer<typeof fieldPresentationSchema>;

const presentationSchema = g.object({
  icon_svg: g.string().nullish(),
  sign_in: g.object({
    terminal_hint: g.string().nullish(),
    desktop_hint: g.string().nullish(),
    desktop_instruction: g.string().nullish(),
  }),
  fields: g.record(g.string(), fieldPresentationSchema),
  target: g
    .object({
      field: g.string(),
      label: g.string(),
      example: g.string(),
      choose: g.string(),
      add: g.string(),
    })
    .nullish(),
  discovery_note: g.string().nullish(),
  pull_request_link: g
    .object({ host: g.string(), segment: g.string() })
    .nullish(),
  hosts: g.array(g.string()),
});

const connectorSchema = g.object({
  provider: g.string(),
  name: g.string(),
  contract_version: g.number(),
  capabilities: g.array(g.string()),
  schema: g.object({ fields: g.array(schemaFieldSchema) }),
  presentation: presentationSchema.optional(),
});
export type Connector = Infer<typeof connectorSchema>;

/** Validated configuration values as the core stores them. */
const configSchema = g.record(g.string(), g.unknown());
export type SourceConfig = Infer<typeof configSchema>;

export const savedSourceSchema = g.object({
  id: g.string().optional(),
  name: g.string().optional(),
  provider: g.string(),
  config: configSchema,
  account: g.string(),
  saved_at: g.string(),
  secret_fields: g.array(g.string()).optional(),
  session_secret_fields: g.array(g.string()).optional(),
});
export type SavedSource = Infer<typeof savedSourceSchema>;

/** A program a person added as a source: what it runs, where it connects, where it came from. */
export const registeredExtensionSchema = g.object({
  id: g.string(),
  version: g.string(),
  /** The registry's own copy of the folder. */
  path: g.string(),
  development: g.boolean(),
  hosts: g.array(g.string()),
  /** The program and its arguments as the manifest names them: `node dist/index.js`. */
  command: g.string(),
  /** The folder it was added from, when known. */
  origin: g.string().optional(),
});
export type RegisteredExtension = Infer<typeof registeredExtensionSchema>;

const extensionStateSchema = registeredExtensionSchema.extend({
  /** Its files changed since they were approved, so it is stopped until added again. */
  stopped: g.boolean(),
  bundled: g.boolean(),
});
export type ExtensionState = Infer<typeof extensionStateSchema>;

/** The codes of a folder that cannot be added, said before any consent. */
export const FOLDER_REFUSALS = [
  "not_a_folder",
  "no_manifest",
  "needs_newer_ticketd",
  "invalid_manifest",
] as const;

const sourceEntrySchema = g.object({
  connector: connectorSchema,
  saved: savedSourceSchema.nullable(),
  connection_presentation: g
    .object({
      target_labels: g.record(g.string(), g.string()),
      open_url: g.string().nullable(),
      open_label: g.string().optional(),
      target_plural: g.string().optional(),
    })
    .optional(),
  next_id: g.string().optional(),
  integration_revision: g.string().optional(),
  development: g.boolean().optional(),
  unavailable: g.boolean().optional(),
  extension: extensionStateSchema.optional(),
});
export type SourceEntry = Infer<typeof sourceEntrySchema>;

export function providerName(
  provider: string,
  entries: readonly SourceEntry[],
): string {
  return (
    entries.find(({ connector }) => connector.provider === provider)?.connector
      .name ?? provider
  );
}

export const previewSchema = g.object({
  provider: g.string(),
  account: g.string(),
  issues: g.array(
    g.object({
      display: g.string(),
      label: g.string().optional(),
      url: g.string(),
      title: g.string(),
      ticket: g.string().nullish(),
      assignees: g.array(g.string()),
      labels: g.array(g.string()),
      updated_at: g.string(),
    }),
  ),
  matched: g.number(),
  new: g.number().optional(),
  already_here: g.number().optional(),
  complete: g.boolean(),
});
export type DiscoveryPreview = Infer<typeof previewSchema>;

const refreshReportSchema = g.object({
  imported: g.array(g.string()),
  updated: g.array(g.string()),
  unchanged: g.number(),
  failures: g.array(
    g.object({
      provider: g.string(),
      reference: g.string().nullable(),
      code: g.string(),
      message: g.string(),
      /** What the failure is about: the source, one ticket, one repository or one thread. */
      scope: g
        .enum(["source", "ticket", "partition", "conversation"])
        .catch("source"),
    }),
  ),
  refreshed_at: g.string(),
});
export type RefreshReport = Infer<typeof refreshReportSchema>;

const refreshEventSchema = g.discriminatedUnion("kind", [
  g.object({ kind: g.literal("started") }),
  g.object({
    kind: g.literal("progress"),
    completed: g.number().int().nonnegative(),
    total: g.number().int().nonnegative().nullish(),
  }),
]);
const refreshProgressSchema = g.object({
  completed: g.number().int().nonnegative(),
  total: g.number().int().nonnegative().nullish(),
});
export type SourceRefreshProgress = Infer<typeof refreshProgressSchema>;

const refreshActivitySchema = g.object({
  generation: g.number().int().nonnegative(),
  finished: g.number().int().nonnegative(),
  connections: g.record(g.string(), refreshProgressSchema.nullable()),
});
export type SourceRefreshActivity = Infer<typeof refreshActivitySchema>;
type RefreshEvent = Infer<typeof refreshEventSchema>;

export async function onSourceRefreshActivity(
  handler: (status: SourceRefreshActivity) => void,
): Promise<() => void> {
  if (!("__TAURI_INTERNALS__" in window)) return () => {};
  return listen<unknown>("source-refresh-activity", (event) => {
    const activity = refreshActivitySchema.safeParse(event.payload);
    if (activity.success) handler(activity.data);
  });
}

/** How a source is doing, as the core decides it. Clients only word it. */
export const sourceHealthValues = [
  "waiting",
  "synced",
  "delayed",
  "unavailable",
  "partial",
] as const;
export type SourceHealthState = (typeof sourceHealthValues)[number];

const sourceStatusSchema = g.object({
  provider: g.string(),
  health: g.enum(sourceHealthValues),
  connection_id: g.string().optional(),
  last_attempt_at: g.string().nullable(),
  /** The last run in which the source could be read. */
  last_refreshed_at: g.string().nullable(),
  last_checked_tickets: g.number().int().nonnegative().nullish(),
  tracked_tickets: g.number().int().nonnegative().optional(),
  error: g.object({ code: g.string(), message: g.string() }).nullable(),
  /** When the current streak of failed runs began. */
  failing_since: g.string().nullable(),
  /** The earliest time the source asked to be contacted again. */
  retry_after: g.string().nullable(),
  unavailable_tickets: g.number(),
  /** The discovery rules the last run skipped because they could not be read. */
  partial_message: g.string().nullable(),
});
export type SourceStatus = Infer<typeof sourceStatusSchema>;

const sourceHealthSchema = g.object({
  /** A refresh is running now: startup, periodic, or explicit. */
  refreshing: g.boolean(),
  sources: g.array(sourceStatusSchema),
  /** How often the periodic refresh runs while the app is open, in seconds. */
  interval_secs: g.number().nullish(),
});
export type SourceHealth = Infer<typeof sourceHealthSchema>;

/** A failed source operation: the same structured failure every bridge command reports. */
export { BridgeFailure as SourceFailure, toFailure as toSourceFailure };

const publishOutcomeSchema = g.object({
  attempt: publicationAttemptSchema,
  replayed: g.boolean(),
});

let resolvedLazy: typeof import("./sources-lazy") | null = null;
let loadingLazy: Promise<typeof import("./sources-lazy")> | null = null;
function loadLazy() {
  if (resolvedLazy) return Promise.resolve(resolvedLazy);
  return (loadingLazy ??= import("./sources-lazy")
    .then((mod) => {
      resolvedLazy = mod;
      return mod;
    })
    .catch((err: unknown) => {
      loadingLazy = null;
      throw err;
    }));
}

async function parseLazy<T>(
  raw: Promise<unknown>,
  parse: (
    parsers: (typeof import("./sources-lazy"))["sourcesLazyParsers"],
    reply: unknown,
  ) => T,
): Promise<T> {
  const loading = resolvedLazy ? null : loadLazy();
  loading?.catch(() => {});
  const reply = await raw;
  const mod = resolvedLazy ?? (await loading!);
  return parse(mod.sourcesLazyParsers, reply);
}

const bootSourcesClient = {
  /**
   * Imports matching issues and refreshes every externally owned ticket, or only
   * `ticket`. Saved content stays in place when the source cannot be reached; the
   * report names what failed.
   */
  async refresh(
    ticket?: string,
    connection?: string,
    retry = false,
    control?: { id: string; update: (event: RefreshEvent) => void },
  ) {
    const updates = control ? new Channel<unknown>() : undefined;
    if (control && updates) {
      updates.onmessage = (value) =>
        control.update(refreshEventSchema.parse(value));
    }
    return refreshReportSchema.parse(
      await structured(
        invoke("refresh_sources", {
          ticket: ticket ?? null,
          ...(connection && { connection }),
          ...(retry && { retry }),
          ...(control && { refreshId: control.id, updates }),
        }),
      ),
    );
  },
  async refreshActivity() {
    return refreshActivitySchema.parse(
      await structured(invoke("source_refresh_activity")),
    );
  },
  async cancelRefresh(refreshId: string) {
    return g
      .boolean()
      .parse(await structured(invoke("cancel_source_refresh", { refreshId })));
  },
  /** Persisted freshness of each source and whether a refresh is running. No network I/O. */
  async health() {
    return sourceHealthSchema.parse(await structured(invoke("source_health")));
  },
  /** The registered sources and what is saved for each. */
  async list() {
    return g
      .array(sourceEntrySchema)
      .parse(await structured(invoke("list_sources")));
  },
  async previewPublication(
    reference: string,
    provider: string,
    destination?: string,
  ) {
    return parseLazy(
      structured(
        invoke("preview_publication", {
          reference,
          provider,
          destination: destination ?? null,
        }),
      ),
      (p, reply) => p.publicationPreview(reply),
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
    return parseLazy(
      structured(invoke("review_publication", { reference, search })),
      (p, reply) => p.publicationReview(reply),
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
    return parseLazy(
      invoke("source_repository_routes", { connection }),
      (p, reply) => p.repositoryRoutes(reply),
    );
  },
  async checkConnection(
    provider: string,
    config: SourceConfig,
    connection?: string,
  ) {
    return parseLazy(
      structured(
        invoke("source_check_connection", {
          provider,
          config,
          ...(connection && { connection }),
        }),
      ),
      (p, reply) => p.connection(reply),
    );
  },
  async configurationSummary(provider: string, config: SourceConfig) {
    return parseLazy(
      structured(invoke("source_configuration_summary", { provider, config })),
      (p, reply) => p.configurationSummary(reply),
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
    return parseLazy(
      invoke("project_source_candidates", { projectId }),
      (p, reply) => p.projectSourceCandidates(reply),
    );
  },
  async previewConnectSource(source: string, projectId: string) {
    return parseLazy(
      invoke("preview_connect_source", { source, projectId }),
      (p, reply) => p.connectSourcePreview(reply),
    );
  },
  async connectSourceMatchCount(
    source: string,
    projectId: string,
    expectedFingerprint: string,
  ) {
    return parseLazy(
      invoke("connect_source_match_count", {
        source,
        projectId,
        expectedFingerprint,
      }),
      (p, reply) => p.connectSourceMatchCount(reply),
    );
  },
  async connectSource(
    source: string,
    projectId: string,
    expectedFingerprint: string,
  ) {
    return parseLazy(
      invoke("connect_source", {
        source,
        projectId,
        expectedFingerprint,
      }),
      (p, reply) => p.connectSourceOutcome(reply),
    );
  },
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
  async save(provider: string, config: SourceConfig, connection?: string) {
    return parseLazy(
      structured(
        invoke("save_source", {
          provider,
          config,
          ...(connection && { connection }),
        }),
      ),
      (p, reply) => p.saveOutcome(reply),
    );
  },
  async add(
    provider: string,
    connection: string,
    name: string,
    config: SourceConfig,
  ) {
    return parseLazy(
      structured(
        invoke("add_source_connection", {
          provider,
          connection,
          name,
          config,
        }),
      ),
      (p, reply) => p.saveOutcome(reply),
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
    return parseLazy(
      structured(invoke("source_extension_prepare", { path })),
      (p, reply) => p.extensionConsent(reply),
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

export const sourcesClient: typeof bootSourcesClient &
  typeof sourcesLazyClient = bootSourcesClient;
