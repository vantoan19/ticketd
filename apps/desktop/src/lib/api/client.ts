import { ticketPlaceSchema } from "./workflow-contract";
import { ticketTypeRefSchema } from "./ticket-type-ref";
import { projectStatusRefSchema } from "./project-status-ref";
import { latestUpdateSchema } from "./progress";
import { stepStateSchema } from "./steps";
import { lazySchema } from "@/lib/api/lazy-schema";
import { invoke, structured } from "@/lib/api/bridge-failure";
import { publicationAttemptSchema } from "@/lib/api/publication";
import { ticketStatuses, type TicketStatus } from "@/lib/statuses";
import { colorSchema } from "./ticket-tag-groups";
import type { TicketFieldFilter } from "./bindings/TicketFieldFilter";
import type { TicketSort } from "./bindings/TicketSort";
import { g, type Infer } from "@/lib/wire-guard";
import type {
  Evidence,
  EvidenceInput,
  LinkedPullRequest,
} from "./client-evidence-schemas";
import type {
  ActivityFeedEntry,
  AuthoredActivity,
  ContextGraph,
  ConversationEntry,
  DependencyDecision,
  DependencyEdge,
  DependencyGraph,
  DuplicatePreview,
  RelatedTicket,
  Relationships,
  ReviewDelivery,
  WaitingOutcome,
  WorkspaceGraph,
  WorkspaceGraphRequest,
  clientLazy,
} from "./client-lazy";

export type { PublicationAttempt } from "@/lib/api/publication";
export type {
  ActivityFeedEntry,
  AuthoredActivity,
  ContextGraph,
  ConversationEntry,
  DependencyDecision,
  DependencyEdge,
  DependencyGraph,
  DuplicatePreview,
  Evidence,
  EvidenceInput,
  LinkedPullRequest,
  RelatedTicket,
  Relationships,
  ReviewDelivery,
  WaitingOutcome,
  WorkspaceGraph,
  WorkspaceGraphRequest,
};

