import { projectStatusRefSchema } from "./project-status-ref";
import { projectStatusSourceSchema } from "./project-status-source";
import { recordOriginSchema } from "@/lib/api/provenance";
import { githubPullRequestSchema } from "./github-pull-requests";
import { latestUpdateSchema } from "./progress";
import { lazySchema } from "@/lib/api/lazy-schema";
import { z } from "zod";
import { plainLabel } from "@/lib/plain-text";
import { invoke, structured } from "@/lib/api/bridge-failure";
import { publicationAttemptSchema } from "@/lib/api/publication";
import { ticketStatuses } from "@/lib/statuses";
import { colorSchema } from "./ticket-tag-groups";
import type { TicketFieldFilter } from "./bindings/TicketFieldFilter";
import type { TicketSort } from "./bindings/TicketSort";
import { creditedSubAgentSchema } from "@/lib/api/credit";
import { historyEntrySchema } from "@/lib/api/history";

export type { PublicationAttempt } from "@/lib/api/publication";

const statusSchema = lazySchema(() => z.enum(ticketStatuses));
const stateCategorySchema = lazySchema(() =>
  z.enum(["open", "completed", "not_planned", "duplicate", "unknown"]),
);
const externalStateSchema = lazySchema(() =>
  z.object({ category: stateCategorySchema, name: z.string().nullish() }),
);
const duplicateTargetSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({ kind: z.literal("unknown") }),
    z.object({
      kind: z.literal("external"),
      identity: z.object({ provider: z.string(), id: z.string() }),
      locator: z.string(),
      display: z.string(),
      /** The local ticket the reference resolves to once the canonical issue was imported. */
      ticket: z.string().nullish(),
      /** The reference is shown but not followed because it would loop back to this ticket. */
      problem: z.enum(["cycle"]).nullish(),
      /** Where the canonical issue can be opened at its source. */
      url: z.string().nullish(),
      /** The source no longer supplied it: the last target it named, not a confirmed one. */
      last_known: z.boolean().nullish(),
    }),
  ]),
);
export type DuplicateTarget = z.infer<typeof duplicateTargetSchema>;
/** The external issue a ticket is or was, with who owns it now and how fresh it is. */
const externalSourceSchema = lazySchema(() =>
  z.object({
    provider: z.string(),
    /** What people call the provider, such as "GitHub". */
    provider_name: z.string(),
    provider_icon_svg: z.string().nullish(),
    /** Where the issue lives, such as "owner/repo". */
    place: z.string(),
    place_label: z.string().optional(),
    duplicate_number: z.string().optional(),
    /** The provider's short number for the issue, such as "#98". */
    number: z.string(),
    id: z.string(),
    locator: z.string(),
    display: z.string(),
    url: z.string(),
    origin: z.enum(["imported", "published"]),
    discovery_matches: z.boolean().nullish(),
    ownership_changed_at: z.string().nullish(),
    /** Who may change the ticket's content now. Retained identity alone is not ownership. */
    ownership: z.enum(["external", "local"]),
    state: externalStateSchema,
    /** The source's latest closure time, only when the core can confirm it. */
    closed_at: z.string().nullish(),
    /** Who opened the issue at the source; unknown until a refresh reads it. */
    author: z.string().nullish(),
    /** When the issue was opened at the source; unknown until a refresh reads it. */
    created_at: z.string().nullish(),
    /** The source reported a state category ticketd cannot map to a status. */
    closure_unrecognized: z.boolean(),
    last_refreshed_at: z.string().nullable(),
    last_attempt_at: z.string().nullable(),
    last_error: z.object({ code: z.string(), message: z.string() }).nullable(),
    /** The latest read of the issue's comments failed; the ticket itself is fine. */
    conversation_error: z
      .object({ code: z.string(), message: z.string() })
      .nullish(),
    /**
     * Set while the source cannot be read: the latest refresh failed with an
     * unreachable, unauthorized, forbidden, missing or unusable answer. Saved content
     * and local work are untouched; a rate limit is delayed, not unavailable.
     */
    unavailable: z
      .object({ code: z.string(), message: z.string(), since: z.string() })
      .nullish(),
    content_locked: z.boolean(),
    status_locked: z.boolean(),
    /** The statuses that may be chosen for this ticket now, decided by the core. */
    status_choices: z.array(statusSchema),
    duplicate_target: duplicateTargetSchema.nullable(),
  }),
);
export type ExternalSource = z.infer<typeof externalSourceSchema>;
const assignedAgentSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    name: z.string(),
    handle: z.string(),
    avatar: z.string(),
    available: z.boolean(),
  }),
);
export type AssignedAgent = z.infer<typeof assignedAgentSchema>;
const fieldTypeSchema = lazySchema(() =>
  z.enum([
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
export type FieldType = z.infer<typeof fieldTypeSchema>;
const fieldOptionSchema = lazySchema(() =>
  z.object({ id: z.string(), name: z.string(), color: colorSchema }),
);
export type FieldOption = z.infer<typeof fieldOptionSchema>;
/** One field's value on a ticket; a choice carries its options. */
const fieldValueSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    name: z.string(),
    type: fieldTypeSchema,
    value: z.union([
      z.string(),
      z.number(),
      z.boolean(),
      fieldOptionSchema,
      z.array(fieldOptionSchema),
    ]),
  }),
);
export type FieldValue = z.infer<typeof fieldValueSchema>;
/** What a save writes to a field, by its ID; null empties it. */
export type FieldInput = string | number | boolean | string[] | null;
export const ticketSchema = lazySchema(() =>
  z.object({
    assigned_agent: assignedAgentSchema.optional(),
    fields: z.array(fieldValueSchema).optional(),
    id: z.string(),
    /** Core's device-local insertion order; absent in older saved outcomes. */
    local_number: z.number().int().positive().nullish(),
    trashed: z.boolean(),
    reference: z.string(),
    title: z.string(),
    status: z.string(),
    project_status: projectStatusRefSchema.optional(),
    status_history_number: z.number().int().positive().optional(),
    body: z.string(),
    updated_at: z.string().nullish(),
    progress_summary: latestUpdateSchema.nullable().optional(),
    latest_update: z
      .object({
        activity_id: z.string(),
        reported_at: z.string(),
        editing_agent: z.string().nullable(),
      })
      .nullish(),
    tags: z.array(z.string()),
    project_id: z.string().nullable(),
    plan_id: z.string().nullable(),
    availability: z.string().nullable(),
    /** This duplicate's canonical ticket became a Duplicate itself; the ticket that is now the original. */
    duplicate_redirect: z.string().nullish(),
    parent: z
      .object({
        reference: z.string(),
        title: z.string(),
        trashed: z.boolean(),
      })
      .nullable(),
    children: z.array(
      z.object({
        reference: z.string(),
        title: z.string(),
        trashed: z.boolean(),
      }),
    ),
    duplicate_of: z.string().nullable().optional(),
    duplicates: z.array(z.string()).optional(),
    source: externalSourceSchema.nullish(),
    /** The publication attempt that is running or whose outcome is unknown. */
    publication: publicationAttemptSchema.nullish(),
    prerequisites: z.array(
      z.object({
        reference: z.string(),
        title: z.string(),
        status: z.string(),
        project_status: projectStatusRefSchema.optional(),
        trashed: z.boolean(),
        /** Still has to be Done before the ticket that depends on it is Ready. */
        unresolved: z.boolean(),
      }),
    ),
  }),
);
const reviewDeliverySchema = lazySchema(() =>
  z.object({
    status: z
      .union([
        z.object({
          kind: z.literal("unavailable"),
          reason: z.enum([
            "no_credit",
            "archived",
            "trashed",
            "automation",
            "no_session",
            "review_changed",
          ]),
        }),
        z.object({
          kind: z.enum(["queued", "sending", "sent", "uncertain", "withdrawn"]),
          chat_id: z.string(),
        }),
      ])
      .nullable(),
    problem: z.string().nullable(),
    can_retry: z.boolean(),
  }),
);
export type ReviewDelivery = z.infer<typeof reviewDeliverySchema>;

