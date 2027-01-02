import { projectStatusRefSchema } from "./project-status-ref";
import { recordOriginSchema } from "@/lib/api/provenance";
import { latestUpdateSchema } from "./progress";
import { lazySchema } from "@/lib/api/lazy-schema";
import { plainLabel } from "@/lib/plain-text";
import { invoke, structured } from "@/lib/api/bridge-failure";
import { creditedSubAgentSchema } from "@/lib/api/credit";
import { historyEntrySchema } from "@/lib/api/history";
import { g, type Infer } from "@/lib/wire-guard";
import {
  evidencePageSchema,
  evidenceSchema,
  type EvidenceInput,
} from "./client-evidence-schemas";
import {
  projectSchema,
  stateCategorySchema,
  statusSchema,
  ticketSchema,
  type FindFilter,
} from "./client";

export const reviewDeliverySchema = lazySchema(() =>
  g.object({
    status: g
      .union([
        g.object({
          kind: g.literal("unavailable"),
          reason: g.enum([
            "no_credit",
            "archived",
            "trashed",
            "automation",
            "no_session",
            "review_changed",
          ]),
        }),
        g.object({
          kind: g.enum(["queued", "sending", "sent", "uncertain", "withdrawn"]),
          chat_id: g.string(),
        }),
      ])
      .nullable(),
    problem: g.string().nullable(),
    can_retry: g.boolean(),
  }),
);
export type ReviewDelivery = Infer<typeof reviewDeliverySchema>;

const relatedSchema = lazySchema(() =>
  g.object({
    reference: g.string(),
    title: g.object({ text: g.string() }),
    status: g.string(),
    project_status: projectStatusRefSchema.optional(),
    trashed: g.boolean(),
    /** Whether this ticket still has to be Done for a dependency on it to clear. */
    unresolved: g.boolean(),
  }),
);
const relatedPageSchema = lazySchema(() =>
  g.object({
    items: g.array(relatedSchema),
    next_offset: g.number().nullable(),
  }),
);
const relationshipsSchema = lazySchema(() =>
  g.object({
    parent: relatedSchema.nullable(),
    children: relatedPageSchema,
    /** Subticket progress over all subtickets, not only the page read. */
    children_progress: g.object({ total: g.number(), done: g.number() }),
    prerequisites: relatedPageSchema,
    blocking: relatedPageSchema,
    related: relatedPageSchema,
    discovered_while: relatedPageSchema,
    discoveries: relatedPageSchema,
    duplicate_of: relatedSchema.nullable(),
    duplicates: relatedPageSchema,
  }),
);
export type Relationships = Infer<typeof relationshipsSchema>;
export type RelatedTicket = Infer<typeof relatedSchema>;