export const statusSchema = lazySchema(() => g.enum(ticketStatuses));
export const stateCategorySchema = lazySchema(() =>
  g.enum(["open", "completed", "not_planned", "duplicate", "unknown"]),
);
const externalStateSchema = lazySchema(() =>
  g.object({ category: stateCategorySchema, name: g.string().nullish() }),
);
const duplicateTargetSchema = lazySchema(() =>
  g.discriminatedUnion("kind", [
    g.object({ kind: g.literal("unknown") }),
    g.object({
      kind: g.literal("external"),
      identity: g.object({ provider: g.string(), id: g.string() }),
      locator: g.string(),
      display: g.string(),
      /** The local ticket the reference resolves to once the canonical issue was imported. */
      ticket: g.string().nullish(),
      /** The reference is shown but not followed because it would loop back to this ticket. */
      problem: g.enum(["cycle"]).nullish(),
      /** Where the canonical issue can be opened at its source. */
      url: g.string().nullish(),
      /** The source no longer supplied it: the last target it named, not a confirmed one. */
      last_known: g.boolean().nullish(),
    }),
  ]),
);
export type DuplicateTarget = Infer<typeof duplicateTargetSchema>;
/** The external issue a ticket is or was, with who owns it now and how fresh it is. */
const externalSourceSchema = lazySchema(() =>
  g.object({
    provider: g.string(),
    /** What people call the provider, such as "GitHub". */
    provider_name: g.string(),
    provider_icon_svg: g.string().nullish(),
    /** Where the issue lives, such as "owner/repo". */
    place: g.string(),
    place_label: g.string().optional(),
    duplicate_number: g.string().optional(),
    /** The provider's short number for the issue, such as "#98". */
    number: g.string(),
    id: g.string(),
    locator: g.string(),
    display: g.string(),
    url: g.string(),
    origin: g.enum(["imported", "published"]),
    discovery_matches: g.boolean().nullish(),
    ownership_changed_at: g.string().nullish(),
    /** Who may change the ticket's content now. Retained identity alone is not ownership. */
    ownership: g.enum(["external", "local"]),
    state: externalStateSchema,
    /** The source's latest closure time, only when the core can confirm it. */
    closed_at: g.string().nullish(),
    /** Who opened the issue at the source; unknown until a refresh reads it. */
    author: g.string().nullish(),
    /** When the issue was opened at the source; unknown until a refresh reads it. */
    created_at: g.string().nullish(),
    /** The source reported a state category ticketd cannot map to a status. */
    closure_unrecognized: g.boolean(),
    last_refreshed_at: g.string().nullable(),
    last_attempt_at: g.string().nullable(),
    last_error: g.object({ code: g.string(), message: g.string() }).nullable(),
    /** The latest read of the issue's comments failed; the ticket itself is fine. */
    conversation_error: g
      .object({ code: g.string(), message: g.string() })
      .nullish(),
    /**
     * Set while the source cannot be read: the latest refresh failed with an
     * unreachable, unauthorized, forbidden, missing or unusable answer. Saved content
     * and local work are untouched; a rate limit is delayed, not unavailable.
     */
    unavailable: g
      .object({ code: g.string(), message: g.string(), since: g.string() })
      .nullish(),
    content_locked: g.boolean(),
    status_locked: g.boolean(),
    /** The statuses that may be chosen for this ticket now, decided by the core. */
    status_choices: g.array(statusSchema),
    duplicate_target: duplicateTargetSchema.nullable(),
  }),
);
export type ExternalSource = Infer<typeof externalSourceSchema>;
export const assignedAgentSchema = lazySchema(() =>
  g.object({
    id: g.string(),
    name: g.string(),
    handle: g.string(),
    avatar: g.string(),
    available: g.boolean(),
  }),
);
export type AssignedAgent = Infer<typeof assignedAgentSchema>;
const fieldTypeSchema = lazySchema(() =>
  g.enum([
    "text",
    "number",
    "date",
    "link",
    "checkbox",
    "single",
    "multiple",
    "agent",
  ]),
);
export type FieldType = Infer<typeof fieldTypeSchema>;
const fieldOptionSchema = lazySchema(() =>
  g.object({ id: g.string(), name: g.string(), color: colorSchema }),
);
export type FieldOption = Infer<typeof fieldOptionSchema>;
/** One field's value on a ticket; a choice carries its options. */
const fieldValueSchema = lazySchema(() =>
  g.object({
    id: g.string(),
    name: g.string(),
    type: fieldTypeSchema,
    value: g.union([
      g.string(),
      g.number(),
      g.boolean(),
      fieldOptionSchema,
      g.array(fieldOptionSchema),
    ]),
  }),
);
export type FieldValue = Infer<typeof fieldValueSchema>;
/** What a save writes to a field, by its ID; null empties it. */
export type FieldInput = string | number | boolean | string[] | null;
export const ticketSchema = lazySchema(() =>
  g.object({
    assigned_agent: assignedAgentSchema.optional(),
    ticket_type: ticketTypeRefSchema.optional(),
    place: ticketPlaceSchema.nullish(),
    /** What goes on at the step, sent with the one ticket a page opens. */
    step_state: stepStateSchema.optional(),
    type_instructions: g.string().optional(),
    fields: g.array(fieldValueSchema).optional(),
    id: g.string(),
    /** Core's device-local insertion order; absent in older saved outcomes. */
    local_number: g.number().int().positive().nullish(),
    trashed: g.boolean(),
    reference: g.string(),
    title: g.string(),
    status: g.string(),
    project_status: projectStatusRefSchema.optional(),
    status_history_number: g.number().int().positive().optional(),
    body: g.string(),
    updated_at: g.string().nullish(),
    progress_summary: latestUpdateSchema.nullable().optional(),
    latest_update: g
      .object({
        activity_id: g.string(),
        reported_at: g.string(),
        editing_agent: g.string().nullable(),
      })
      .nullish(),
    tags: g.array(g.string()),
    project_id: g.string().nullable(),
    plan_id: g.string().nullable(),
    availability: g.string().nullable(),
    /** This duplicate's canonical ticket became a Duplicate itself; the ticket that is now the original. */
    duplicate_redirect: g.string().nullish(),
    parent: g
      .object({
        reference: g.string(),
        title: g.string(),
        trashed: g.boolean(),
      })
      .nullable(),
    children: g.array(
      g.object({
        reference: g.string(),
        title: g.string(),
        trashed: g.boolean(),
      }),
    ),
    duplicate_of: g.string().nullable().optional(),
    duplicates: g.array(g.string()).optional(),
    source: externalSourceSchema.nullish(),
    /** The publication attempt that is running or whose outcome is unknown. */
    publication: publicationAttemptSchema.nullish(),
    prerequisites: g.array(
      g.object({
        reference: g.string(),
        title: g.string(),
        status: g.string(),
        project_status: projectStatusRefSchema.optional(),
        trashed: g.boolean(),
        /** Still has to be Done before the ticket that depends on it is Ready. */
        unresolved: g.boolean(),
      }),
    ),
  }),
);
const projectStatusSchema = lazySchema(() =>
  g.object({
    id: g.string(),
    name: g.string(),
    kind: statusSchema,
    color: colorSchema,
    default: g.boolean(),
  }),
);
export type ProjectStatusColumn = Infer<typeof projectStatusSchema>;
const boardStatusLayoutSchema = lazySchema(() =>
  g.object({
    scope: g.enum(["workspace", "project", "workflow", "kinds"]),
    columns: g.array(projectStatusSchema),
    filter_statuses: g.array(projectStatusSchema).optional(),
    waiting: projectStatusSchema.optional(),
  }),
);
export type BoardStatusLayout = Infer<typeof boardStatusLayoutSchema>;
/** One of a Project's fields, without the values tickets hold. */
export const projectFieldSchema = lazySchema(() =>
  g.object({
    id: g.string(),
    name: g.string(),
    type: fieldTypeSchema,
    on_cards: g.boolean(),
    workspace: g.boolean().optional(),
    position: g.number().int().optional(),
    /** The ticket types it shows on; empty means all. */
    types: g.array(g.string()),
    options: g.array(fieldOptionSchema),
  }),
);
export type ProjectField = Infer<typeof projectFieldSchema>;
const projectStatusSourceSchema = lazySchema(() =>
  g.enum(["workspace", "private", "built_in"]),
);
const projectFieldOverrideSchema = lazySchema(() =>
  g.object({
    id: g.string(),
    position: g.number().int().nullish(),
    on_cards: g.boolean().nullish(),
    types: g.array(g.string()).nullish(),
    excluded: g.boolean(),
  }),
);
export type ProjectFieldOverride = Infer<typeof projectFieldOverrideSchema>;
export const projectSchema = lazySchema(() =>
  g.object({
    id: g.string(),
    name: g.string(),
    path: g.string(),
    paths: g.array(g.string()),
    remote: g.string().nullish(),
    archived: g.boolean().optional(),
    status_source: projectStatusSourceSchema.optional(),
    /** Private status names kept for saved references after a source change. */
    retained_status_names: g.record(g.string(), g.string()).optional(),
    /** Its private statuses in order. Workspace statuses are read once. */
    statuses: g.array(projectStatusSchema).optional(),
    /** Its fields in order; absent while it has none. */
    fields: g.array(projectFieldSchema).optional(),
    field_overrides: g.array(projectFieldOverrideSchema).optional(),
  }),
);
export type Project = Infer<typeof projectSchema>;
const projectArchiveOutcomeSchema = lazySchema(() =>
  g.object({ project: projectSchema, change: g.string().nullable() }),
);
const projectRemoteDetectionSchema = lazySchema(() =>
  g.object({
    suggested: g.string().nullable(),
    candidates: g.array(g.object({ name: g.string(), remote: g.string() })),
  }),
);
export type ProjectRemoteDetection = Infer<typeof projectRemoteDetectionSchema>;
export type Ticket = Infer<typeof ticketSchema>;
const ticketMetadataSchema = lazySchema(() =>
  ticketSchema
    .pick({
      id: true,
      reference: true,
      title: true,
      status: true,
      project_status: true,
      trashed: true,
      project_id: true,
      plan_id: true,
      availability: true,
    })
    .extend({
      status: statusSchema,
      availability: g.enum(["Ready", "Blocked"]).nullable(),
    }),
);
/** A ticket as a list or board row shows it; the detail pane reads the whole Ticket. */
const ticketRowSchema = lazySchema(() =>
  ticketMetadataSchema.extend({
    assigned_agent: ticketSchema.shape.assigned_agent,
    ticket_type: ticketSchema.shape.ticket_type,
    place: ticketSchema.shape.place,
    fields: ticketSchema.shape.fields,
    /** What a list sorted by a field ends this row with. */
    sort_value: g.string().optional(),
    updated_at: ticketSchema.shape.updated_at,
    tags: ticketSchema.shape.tags,
    local_number: g.number().int().positive(),
    latest_update: latestUpdateSchema.nullable(),
    first_unresolved: ticketSchema.shape.prerequisites.element.nullable(),
    publication_pending: g.boolean(),
    cover_image: g
      .object({
        id: g.string(),
        display_name: g.string(),
        original_filename: g.string(),
        locator: g.string(),
        image_count: g.number().int().positive(),
      })
      .nullable()
      .optional(),
    /** Current ownership and the source fields used by a row. */
    source: g
      .object({
        provider: g.string(),
        provider_name: g.string(),
        place: g.string(),
        number: g.string(),
        display: g.string(),
        ownership: g.enum(["external", "local"]),
        place_label: g.string(),
        provider_icon_svg: g.string().nullable().optional(),
        unavailable: g.boolean(),
        status_choices: g.array(statusSchema),
        duplicate_target: duplicateTargetSchema.nullable(),
      })
      .nullable(),
    parent: ticketSchema.shape.parent,
    duplicate_of: g.string().nullable(),
    prerequisites: g.object({
      total: g.number().int().nonnegative(),
      unresolved: g.number().int().nonnegative(),
    }),
  }),
);
export type TicketMetadata = Infer<typeof ticketMetadataSchema>;
export type TicketRow = Infer<typeof ticketRowSchema>;
/** A displayed row may also come from a saved full Ticket, such as in Trash. */
export type BrowseTicket = TicketRow | Ticket;
export type TicketTagGroupFilter = {
  group_id: string;
  tag_ids: string[];
  include_empty: boolean;
};
export type TicketTypeFilter = {
  ids: string[];
  include_empty: boolean;
};
export type FindFilter = {
  query: string;
  project: string | null;
  unlinked: boolean;
  /** Only tickets that use the Workspace's statuses, including unlinked tickets. */
  workspace_status_scope?: boolean;
  /** In a Board with named columns, only tickets in the fallback kind column. */
  board_unmapped_status?: boolean;
  board_kind?: TicketStatus;
  plan: string | null;
  status: string | null;
  /** Project statuses by ID; a ticket passes with `status` or one of these. */
  project_statuses?: string[];
  tags: string[];
  tag_ids?: string[];
  tag_groups?: TicketTagGroupFilter[];
  ticket_types?: TicketTypeFilter;
  availability: string | null;
  family: string | null;
  /** Only tickets a provider owns, or only local ones; null for all. */
  source?: "Local" | { Provider: string } | null;
  /** What fields and the assigned Agent must hold. */
  fields?: TicketFieldFilter[];
  /** The order within `order`; unset is newest first. */
  sort?: TicketSort;
  /** "Workflow" pages through In progress, In review, Todo, Done, Canceled, Duplicate. */
  order?: "Newest" | "Workflow" | "Type";
  limit: number;
  offset: number;
};
const kindCountsSchema = lazySchema(() =>
  g.object({
    todo: g.number().int().nonnegative(),
    in_progress: g.number().int().nonnegative(),
    in_review: g.number().int().nonnegative(),
    done: g.number().int().nonnegative(),
    canceled: g.number().int().nonnegative(),
    duplicate: g.number().int().nonnegative(),
  }),
);
export const statusCountsSchema = lazySchema(() =>
  g.object({
    /** The column each pending card was counted in: its status on kind columns. */
    counted: g.record(g.string(), g.string().nullable()).optional(),
    /** The Project status each `counted` ticket shows, on a Board of them. */
    counted_statuses: g.record(g.string(), g.string()).optional(),
    /** How many tickets are in each exact named column. */
    project_statuses: g.record(g.string(), g.number()).optional(),
    unmapped_statuses: kindCountsSchema.optional(),
    layout: boardStatusLayoutSchema.optional(),
    ticket_types: g
      .array(
        g.object({
          ticket_type: ticketTypeRefSchema.nullable(),
          count: g.number().int().nonnegative(),
        }),
      )
      .optional(),
    ...kindCountsSchema.shape,
    /** Every ticket of the result, summed by the core. */
    total: g.number().int().nonnegative(),
  }),
);
/** A source comment or timeline event, read-only. Authors are the source's own, never editing agents. */
const sourceCountsSchema = lazySchema(() =>
  g.object({
    all: g.number().int().nonnegative(),
    local: g.number().int().nonnegative(),
    providers: g.record(g.string(), g.number().int().nonnegative()),
  }),
);
/** How many tickets each source filter shows, with the other filters applied. */
export type SourceCounts = Infer<typeof sourceCountsSchema>;
/** Tickets of a whole filtered result, by status. */
export type StatusCounts = Infer<typeof statusCountsSchema>;
export type BulkChange = {
  project_id?: string | null;
  plan_id?: string | null;
  add_tags?: string[];
  remove_tags?: string[];
  set_tag_group?: { group_id: string; tag_id: string | null };
};
/** The first update an agent wrote: Set up ticketd's "An agent has picked up a ticket". */
const agentUpdateSchema = lazySchema(() =>
  g.object({
    reference: g.string(),
    editing_agent: g.string(),
    reported_at: g.string(),
  }),
);
export type AgentUpdate = Infer<typeof agentUpdateSchema>;