const relatedSchema = lazySchema(() =>
  z.object({
    reference: z.string(),
    title: z.object({ text: z.string() }),
    status: z.string(),
    project_status: projectStatusRefSchema.optional(),
    trashed: z.boolean(),
    /** Whether this ticket still has to be Done for a dependency on it to clear. */
    unresolved: z.boolean(),
  }),
);
const relatedPageSchema = lazySchema(() =>
  z.object({
    items: z.array(relatedSchema),
    next_offset: z.number().nullable(),
  }),
);
const relationshipsSchema = lazySchema(() =>
  z.object({
    parent: relatedSchema.nullable(),
    children: relatedPageSchema,
    /** Subticket progress over all subtickets, not only the page read. */
    children_progress: z.object({ total: z.number(), done: z.number() }),
    prerequisites: relatedPageSchema,
    blocking: relatedPageSchema,
    related: relatedPageSchema,
    discovered_while: relatedPageSchema,
    discoveries: relatedPageSchema,
    duplicate_of: relatedSchema.nullable(),
    duplicates: relatedPageSchema,
  }),
);
export type Relationships = z.infer<typeof relationshipsSchema>;
export type RelatedTicket = z.infer<typeof relatedSchema>;

export const contextGraphSchema = lazySchema(() =>
  z.object({
    center: z.string(),
    nodes: z.array(
      z.object({
        id: z.string(),
        kind: z.enum(["ticket", "document", "plan"]),
        // A Document's label is its derived first line, which can hold Markdown.
        label: z.string().transform(plainLabel),
        state: z.string().nullable(),
        trashed: z.boolean(),
        activity_detail: z.boolean(),
        ticket_reference: z.string().nullable().optional(),
      }),
    ),
    edges: z.array(
      z.object({
        source: z.string(),
        target: z.string(),
        kind: z.enum([
          "blocks",
          "membership",
          "document",
          "spec",
          "mention",
          "attached",
          "activity",
          "support",
          "subticket",
          "related",
          "discovered",
        ]),
        explanation: z.string().nullable(),
      }),
    ),
    omitted: z.boolean(),
    omitted_groups: z.array(z.string()),
    continuations: z.array(
      z.object({
        anchor: z.string(),
        group: z.number(),
        kind: z.string(),
        next_offset: z.number().nullable(),
      }),
    ),
    hidden_details: z.boolean(),
    max_nodes: z.number(),
    max_edges: z.number(),
    max_work: z.number(),
  }),
);
export type ContextGraph = z.infer<typeof contextGraphSchema>;
export const workspaceGraphSchema = lazySchema(() =>
  contextGraphSchema.pick({ nodes: true, edges: true, omitted: true }).extend({
    next_cursor: z.string().nullable(),
    total: z.number(),
    omitted_groups: z.array(z.string()),
    node_tags: z.record(z.string(), z.string()),
    /** Every connection an item has in the workspace, shown or not. */
    connection_counts: z.record(z.string(), z.number()).optional(),
  }),
);
export type WorkspaceGraph = z.infer<typeof workspaceGraphSchema>;
export type WorkspaceGraphRequest = {
  cursor: string | null;
  search: string | null;
  kind: string | null;
  tag: string | null;
  relationship: string | null;
  include_details: boolean;
  adjacency_limit: number;
  visible_ids: string[];
  hydrate_only: boolean;
  node_limit?: number;
  edge_limit?: number;
};