export const contextGraphSchema = lazySchema(() =>
  g.object({
    center: g.string(),
    nodes: g.array(
      g.object({
        id: g.string(),
        kind: g.enum(["ticket", "document", "plan"]),
        // A Document's label is its derived first line, which can hold Markdown.
        label: g.string().transform(plainLabel),
        state: g.string().nullable(),
        trashed: g.boolean(),
        activity_detail: g.boolean(),
        ticket_reference: g.string().nullable().optional(),
      }),
    ),
    edges: g.array(
      g.object({
        source: g.string(),
        target: g.string(),
        kind: g.enum([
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
        explanation: g.string().nullable(),
      }),
    ),
    omitted: g.boolean(),
    omitted_groups: g.array(g.string()),
    continuations: g.array(
      g.object({
        anchor: g.string(),
        group: g.number(),
        kind: g.string(),
        next_offset: g.number().nullable(),
      }),
    ),
    hidden_details: g.boolean(),
    max_nodes: g.number(),
    max_edges: g.number(),
    max_work: g.number(),
  }),
);
export type ContextGraph = Infer<typeof contextGraphSchema>;
export const workspaceGraphSchema = lazySchema(() =>
  contextGraphSchema.pick({ nodes: true, edges: true, omitted: true }).extend({
    next_cursor: g.string().nullable(),
    total: g.number(),
    omitted_groups: g.array(g.string()),
    node_tags: g.record(g.string(), g.string()),
    /** Every connection an item has in the workspace, shown or not. */
    connection_counts: g.record(g.string(), g.number()).optional(),
  }),
);
export type WorkspaceGraph = Infer<typeof workspaceGraphSchema>;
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
  g.object({
    nodes: g.array(
      g.object({
        id: g.string(),
        trashed: g.boolean(),
        reference: g.string(),
        title: g.string(),
        status: g.string(),
        project_status: projectStatusRefSchema.optional(),
        availability: g.string().nullable(),
        boundary: g.boolean().optional(),
        project_id: g.string().nullable().optional(),
      }),
    ),
    edges: g.array(g.object({ blocker: g.string(), dependent: g.string() })),
    max_nodes: g.number(),
    max_depth: g.number(),
    max_edges: g.number(),
    max_work: g.number(),
    omitted_neighbors: g.boolean(),
    omitted_edges: g.boolean(),
    truncated: g.boolean(),
    total_members: g.number().nullable().optional(),
    outside_total: g.number().nullable().optional(),
  }),
);
export type DependencyGraph = Infer<typeof graphSchema>;
const readinessSchema = lazySchema(() =>
  g.enum(["ready", "blocked", "no_ready_state"]),
);
const reviewModeSchema = lazySchema(() => g.enum(["duplicate", "separate"]));
const dependencyEdgeSchema = lazySchema(() =>
  g.object({
    blocker: g.string(),
    dependent: g.string(),
    replacement_blocker: g.string(),
    replacement_dependent: g.string(),
    // Stamped by the preview; submitted back unchanged with each decision.
    mode: reviewModeSchema,
    basis: g.string(),
    replacement_basis: g.string(),
  }),
);
const duplicatePreviewSchema = lazySchema(() =>
  g.object({
    source: g.string(),
    mode: reviewModeSchema,
    canonical: g.string(),
    edges: g.array(dependencyEdgeSchema),
    // Each dependent as it is now; what a choice changes comes from evaluating.
    waiting: g.array(
      g.object({
        ticket: g.string(),
        status: statusSchema,
        project_status: projectStatusRefSchema.optional(),
        trashed: g.boolean(),
        readiness: readinessSchema,
        unresolved: g.array(g.string()),
      }),
    ),
    replacement_issues: g
      .array(
        g.enum(["already_exists", "self_block", "cycle", "trashed"]).nullable(),
      )
      .default([]),
  }),
);
// What every choice together does to one waiting ticket; decided by the core.
const waitingOutcomeSchema = lazySchema(() =>
  g.object({
    ticket: g.string(),
    status: statusSchema,
    project_status: projectStatusRefSchema.optional(),
    trashed: g.boolean(),
    before: readinessSchema,
    after: readinessSchema,
    unresolved_after: g.array(g.string()),
  }),
);
export type WaitingOutcome = Infer<typeof waitingOutcomeSchema>;
export type DependencyEdge = Infer<typeof dependencyEdgeSchema>;
export type DuplicatePreview = Infer<typeof duplicatePreviewSchema>;
export type DependencyDecision = {
  edge: DependencyEdge;
  choice: "replace" | "remove" | "retain";
};

/** One of a Project's own statuses; `kind` is what the rules read. */
const activitySchema = lazySchema(() =>
  g.object({
    id: g.string(),
    ticket_id: g.string(),
    brief: g.string(),
    reported_at: g.string(),
    updated_at: g.string(),
    editing_agent: g.string().nullable(),
    supporting_document_id: g.string().nullable().optional(),
    credited_to: creditedSubAgentSchema.nullish(),
    origin: recordOriginSchema.nullish(),
  }),
);
const activityFeedSchema = lazySchema(() =>
  g.discriminatedUnion("type", [
    g.object({ type: g.literal("authored"), activity: activitySchema }),
    g.object({
      type: g.literal("automatic"),
      id: g.number(),
      event: historyEntrySchema,
    }),
  ]),
);
const conversationEntrySchema = lazySchema(() =>
  g.discriminatedUnion("type", [
    g.object({
      type: g.literal("comment"),
      id: g.string(),
      author: g.string(),
      body: g.string(),
      url: g.string(),
      created_at: g.string(),
      edited_at: g.string().nullable(),
    }),
    g.object({
      type: g.literal("event"),
      id: g.string(),
      event: g.string(),
      state_category: stateCategorySchema.optional(),
      actor: g.string().nullable(),
      subject: g.string().nullable(),
      created_at: g.string(),
    }),
  ]),
);
export type ConversationEntry = Infer<typeof conversationEntrySchema>;
const mentionPassageSchema = g.object({
  activity_id: g.string().nullable(),
  passage: g.string(),
  mention_start: g.number().int().nonnegative(),
  mention_end: g.number().int().nonnegative(),
});

export type AuthoredActivity = Infer<typeof activitySchema>;
export type ActivityFeedEntry = Infer<typeof activityFeedSchema>;

const backlinksSchema = lazySchema(() =>
  g.object({
    total: g.number().int().nonnegative(),
    items: g.array(
      g.object({
        reference: g.string(),
        title: g.string(),
        status: g.string(),
        project_status: projectStatusRefSchema.optional(),
        mentioned_at: g.string(),
        passages: g.array(mentionPassageSchema).min(1),
        next_offset: g.number().int().nonnegative().nullable().default(null),
      }),
    ),
  }),
);
const mentionPassagesSchema = lazySchema(() =>
  g.object({
    items: g.array(mentionPassageSchema),
    next_offset: g.number().int().nonnegative().nullable(),
  }),
);
const documentMentionsSchema = lazySchema(() =>
  g.object({
    items: g.array(
      g.object({
        source_id: g.string(),
        source_label: g.string(),
        source_trashed: g.boolean(),
        passage: g.string(),
      }),
    ),
    total: g.number().int().nonnegative(),
  }),
);

export const clientLazyParsers = {
  workspaceGraph: (reply: unknown) => workspaceGraphSchema.parse(reply),
  contextGraph: (reply: unknown) => contextGraphSchema.parse(reply),
  contextualRelationships: (reply: unknown) =>
    g.object({ relationships: relationshipsSchema }).parse(reply).relationships,
  duplicatePreview: (reply: unknown) => duplicatePreviewSchema.parse(reply),
  waitingOutcomes: (reply: unknown) =>
    g.array(waitingOutcomeSchema).parse(reply),
  dependencyGraph: (reply: unknown) => graphSchema.parse(reply),
  evidenceList: (reply: unknown) => g.array(evidenceSchema).parse(reply),
  evidencePage: (reply: unknown) => evidencePageSchema.parse(reply),
  evidence: (reply: unknown) => evidenceSchema.parse(reply),
  backlinks: (reply: unknown) => backlinksSchema.parse(reply),
  mentionPassages: (reply: unknown) => mentionPassagesSchema.parse(reply),
  documentMentions: (reply: unknown) => documentMentionsSchema.parse(reply),
  activityFeed: (reply: unknown) => g.array(activityFeedSchema).parse(reply),
  nullableActivity: (reply: unknown) => activitySchema.nullable().parse(reply),
  activity: (reply: unknown) => activitySchema.parse(reply),
  sourceConversation: (reply: unknown) =>
    g.array(conversationEntrySchema).parse(reply),
  reviewDelivery: (reply: unknown) => reviewDeliverySchema.parse(reply),
  sendBack: (reply: unknown) => ({
    ticket: ticketSchema.parse(reply),
    delivery: g
      .object({ review_delivery: reviewDeliverySchema.optional() })
      .parse(reply).review_delivery,
  }),
};

export const clientLazy = {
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
  /** Every relationship of a ticket as the core reports it, one page of each kind. */
  async contextualRelationships(
    reference: string,
    offset = 0,
  ): Promise<Relationships> {
    return g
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
    return g.array(waitingOutcomeSchema).parse(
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
  /**
   * Resolves once the workspace was replaced: `safety_path` is the copy of what
   * it was before (omitted when there was no workspace at the destination),
   * and `warning` says what could not be confirmed around the restore. Rejects
   * only when nothing was replaced.
   */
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
    return graphSchema.parse(await invoke("dependency_graph", { reference }));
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
    return g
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
    return g
      .object({
        total: g.number().int().nonnegative(),
        items: g.array(
          g.object({
            reference: g.string(),
            title: g.string(),
            status: g.string(),
            project_status: projectStatusRefSchema.optional(),
            mentioned_at: g.string(),
            passages: g.array(mentionPassageSchema).min(1),
            next_offset: g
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
    return g
      .object({
        items: g.array(mentionPassageSchema),
        next_offset: g.number().int().nonnegative().nullable(),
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
    return g
      .object({
        items: g.array(
          g.object({
            source_id: g.string(),
            source_label: g.string(),
            source_trashed: g.boolean(),
            passage: g.string(),
          }),
        ),
        total: g.number().int().nonnegative(),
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
    return g.array(activityFeedSchema).parse(
      await invoke("activity_feed", {
        reference,
        limit: 50,
        offset,
        ...(updatesOnly && { updatesOnly }),
      }),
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
  /** The IDs of the Agents this Project's tickets or Automations already use. */
  async projectAgents(projectId: string | null) {
    return g
      .array(g.string())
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
  /** The source's comments and events retrieved for a ticket, oldest first. */
  async sourceConversation(reference: string) {
    return g
      .array(conversationEntrySchema)
      .parse(await invoke("source_conversation", { reference }));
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
      delivery: g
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