let resolvedLazy: typeof import("./client-lazy") | null = null;
let loadingLazy: Promise<typeof import("./client-lazy")> | null = null;
function loadLazy() {
  if (resolvedLazy) return Promise.resolve(resolvedLazy);
  return (loadingLazy ??= import("./client-lazy")
    .then((mod) => {
      resolvedLazy = mod;
      return mod;
    })
    .catch((err: unknown) => {
      loadingLazy = null;
      throw err;
    }));
}

export function preloadClientLazy(): Promise<void> {
  return loadLazy().then(() => {});
}

async function parseLazy<T>(
  raw: Promise<unknown>,
  parse: (
    parsers: (typeof import("./client-lazy"))["clientLazyParsers"],
    reply: unknown,
  ) => T,
): Promise<T> {
  const loading = resolvedLazy ? null : loadLazy();
  loading?.catch(() => {});
  const reply = await raw;
  const mod = resolvedLazy ?? (await loading!);
  return parse(mod.clientLazyParsers, reply);
}

const bootClient = {
  /** The oldest Activity with an author name (an agent's), or null while no agent has written one. */
  async firstAgentUpdate() {
    return agentUpdateSchema
      .nullable()
      .parse(await invoke("first_agent_update"));
  },
  async bulkChange(
    references: string[],
    change: BulkChange,
    requestId: string,
  ) {
    return g
      .array(ticketSchema)
      .parse(
        await structured(
          invoke("bulk_change", { references, change, requestId }),
        ),
      );
  },
  async bulkStatus(
    references: string[],
    status: string,
    requestId: string,
    /** A status of the tickets' shared Project, and what each one showed. */
    own?: { projectStatus?: string; expected?: Record<string, string> },
  ) {
    return g
      .array(ticketSchema)
      .parse(
        await structured(
          invoke("bulk_status", { references, status, requestId, ...own }),
        ),
      );
  },
  async listPlans(limit?: number, offset = 0) {
    return g
      .array(
        g.object({
          id: g.string(),
          name: g.string(),
          archived: g.boolean(),
          purpose: g.string().default(""),
        }),
      )
      .parse(
        await (limit === undefined
          ? invoke("list_plans")
          : invoke("list_plans", { limit, offset })),
      );
  },
  async heldAgentFilterChoices(ids: string[]) {
    return g
      .array(assignedAgentSchema)
      .parse(await invoke("held_agent_filter_choices", { ids }));
  },

  async boardStatusLayout(filter: FindFilter) {
    return boardStatusLayoutSchema.parse(
      await invoke("board_status_layout", { filter }),
    );
  },
  async workspaceStatusColumns() {
    return g
      .array(projectStatusSchema)
      .parse(await invoke("workspace_status_columns"));
  },
  async listProjects() {
    return g.array(projectSchema).parse(await invoke("list_projects"));
  },
  async setProjectArchived(
    id: string,
    archived: boolean,
    expectedChange?: string,
  ) {
    return projectArchiveOutcomeSchema.parse(
      await invoke("set_project_archived", { id, archived, expectedChange }),
    );
  },
  async detectProjectRemote(path: string) {
    return projectRemoteDetectionSchema.parse(
      await invoke("detect_project_remote", { path }),
    );
  },
  async showTicket(reference: string) {
    return ticketSchema.parse(await invoke("show_ticket", { reference }));
  },
  /** A page of list or board rows: what `findTickets` finds, without bodies. */
  async findTicketRows(filter: FindFilter) {
    return g
      .array(ticketRowSchema)
      .parse(await invoke("find_ticket_rows", { filter }));
  },
  async findTicketRowPage(filter: FindFilter) {
    return g
      .object({
        rows: g.array(ticketRowSchema),
        next_offset: g.number().int().nonnegative().nullable(),
      })
      .parse(
        await invoke("find_ticket_rows", { filter, withContinuation: true }),
      );
  },
  async findTicketMetadata(filter: FindFilter, ids?: string[]) {
    return g
      .object({ items: g.array(ticketMetadataSchema), omitted: g.boolean() })
      .parse(
        await invoke("find_tickets_with_updates", {
          filter,
          projection: "metadata",
          ...(ids && { ids }),
        }),
      );
  },
  /**
   * The metadata of the tickets these references name, out of the Trash and
   * whatever a list's search and filters say: at most 100 a read. A reference
   * that names no such ticket is left out.
   */
  async findTicketMetadataByReference(references: string[]) {
    const filter: FindFilter = {
      query: "",
      project: null,
      unlinked: false,
      plan: null,
      status: null,
      tags: [],
      availability: null,
      family: null,
      limit: 100,
      offset: 0,
    };
    const page = g.object({ items: g.array(ticketMetadataSchema) }).parse(
      await invoke("find_tickets_with_updates", {
        filter,
        projection: "metadata",
        references,
      }),
    );
    return page.items;
  },
  /** Counts the whole filtered result by status, ignoring its paging. */
  async countTickets(filter: FindFilter, moving?: string[]) {
    return statusCountsSchema.parse(
      await invoke("count_tickets", {
        filter,
        ...(moving?.length && { moving }),
      }),
    );
  },
  /** Counts the tickets each source filter (All, a provider, Local) would show. */
  async countBySource(filter: FindFilter) {
    return sourceCountsSchema.parse(
      await invoke("count_by_source", { filter }),
    );
  },
  async listTrash() {
    return g.array(ticketSchema).parse(await invoke("list_trash"));
  },
  async setTrashed(reference: string, trashed: boolean) {
    return ticketSchema.parse(
      await invoke("set_trashed", { reference, trashed }),
    );
  },
  async createTicket(
    title: string,
    body: string,
    status: string,
    projectId: string | null,
    planId: string | null,
    tags: string[],
    follow: boolean,
    requestId?: string,
    blockers: string[] = [],
    projectStatus?: string,
    ticketType?: string | null,
    fields?: Record<string, FieldInput>,
  ) {
    return ticketSchema.parse(
      await invoke("create_ticket", {
        title,
        body,
        status,
        projectId,
        planId,
        tags,
        follow,
        ...(blockers.length > 0 && { blockers }),
        ...(requestId && { requestId }),
        ...(projectStatus && { projectStatus }),
        ...(ticketType !== undefined && { ticketType }),
        ...(fields && { fields }),
      }),
    );
  },
  async changeTicket(
    reference: string,
    patch: {
      title?: string;
      body?: string;
      /** The title/body last loaded or saved; the core rejects a stale change. */
      expected_title?: string;
      expected_body?: string;
      /** The status a decision applies to, checked in the same write. */
      expected_status?: string;
      /** The status change this decision applies to. Zero expects no history. */
      expected_status_history_number?: number;
      project_id?: string | null;
      status?: string;
      /** A status of the ticket's Project, by ID. */
      project_status?: string;
      expected_project_status?: string;
      /** A saved Agent's ID; null clears it. */
      assigned_agent?: string | null;
      expected_assigned_agent?: string | null;
      /** The Workspace ticket type ID or name; null clears it. */
      ticket_type?: string | null;
      /** Field values by field ID, and what each was when the person began. */
      fields?: Record<string, FieldInput>;
      expected_fields?: Record<string, FieldInput>;
    },
    requestId?: string,
  ) {
    return ticketSchema.parse(
      await invoke("change_ticket", {
        reference,
        patch,
        ...(requestId !== undefined && { requestId }),
      }),
    );
  },
  async workspaceGraph(request: WorkspaceGraphRequest) {
    return parseLazy(invoke("workspace_graph", { request }), (p, r) =>
      p.workspaceGraph(r),
    );
  },
  async contextGraphExpanded(
    reference: string,
    includeDetails: boolean,
    expandedIds: string[],
    pages: { anchor: string; group: number; offset: number }[],
  ) {
    return parseLazy(
      invoke("context_graph_expanded", {
        reference,
        includeDetails,
        expandedIds,
        pages,
      }),
      (p, r) => p.contextGraph(r),
    );
  },
  async contextGraph(reference: string, includeDetails: boolean) {
    return parseLazy(
      invoke("context_graph", { reference, includeDetails }),
      (p, r) => p.contextGraph(r),
    );
  },
  async movePlanTickets(
    references: string[],
    fromPlanId: string | null,
    toPlanId: string | null,
    skipConflicts: boolean,
    requestId: string,
  ) {
    return g
      .object({ tickets: g.array(ticketSchema), skipped: g.array(g.string()) })
      .parse(
        await structured(
          invoke("move_plan_tickets", {
            references,
            fromPlanId,
            toPlanId,
            skipConflicts,
            requestId,
          }),
        ),
      );
  },
  async contextualRelationships(
    reference: string,
    offset = 0,
  ): Promise<Relationships> {
    return parseLazy(
      invoke("contextual_relationships", { reference, offset }),
      (p, r) => p.contextualRelationships(r),
    );
  },
  async changeContextualRelationship(
    source: string,
    target: string,
    kind: "related" | "discovered",
    add: boolean,
    requestId: string,
  ) {
    return ticketSchema.parse(
      await invoke("change_contextual_relationship", {
        source,
        target,
        kind,
        add,
        requestId,
      }),
    );
  },
  async previewDuplicate(source: string, canonical: string, separate = false) {
    return parseLazy(
      invoke("preview_duplicate_dependencies", {
        source,
        canonical,
        separate,
      }),
      (p, r) => p.duplicatePreview(r),
    );
  },
  async evaluateDuplicate(
    source: string,
    canonical: string,
    separate: boolean,
    decisions: DependencyDecision[],
  ) {
    return parseLazy(
      structured(
        invoke("evaluate_dependency_review", {
          source,
          canonical,
          separate,
          decisions,
        }),
      ),
      (p, r) => p.waitingOutcomes(r),
    );
  },
  async markDuplicateReviewed(
    source: string,
    canonical: string,
    expectedCanonical: string,
    decisions: DependencyDecision[],
    requestId: string,
  ) {
    return ticketSchema.parse(
      await structured(
        invoke("mark_duplicate_reviewed", {
          source,
          canonical,
          expectedCanonical,
          decisions,
          requestId,
        }),
      ),
    );
  },
  async editDependenciesReviewed(
    source: string,
    canonical: string,
    expectedCanonical: string,
    decisions: DependencyDecision[],
    requestId: string,
  ) {
    return ticketSchema.parse(
      await structured(
        invoke("edit_dependencies_reviewed", {
          source,
          canonical,
          expectedCanonical,
          decisions,
          requestId,
        }),
      ),
    );
  },
  async takeOwnership(reference: string, requestId: string) {
    return ticketSchema.parse(
      await invoke("take_ownership", { reference, requestId }),
    );
  },
  async removeDuplicate(source: string, requestId: string) {
    return ticketSchema.parse(
      await invoke("remove_duplicate", { source, requestId }),
    );
  },
  async changeDependency(
    command: "add_dependency" | "remove_dependency",
    blocker: string,
    dependent: string,
  ) {
    await invoke(command, { blocker, dependent });
  },
  async searchTags(query: string) {
    return g.array(g.string()).parse(await invoke("search_tags", { query }));
  },
  async changeTag(
    command: "add_tag" | "remove_tag",
    reference: string,
    tag: string,
  ) {
    return ticketSchema.parse(await invoke(command, { reference, tag }));
  },
  async setTicketTagGroupValue(
    reference: string,
    groupId: string,
    expectedTagId: string | null,
    nextTagId: string | null,
  ) {
    return ticketSchema.parse(
      await invoke("set_ticket_tag_group_value", {
        reference,
        groupId,
        expectedTagId,
        nextTagId,
      }),
    );
  },
  async setPlan(reference: string, plan: string | null) {
    return ticketSchema.parse(await invoke("set_plan", { reference, plan }));
  },
  async setParent(reference: string, parent: string | null) {
    await invoke("set_parent", { reference, parent });
  },
  async detachChild(child: string, parent: string) {
    await invoke("detach_child", { child, parent });
  },
  async restoreWorkspace(path: string) {
    return g
      .object({
        safety_path: g.string().nullish(),
        warning: g.string().nullish(),
      })
      .parse(await invoke("restore_workspace", { path }));
  },
  async exportWorkspace(path: string) {
    await invoke("export_workspace", { path });
  },
  async dependencyGraph(reference: string) {
    return parseLazy(invoke("dependency_graph", { reference }), (p, r) =>
      p.dependencyGraph(r),
    );
  },
  async setProjectFieldOnCards(
    projectId: string,
    fieldId: string,
    onCards: boolean,
  ) {
    await invoke("set_project_field_on_cards", { projectId, fieldId, onCards });
  },
  async linkSourceRepositoryProject(
    connection: string,
    repository: string,
    projectId: string,
  ) {
    return projectSchema.parse(
      await invoke("link_source_repository_project", {
        connection,
        repository,
        projectId,
      }),
    );
  },
  async createSourceRepositoryProject(
    connection: string,
    repository: string,
    name: string,
    path: string,
  ) {
    return projectSchema.parse(
      await invoke("create_source_repository_project", {
        connection,
        repository,
        name,
        path,
      }),
    );
  },
  async createProject(name: string, path: string, remote?: string) {
    return projectSchema.parse(
      await invoke("create_project", { name, path, ...(remote && { remote }) }),
    );
  },
  async editProject(
    id: string,
    name: string,
    path: string,
    remote?: string | null,
  ) {
    return projectSchema.parse(
      await invoke("edit_project", {
        id,
        name,
        path,
        ...(remote === null ? { clearRemote: true } : remote && { remote }),
      }),
    );
  },
  async evidence(reference: string, offset: number) {
    return parseLazy(invoke("list_evidence", { reference, offset }), (p, r) =>
      p.evidenceList(r),
    );
  },
  async evidencePage(reference: string, offset: number) {
    return parseLazy(
      invoke("ticket_evidence_page", { reference, offset }),
      (p, r) => p.evidencePage(r),
    );
  },
  async addEvidence(
    reference: string,
    input: EvidenceInput,
    requestId: string,
  ) {
    return parseLazy(
      invoke("add_evidence", { reference, input, requestId }),
      (p, r) => p.evidence(r),
    );
  },
  async editEvidence(
    reference: string,
    id: string,
    input: EvidenceInput,
    requestId: string,
  ) {
    return parseLazy(
      invoke("edit_evidence", { reference, id, input, requestId }),
      (p, r) => p.evidence(r),
    );
  },
  async deleteEvidence(reference: string, id: string, requestId: string) {
    await invoke("delete_evidence", { reference, id, requestId });
  },
  async undoEvidenceRemoval(deletionRequestId: string) {
    await invoke("undo_evidence_removal", { deletionRequestId });
  },
  async backlinks(reference: string, offset: number) {
    return parseLazy(
      invoke("ticket_backlinks", { reference, limit: 3, offset }),
      (p, r) => p.backlinks(r),
    );
  },
  async mentionPassages(
    reference: string,
    sourceReference: string,
    offset: number,
  ) {
    return parseLazy(
      invoke("ticket_mention_passages", {
        reference,
        sourceReference,
        limit: 3,
        offset,
      }),
      (p, r) => p.mentionPassages(r),
    );
  },
  async documentMentions(reference: string, offset: number) {
    return parseLazy(
      invoke("ticket_document_mentions", {
        reference,
        limit: 3,
        offset,
      }),
      (p, r) => p.documentMentions(r),
    );
  },
  async activityFeed(reference: string, offset: number, updatesOnly = false) {
    return parseLazy(
      invoke("activity_feed", {
        reference,
        limit: 50,
        offset,
        ...(updatesOnly && { updatesOnly }),
      }),
      (p, r) => p.activityFeed(r),
    );
  },
  async activityUpdateCount(reference: string) {
    return g
      .number()
      .int()
      .nonnegative()
      .parse(await invoke("activity_update_count", { reference }));
  },
  async activity(reference: string, id: string) {
    return parseLazy(invoke("get_activity", { reference, id }), (p, r) =>
      p.nullableActivity(r),
    );
  },
  async addActivity(reference: string, brief: string) {
    return parseLazy(invoke("add_activity", { reference, brief }), (p, r) =>
      p.activity(r),
    );
  },
  async addActivityWithDetails(
    reference: string,
    brief: string,
    details: string | null,
    existingDocumentId: string | null,
    requestId: string,
  ) {
    return parseLazy(
      invoke("add_activity_with_details", {
        reference,
        brief,
        details,
        existingDocumentId,
        requestId,
      }),
      (p, r) => p.activity(r),
    );
  },
  async editActivity(reference: string, id: string, brief: string) {
    return parseLazy(
      invoke("edit_activity", { reference, id, patch: { brief } }),
      (p, r) => p.activity(r),
    );
  },
  async deleteActivity(reference: string, id: string) {
    await invoke("delete_activity", { reference, id });
  },
  async projectAgents(projectId: string | null) {
    return g
      .array(g.string())
      .parse(await invoke("project_agents", { projectId }));
  },
  async assignAgentToStart(
    reference: string,
    agentId: string,
    expected: string | null,
  ) {
    return ticketSchema.parse(
      await invoke("chat_assign_to_start", { reference, agentId, expected }),
    );
  },
  async findTickets(filter: FindFilter) {
    const page = g
      .array(
        g.object({
          ticket: ticketSchema,
          latest_update: latestUpdateSchema.nullable(),
        }),
      )
      .parse(await invoke("find_tickets_with_updates", { filter }));
    return page.map(({ ticket, latest_update }) => ({
      ...ticket,
      progress_summary: latest_update,
    }));
  },
  async sourceConversation(reference: string) {
    return parseLazy(invoke("source_conversation", { reference }), (p, r) =>
      p.sourceConversation(r),
    );
  },
  async searchTickets(query: string, filter: string, offset: number) {
    return g.array(ticketSchema).parse(
      await invoke("search_tickets", {
        query,
        project: filter === "all" || filter === "unlinked" ? null : filter,
        unlinked: filter === "unlinked",
        limit: 50,
        offset,
      }),
    );
  },
  async registerCheckout(id: string, path: string) {
    return projectSchema.parse(await invoke("register_checkout", { id, path }));
  },
  async removeCheckout(id: string, path: string) {
    return projectSchema.parse(await invoke("remove_checkout", { id, path }));
  },
  async sendBackDestination(reference: string) {
    return g
      .string()
      .parse(await invoke("send_back_destination", { reference }));
  },

  async sendBack(
    reference: string,
    brief: string,
    requestId: string,
    expectedStatusHistoryNumber: number,
  ) {
    return parseLazy(
      invoke("send_back", {
        reference,
        brief,
        requestId,
        expectedStatusHistoryNumber,
      }),
      (p, r) => p.sendBack(r),
    );
  },
  async retryReviewHandoff(reference: string, sendRequestId: string) {
    return parseLazy(
      invoke("retry_review_handoff", { reference, sendRequestId }),
      (p, r) => p.reviewDelivery(r),
    );
  },
  async reviewHandoffStatus(reference: string, sendRequestId: string) {
    return parseLazy(
      invoke("review_handoff_status", { reference, sendRequestId }),
      (p, r) => p.reviewDelivery(r),
    );
  },
  async undoSendBack(
    reference: string,
    sendRequestId: string,
    requestId: string,
  ) {
    const response = await invoke("undo_send_back", {
      reference,
      sendRequestId,
      requestId,
    });
    const delivery = g
      .object({
        notified_chat_id: g.string().nullish(),
        delivery_unconfirmed: g.boolean().optional(),
      })
      .parse(response);
    return {
      ticket: ticketSchema.parse(response),
      notifiedChat: delivery.notified_chat_id,
      deliveryUnconfirmed: delivery.delivery_unconfirmed ?? false,
    };
  },
};

export const client: typeof bootClient & typeof clientLazy = bootClient;