export const graphSchema = lazySchema(() =>
  z.object({
    nodes: z.array(
      z.object({
        id: z.string(),
        trashed: z.boolean(),
        reference: z.string(),
        title: z.string(),
        status: z.string(),
        project_status: projectStatusRefSchema.optional(),
        availability: z.string().nullable(),
        boundary: z.boolean().optional(),
        project_id: z.string().nullable().optional(),
      }),
    ),
    edges: z.array(z.object({ blocker: z.string(), dependent: z.string() })),
    max_nodes: z.number(),
    max_depth: z.number(),
    max_edges: z.number(),
    max_work: z.number(),
    omitted_neighbors: z.boolean(),
    omitted_edges: z.boolean(),
    truncated: z.boolean(),
    total_members: z.number().nullable().optional(),
    outside_total: z.number().nullable().optional(),
  }),
);
export type DependencyGraph = z.infer<typeof graphSchema>;
const readinessSchema = lazySchema(() =>
  z.enum(["ready", "blocked", "no_ready_state"]),
);
const reviewModeSchema = lazySchema(() => z.enum(["duplicate", "separate"]));
const dependencyEdgeSchema = lazySchema(() =>
  z.object({
    blocker: z.string(),
    dependent: z.string(),
    replacement_blocker: z.string(),
    replacement_dependent: z.string(),
    // Stamped by the preview; submitted back unchanged with each decision.
    mode: reviewModeSchema,
    basis: z.string(),
    replacement_basis: z.string(),
  }),
);
const duplicatePreviewSchema = lazySchema(() =>
  z.object({
    source: z.string(),
    mode: reviewModeSchema,
    canonical: z.string(),
    edges: z.array(dependencyEdgeSchema),
    // Each dependent as it is now; what a choice changes comes from evaluating.
    waiting: z.array(
      z.object({
        ticket: z.string(),
        status: statusSchema,
        project_status: projectStatusRefSchema.optional(),
        trashed: z.boolean(),
        readiness: readinessSchema,
        unresolved: z.array(z.string()),
      }),
    ),
    replacement_issues: z
      .array(
        z.enum(["already_exists", "self_block", "cycle", "trashed"]).nullable(),
      )
      .default([]),
  }),
);
// What every choice together does to one waiting ticket; decided by the core.
const waitingOutcomeSchema = lazySchema(() =>
  z.object({
    ticket: z.string(),
    status: statusSchema,
    project_status: projectStatusRefSchema.optional(),
    trashed: z.boolean(),
    before: readinessSchema,
    after: readinessSchema,
    unresolved_after: z.array(z.string()),
  }),
);
export type WaitingOutcome = z.infer<typeof waitingOutcomeSchema>;
export type DependencyEdge = z.infer<typeof dependencyEdgeSchema>;
export type DuplicatePreview = z.infer<typeof duplicatePreviewSchema>;
export type DependencyDecision = {
  edge: DependencyEdge;
  choice: "replace" | "remove" | "retain";
};

/** One of a Project's own statuses; `kind` is what the rules read. */
const projectStatusSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    name: z.string(),
    kind: statusSchema,
    color: colorSchema,
    default: z.boolean(),
  }),
);
export type ProjectStatusColumn = z.infer<typeof projectStatusSchema>;
const boardStatusLayoutSchema = lazySchema(() =>
  z.object({
    scope: z.enum(["workspace", "project", "kinds"]),
    columns: z.array(projectStatusSchema),
  }),
);
export type BoardStatusLayout = z.infer<typeof boardStatusLayoutSchema>;
/** One of a Project's fields, without the values tickets hold. */
export const projectFieldSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    name: z.string(),
    type: fieldTypeSchema,
    on_cards: z.boolean(),
    workspace: z.boolean().optional(),
    position: z.number().int().optional(),
    /** The ticket types it shows on; empty means all. */
    types: z.array(z.string()),
    options: z.array(fieldOptionSchema),
  }),
);
export type ProjectField = z.infer<typeof projectFieldSchema>;
const projectFieldOverrideSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    position: z.number().int().nullish(),
    on_cards: z.boolean().nullish(),
    types: z.array(z.string()).nullish(),
    excluded: z.boolean(),
  }),
);
export type ProjectFieldOverride = z.infer<typeof projectFieldOverrideSchema>;
export const projectSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    name: z.string(),
    path: z.string(),
    paths: z.array(z.string()),
    remote: z.string().nullish(),
    archived: z.boolean().optional(),
    status_source: projectStatusSourceSchema.optional(),
    /** Private status names kept for saved references after a source change. */
    retained_status_names: z.record(z.string(), z.string()).optional(),
    /** Its private statuses in order. Workspace statuses are read once. */
    statuses: z.array(projectStatusSchema).optional(),
    /** Its fields in order; absent while it has none. */
    fields: z.array(projectFieldSchema).optional(),
    field_overrides: z.array(projectFieldOverrideSchema).optional(),
  }),
);
export type Project = z.infer<typeof projectSchema>;
const projectArchiveOutcomeSchema = lazySchema(() =>
  z.object({ project: projectSchema, change: z.string().nullable() }),
);
const projectRemoteDetectionSchema = lazySchema(() =>
  z.object({
    suggested: z.string().nullable(),
    candidates: z.array(z.object({ name: z.string(), remote: z.string() })),
  }),
);
export type ProjectRemoteDetection = z.infer<
  typeof projectRemoteDetectionSchema
>;
const activitySchema = lazySchema(() =>
  z.object({
    id: z.string(),
    ticket_id: z.string(),
    brief: z.string(),
    reported_at: z.string(),
    updated_at: z.string(),
    editing_agent: z.string().nullable(),
    supporting_document_id: z.string().nullable().optional(),
    credited_to: creditedSubAgentSchema.nullish(),
    origin: recordOriginSchema.nullish(),
  }),
);
const activityFeedSchema = lazySchema(() =>
  z.discriminatedUnion("type", [
    z.object({ type: z.literal("authored"), activity: activitySchema }),
    z.object({
      type: z.literal("automatic"),
      id: z.number(),
      event: historyEntrySchema,
    }),
  ]),
);
const evidenceVersionSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    kind: z.enum([
      "pull_request",
      "commit",
      "branch",
      "worktree",
      "verification",
    ]),
    name: z.string(),
    value: z.string(),
    updated_at: z.string(),
    editing_agent: z.string().nullable(),
  }),
);
export const evidenceSchema = lazySchema(() =>
  evidenceVersionSchema.extend({
    created_at: z.string(),
    origin: recordOriginSchema.nullish(),
    versions: z.array(evidenceVersionSchema).optional(),
  }),
);
export const linkedPullRequestSchema = lazySchema(() =>
  z.object({
    key: githubPullRequestSchema,
    evidence: z.array(evidenceSchema).min(1),
  }),
);
export const evidencePageSchema = lazySchema(() =>
  z.object({
    items: z.array(evidenceSchema),
    total: z.number().int().nonnegative(),
    proof: z.array(evidenceSchema).default([]),
    ordinary_total: z.number().int().nonnegative().optional(),
    pull_requests: z.array(linkedPullRequestSchema).default([]),
  }),
);
export type Evidence = z.infer<typeof evidenceSchema>;
export type LinkedPullRequest = z.infer<typeof linkedPullRequestSchema>;
export type EvidenceInput = Pick<
  Evidence,
  "kind" | "name" | "value" | "editing_agent"
>;
export type AuthoredActivity = z.infer<typeof activitySchema>;
export type ActivityFeedEntry = z.infer<typeof activityFeedSchema>;
export type Ticket = z.infer<typeof ticketSchema>;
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
      availability: z.enum(["Ready", "Blocked"]).nullable(),
    }),
);
/** A ticket as a list or board row shows it; the detail pane reads the whole Ticket. */
const ticketRowSchema = lazySchema(() =>
  ticketMetadataSchema.extend({
    assigned_agent: ticketSchema.shape.assigned_agent,
    fields: ticketSchema.shape.fields,
    /** What a list sorted by a field ends this row with. */
    sort_value: z.string().optional(),
    updated_at: ticketSchema.shape.updated_at,
    tags: ticketSchema.shape.tags,
    local_number: z.number().int().positive(),
    latest_update: latestUpdateSchema.nullable(),
    first_unresolved: ticketSchema.shape.prerequisites.element.nullable(),
    publication_pending: z.boolean(),
    cover_image: z
      .object({
        id: z.string(),
        display_name: z.string(),
        original_filename: z.string(),
        locator: z.string(),
        image_count: z.number().int().positive(),
      })
      .nullable()
      .optional(),
    /** Current ownership and the source fields used by a row. */
    source: z
      .object({
        provider: z.string(),
        provider_name: z.string(),
        place: z.string(),
        number: z.string(),
        display: z.string(),
        ownership: z.enum(["external", "local"]),
        place_label: z.string(),
        provider_icon_svg: z.string().nullable().optional(),
        unavailable: z.boolean(),
        status_choices: z.array(statusSchema),
        duplicate_target: duplicateTargetSchema.nullable(),
      })
      .nullable(),
    parent: ticketSchema.shape.parent,
    duplicate_of: z.string().nullable(),
    prerequisites: z.object({
      total: z.number().int().nonnegative(),
      unresolved: z.number().int().nonnegative(),
    }),
  }),
);
export type TicketMetadata = z.infer<typeof ticketMetadataSchema>;
export type TicketRow = z.infer<typeof ticketRowSchema>;
/** A displayed row may also come from a saved full Ticket, such as in Trash. */
export type BrowseTicket = TicketRow | Ticket;
export type TicketTagGroupFilter = {
  group_id: string;
  tag_ids: string[];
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
  plan: string | null;
  status: string | null;
  /** Project statuses by ID; a ticket passes with `status` or one of these. */
  project_statuses?: string[];
  tags: string[];
  tag_ids?: string[];
  tag_groups?: TicketTagGroupFilter[];
  availability: string | null;
  family: string | null;
  /** Only tickets a provider owns, or only local ones; null for all. */
  source?: "Local" | { Provider: string } | null;
  /** What fields and the assigned Agent must hold. */
  fields?: TicketFieldFilter[];
  /** The order within `order`; unset is newest first. */
  sort?: TicketSort;
  /** "Workflow" pages through In progress, In review, Todo, Done, Canceled, Duplicate. */
  order?: "Newest" | "Workflow";
  limit: number;
  offset: number;
};
const kindCountsSchema = lazySchema(() =>
  z.object({
    todo: z.number().int().nonnegative(),
    in_progress: z.number().int().nonnegative(),
    in_review: z.number().int().nonnegative(),
    done: z.number().int().nonnegative(),
    canceled: z.number().int().nonnegative(),
    duplicate: z.number().int().nonnegative(),
  }),
);
export const statusCountsSchema = lazySchema(() =>
  z.object({
    /** The column each pending card was counted in: its status on kind columns. */
    counted: z.record(z.string(), z.string().nullable()).optional(),
    /** The Project status each `counted` ticket shows, on a Board of them. */
    counted_statuses: z.record(z.string(), z.string()).optional(),
    /** How many tickets are in each exact named column. */
    project_statuses: z.record(z.string(), z.number()).optional(),
    unmapped_statuses: kindCountsSchema.optional(),
    layout: boardStatusLayoutSchema.optional(),
    ...kindCountsSchema.shape,
    /** Every ticket of the result, summed by the core. */
    total: z.number().int().nonnegative(),
  }),
);
/** A source comment or timeline event, read-only. Authors are the source's own, never editing agents. */
const conversationEntrySchema = lazySchema(() =>
  z.discriminatedUnion("type", [
    z.object({
      type: z.literal("comment"),
      id: z.string(),
      author: z.string(),
      body: z.string(),
      url: z.string(),
      created_at: z.string(),
      edited_at: z.string().nullable(),
    }),
    z.object({
      type: z.literal("event"),
      id: z.string(),
      event: z.string(),
      state_category: stateCategorySchema.optional(),
      actor: z.string().nullable(),
      subject: z.string().nullable(),
      created_at: z.string(),
    }),
  ]),
);
export type ConversationEntry = z.infer<typeof conversationEntrySchema>;
const sourceCountsSchema = lazySchema(() =>
  z.object({
    all: z.number().int().nonnegative(),
    local: z.number().int().nonnegative(),
    providers: z.record(z.string(), z.number().int().nonnegative()),
  }),
);
/** How many tickets each source filter shows, with the other filters applied. */
export type SourceCounts = z.infer<typeof sourceCountsSchema>;
/** Tickets of a whole filtered result, by status. */
export type StatusCounts = z.infer<typeof statusCountsSchema>;
export type BulkChange = {
  project_id?: string | null;
  plan_id?: string | null;
  add_tags?: string[];
  remove_tags?: string[];
  set_tag_group?: { group_id: string; tag_id: string | null };
};
/** The first update an agent wrote: Set up ticketd's "An agent has picked up a ticket". */
const agentUpdateSchema = lazySchema(() =>
  z.object({
    reference: z.string(),
    editing_agent: z.string(),
    reported_at: z.string(),
  }),
);
export type AgentUpdate = z.infer<typeof agentUpdateSchema>;
const mentionPassageSchema = z.object({
  activity_id: z.string().nullable(),
  passage: z.string(),
  mention_start: z.number().int().nonnegative(),
  mention_end: z.number().int().nonnegative(),
});

export const client = {
  /** The oldest Activity with an author name (an agent's), or null while no agent has written one. */
  async firstAgentUpdate() {
    return agentUpdateSchema
      .nullable()
      .parse(await invoke("first_agent_update"));
  },
  async workspaceGraph(request: WorkspaceGraphRequest) {
    return workspaceGraphSchema.parse(
      await invoke("workspace_graph", { request }),
    );
  },
  async contextGraphExpanded(
    reference: string,
    includeDetails: boolean,
    expandedIds: string[],
    pages: { anchor: string; group: number; offset: number }[],
  ) {
    return contextGraphSchema.parse(
      await invoke("context_graph_expanded", {
        reference,
        includeDetails,
        expandedIds,
        pages,
      }),
    );
  },
  async contextGraph(reference: string, includeDetails: boolean) {
    return contextGraphSchema.parse(
      await invoke("context_graph", { reference, includeDetails }),
    );
  },
  async bulkChange(
    references: string[],
    change: BulkChange,
    requestId: string,
  ) {
    return z
      .array(ticketSchema)
      .parse(
        await structured(
          invoke("bulk_change", { references, change, requestId }),
        ),
      );
  },
  async movePlanTickets(
    references: string[],
    fromPlanId: string | null,
    toPlanId: string | null,
    skipConflicts: boolean,
    requestId: string,
  ) {
    return z
      .object({ tickets: z.array(ticketSchema), skipped: z.array(z.string()) })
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
  /** Every relationship of a ticket as the core reports it, one page of each kind. */
  async contextualRelationships(
    reference: string,
    offset = 0,
  ): Promise<Relationships> {
    return z
      .object({ relationships: relationshipsSchema })
      .parse(await invoke("contextual_relationships", { reference, offset }))
      .relationships;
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
  async bulkStatus(
    references: string[],
    status: string,
    requestId: string,
    /** A status of the tickets' shared Project, and what each one showed. */
    own?: { projectStatus?: string; expected?: Record<string, string> },
  ) {
    return z
      .array(ticketSchema)
      .parse(
        await structured(
          invoke("bulk_status", { references, status, requestId, ...own }),
        ),
      );
  },
  async previewDuplicate(source: string, canonical: string, separate = false) {
    return duplicatePreviewSchema.parse(
      await invoke("preview_duplicate_dependencies", {
        source,
        canonical,
        separate,
      }),
    );
  },
  async evaluateDuplicate(
    source: string,
    canonical: string,
    separate: boolean,
    decisions: DependencyDecision[],
  ) {
    return z.array(waitingOutcomeSchema).parse(
      await structured(
        invoke("evaluate_dependency_review", {
          source,
          canonical,
          separate,
          decisions,
        }),
      ),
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
    return z.array(z.string()).parse(await invoke("search_tags", { query }));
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
  /**
   * Resolves once the workspace was replaced: `safety_path` is the copy of what
   * it was before (omitted when there was no workspace at the destination),
   * and `warning` says what could not be confirmed around the restore. Rejects
   * only when nothing was replaced.
   */
  async restoreWorkspace(path: string) {
    return z
      .object({
        safety_path: z.string().nullish(),
        warning: z.string().nullish(),
      })
      .parse(await invoke("restore_workspace", { path }));
  },
  async exportWorkspace(path: string) {
    await invoke("export_workspace", { path });
  },
  async dependencyGraph(reference: string) {
    return graphSchema.parse(await invoke("dependency_graph", { reference }));
  },
  async listPlans(limit?: number, offset = 0) {
    return z
      .array(
        z.object({
          id: z.string(),
          name: z.string(),
          archived: z.boolean(),
          purpose: z.string().default(""),
        }),
      )
      .parse(
        await (limit === undefined
          ? invoke("list_plans")
          : invoke("list_plans", { limit, offset })),
      );
  },
  async boardStatusLayout(filter: FindFilter) {
    return boardStatusLayoutSchema.parse(
      await invoke("board_status_layout", { filter }),
    );
  },
  async workspaceStatusColumns() {
    return z
      .array(projectStatusSchema)
      .parse(await invoke("workspace_status_columns"));
  },
  async listProjects() {
    return z.array(projectSchema).parse(await invoke("list_projects"));
  },
  async setProjectFieldOnCards(
    projectId: string,
    fieldId: string,
    onCards: boolean,
  ) {
    await invoke("set_project_field_on_cards", { projectId, fieldId, onCards });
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
  async detectProjectRemote(path: string) {
    return projectRemoteDetectionSchema.parse(
      await invoke("detect_project_remote", { path }),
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
    return z
      .array(evidenceSchema)
      .parse(await invoke("list_evidence", { reference, offset }));
  },
  async evidencePage(reference: string, offset: number) {
    return evidencePageSchema.parse(
      await invoke("ticket_evidence_page", { reference, offset }),
    );
  },
  async addEvidence(
    reference: string,
    input: EvidenceInput,
    requestId: string,
  ) {
    return evidenceSchema.parse(
      await invoke("add_evidence", { reference, input, requestId }),
    );
  },
  async editEvidence(
    reference: string,
    id: string,
    input: EvidenceInput,
    requestId: string,
  ) {
    return evidenceSchema.parse(
      await invoke("edit_evidence", { reference, id, input, requestId }),
    );
  },
  async deleteEvidence(reference: string, id: string, requestId: string) {
    await invoke("delete_evidence", { reference, id, requestId });
  },
  async undoEvidenceRemoval(deletionRequestId: string) {
    await invoke("undo_evidence_removal", { deletionRequestId });
  },
  async backlinks(reference: string, offset: number) {
    return z
      .object({
        total: z.number().int().nonnegative(),
        items: z.array(
          z.object({
            reference: z.string(),
            title: z.string(),
            status: z.string(),
            project_status: projectStatusRefSchema.optional(),
            mentioned_at: z.string(),
            passages: z.array(mentionPassageSchema).min(1),
            next_offset: z
              .number()
              .int()
              .nonnegative()
              .nullable()
              .default(null),
          }),
        ),
      })
      .parse(await invoke("ticket_backlinks", { reference, limit: 3, offset }));
  },
  async mentionPassages(
    reference: string,
    sourceReference: string,
    offset: number,
  ) {
    return z
      .object({
        items: z.array(mentionPassageSchema),
        next_offset: z.number().int().nonnegative().nullable(),
      })
      .parse(
        await invoke("ticket_mention_passages", {
          reference,
          sourceReference,
          limit: 3,
          offset,
        }),
      );
  },
  async documentMentions(reference: string, offset: number) {
    return z
      .object({
        items: z.array(
          z.object({
            source_id: z.string(),
            source_label: z.string(),
            source_trashed: z.boolean(),
            passage: z.string(),
          }),
        ),
        total: z.number().int().nonnegative(),
      })
      .parse(
        await invoke("ticket_document_mentions", {
          reference,
          limit: 3,
          offset,
        }),
      );
  },
  async activityFeed(reference: string, offset: number, updatesOnly = false) {
    return z.array(activityFeedSchema).parse(
      await invoke("activity_feed", {
        reference,
        limit: 50,
        offset,
        ...(updatesOnly && { updatesOnly }),
      }),
    );
  },
  async activityUpdateCount(reference: string) {
    return z
      .number()
      .int()
      .nonnegative()
      .parse(await invoke("activity_update_count", { reference }));
  },
  async activity(reference: string, id: string) {
    return activitySchema
      .nullable()
      .parse(await invoke("get_activity", { reference, id }));
  },
  async addActivity(reference: string, brief: string) {
    return activitySchema.parse(
      await invoke("add_activity", { reference, brief }),
    );
  },
  async addActivityWithDetails(
    reference: string,
    brief: string,
    details: string | null,
    existingDocumentId: string | null,
    requestId: string,
  ) {
    return activitySchema.parse(
      await invoke("add_activity_with_details", {
        reference,
        brief,
        details,
        existingDocumentId,
        requestId,
      }),
    );
  },
  async editActivity(reference: string, id: string, brief: string) {
    return activitySchema.parse(
      await invoke("edit_activity", { reference, id, patch: { brief } }),
    );
  },
  async deleteActivity(reference: string, id: string) {
    await invoke("delete_activity", { reference, id });
  },
  async showTicket(reference: string) {
    return ticketSchema.parse(await invoke("show_ticket", { reference }));
  },
  /** The IDs of the Agents this Project's tickets or Automations already use. */
  async projectAgents(projectId: string | null) {
    return z
      .array(z.string())
      .parse(await invoke("project_agents", { projectId }));
  },
  /** The assignment of "Assign and start", which starts no Automation. */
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
    const page = z
      .array(
        z.object({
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
  /** A page of list or board rows: what `findTickets` finds, without bodies. */
  async findTicketRows(filter: FindFilter) {
    return z
      .array(ticketRowSchema)
      .parse(await invoke("find_ticket_rows", { filter }));
  },
  async findTicketRowPage(filter: FindFilter) {
    return z
      .object({
        rows: z.array(ticketRowSchema),
        next_offset: z.number().int().nonnegative().nullable(),
      })
      .parse(
        await invoke("find_ticket_rows", { filter, withContinuation: true }),
      );
  },
  async findTicketMetadata(filter: FindFilter, ids?: string[]) {
    return z
      .object({ items: z.array(ticketMetadataSchema), omitted: z.boolean() })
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
    const page = z.object({ items: z.array(ticketMetadataSchema) }).parse(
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
  /** The source's comments and events retrieved for a ticket, oldest first. */
  async sourceConversation(reference: string) {
    return z
      .array(conversationEntrySchema)
      .parse(await invoke("source_conversation", { reference }));
  },
  /** Counts the tickets each source filter (All, a provider, Local) would show. */
  async countBySource(filter: FindFilter) {
    return sourceCountsSchema.parse(
      await invoke("count_by_source", { filter }),
    );
  },
  async searchTickets(query: string, filter: string, offset: number) {
    return z.array(ticketSchema).parse(
      await invoke("search_tickets", {
        query,
        project: filter === "all" || filter === "unlinked" ? null : filter,
        unlinked: filter === "unlinked",
        limit: 50,
        offset,
      }),
    );
  },
  async listTrash() {
    return z.array(ticketSchema).parse(await invoke("list_trash"));
  },
  async setTrashed(reference: string, trashed: boolean) {
    return ticketSchema.parse(
      await invoke("set_trashed", { reference, trashed }),
    );
  },
  async registerCheckout(id: string, path: string) {
    return projectSchema.parse(await invoke("register_checkout", { id, path }));
  },
  async removeCheckout(id: string, path: string) {
    return projectSchema.parse(await invoke("remove_checkout", { id, path }));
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
      }),
    );
  },
  async sendBack(
    reference: string,
    brief: string,
    requestId: string,
    expectedStatusHistoryNumber: number,
  ) {
    const response = await invoke("send_back", {
      reference,
      brief,
      requestId,
      expectedStatusHistoryNumber,
    });
    return {
      ticket: ticketSchema.parse(response),
      delivery: z
        .object({ review_delivery: reviewDeliverySchema.optional() })
        .parse(response).review_delivery,
    };
  },
  async retryReviewHandoff(reference: string, sendRequestId: string) {
    return reviewDeliverySchema.parse(
      await invoke("retry_review_handoff", { reference, sendRequestId }),
    );
  },
  async reviewHandoffStatus(reference: string, sendRequestId: string) {
    return reviewDeliverySchema.parse(
      await invoke("review_handoff_status", { reference, sendRequestId }),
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
    const delivery = z
      .object({
        notified_chat_id: z.string().nullish(),
        delivery_unconfirmed: z.boolean().optional(),
      })
      .parse(response);
    return {
      ticket: ticketSchema.parse(response),
      notifiedChat: delivery.notified_chat_id,
      deliveryUnconfirmed: delivery.delivery_unconfirmed ?? false,
    };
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
};
