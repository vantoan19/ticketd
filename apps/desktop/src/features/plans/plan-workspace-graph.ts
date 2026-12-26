import {
  client,
  type WorkspaceGraph,
  type WorkspaceGraphRequest,
  type TicketMetadata,
} from "@/lib/api/client";
import { plansClient, type PlanCounts } from "@/lib/api/plans";

// A window has at most eight Plan reads, 240 island identities, 50 workspace
// candidates, 250 drawn nodes and 600 edges. Each island and the final join
// visits at most 3,000 relationships (at most nine joins per window).
// Each read window stays bounded; the Workspace graph accumulates loaded
// windows across Load more while the Plan graph replaces its window.
const PLAN_WINDOW = 8;
const ISLAND_IDENTITIES = 240;
const NODE_LIMIT = 250;
const EDGE_LIMIT = 600;
const RELATIONSHIP_WORK = 3000;
const MATCH_PAGES = 5;
export type PlanIslandGraph = WorkspaceGraph & {
  structuralPlans: WorkspaceGraph["nodes"];
  planMembership: Record<string, string[]>;
  planCounts: Record<string, PlanCounts>;
  availability: Record<string, string | null>;
  partialTotal?: boolean;
  windowCursor: string | null;
  ticketMetadata: Record<string, TicketMetadata>;
};
type Source = Awaited<ReturnType<typeof planSource>>;
type Matches = { ids: Set<string>; nextCursor: string | null } | null;
type Continuation = {
  planOffset: number;
  memberOffset: number;
  workspaceCursor: string | null;
  workspaceOffset: number;
  filterCursor: string | null;
};
const prefix = "plan-window:";
function continuation(cursor: string | null): Continuation {
  if (cursor?.startsWith(prefix)) {
    const values = cursor.slice(prefix.length).split(":");
    return {
      planOffset: Number(values[0]) || 0,
      memberOffset: Number(values[1]) || 0,
      workspaceCursor: decodeURIComponent(values[2] ?? "") || null,
      filterCursor: decodeURIComponent(values[3] ?? "") || null,
      workspaceOffset: Number(values[4]) || 0,
    };
  }
  return {
    planOffset: 0,
    memberOffset: 0,
    workspaceCursor: cursor,
    filterCursor: null,
    workspaceOffset: 0,
  };
}
function cursor(value: Continuation) {
  return `${prefix}${value.planOffset}:${value.memberOffset}:${encodeURIComponent(value.workspaceCursor ?? "")}:${encodeURIComponent(value.filterCursor ?? "")}:${value.workspaceOffset}`;
}
async function planSource(id: string, limit: number, offset: number) {
  // The extra metadata row detects Document pagination without adding a DTO.
  // Counts are aggregated by Core independently of the bounded member read.
  const view = await plansClient.show(id, limit + 1, offset, false);
  const total = Object.values(view.counts).reduce(
    (sum, count) => sum + count,
    0,
  );
  const members = [];
  for (let read = 0; read < limit; read += 100) {
    const count = Math.min(100, limit - read);
    const page = await client.findTicketMetadata({
      query: "",
      unlinked: false,
      project: null,
      plan: id,
      status: null,
      tags: [],
      availability: null,
      family: null,
      limit: count,
      offset: offset + read,
    });
    members.push(...page.items.slice(0, count));
    if (page.items.length < count) break;
  }
  const expected = Math.min(limit, Math.max(0, total - offset));
  if (members.length !== expected)
    throw new Error(
      "Plan membership changed while loading. Retry to load a consistent island window.",
    );
  return {
    view: { ...view, documents: view.documents.slice(0, limit) },
    members,
    omitted: total > offset + limit || view.documents.length > limit,
    offset,
    limit,
  };
}
async function filterMatches(request: WorkspaceGraphRequest): Promise<Matches> {
  if (!request.search && !request.tag) return null;
  const ids = new Set<string>();
  let next = continuation(request.cursor).filterCursor;
  let page: WorkspaceGraph | undefined;
  for (let count = 0; count < MATCH_PAGES; count++) {
    page ??= await client.workspaceGraph({
      ...request,
      relationship: null,
      cursor: next,
      visible_ids: [],
      hydrate_only: false,
    });
    page.nodes.forEach((node) => ids.add(node.id));
    next = page.next_cursor;
    if (!next) return { ids, nextCursor: null };
    page = undefined;
  }
  return { ids, nextCursor: next };
}
const WINDOW_OMITTED_GROUPS = new Set([
  "Plan island window",
  "Plan member window",
  "Plan filter window",
  "Workspace node window",
]);

function mergeRecords<T>(
  previous: Record<string, T> | undefined,
  incoming: Record<string, T> | undefined,
): Record<string, T> | undefined {
  if (!previous && !incoming) return undefined;
  return { ...previous, ...incoming };
}

/** Accumulate a newly loaded Workspace graph page onto the items already shown. */
export function mergeWorkspaceGraphPage(
  previous: PlanIslandGraph,
  incoming: PlanIslandGraph,
): PlanIslandGraph {
  const nodes = new Map(previous.nodes.map((node) => [node.id, node]));
  for (const node of incoming.nodes) nodes.set(node.id, node);
  const edges = new Map(
    previous.edges.map((edge) => [
      `${edge.source}:${edge.kind}:${edge.target}`,
      edge,
    ]),
  );
  for (const edge of incoming.edges) {
    edges.set(`${edge.source}:${edge.kind}:${edge.target}`, edge);
  }
  const structuralPlans = new Map(
    previous.structuralPlans.map((plan) => [plan.id, plan]),
  );
  for (const plan of incoming.structuralPlans) {
    structuralPlans.set(plan.id, plan);
  }
  const planMembership: Record<string, string[]> = {
    ...previous.planMembership,
  };
  for (const [id, owners] of Object.entries(incoming.planMembership)) {
    planMembership[id] = [
      ...new Set([...(planMembership[id] ?? []), ...owners]),
    ];
  }
  const groups = new Set<string>();
  for (const group of previous.omitted_groups) {
    if (!WINDOW_OMITTED_GROUPS.has(group)) groups.add(group);
  }
  for (const group of incoming.omitted_groups) {
    if (incoming.next_cursor !== null || !WINDOW_OMITTED_GROUPS.has(group)) {
      groups.add(group);
    }
  }
  const connectionCounts = mergeRecords(
    previous.connection_counts,
    incoming.connection_counts,
  );
  return {
    ...incoming,
    ...(connectionCounts && { connection_counts: connectionCounts }),
    nodes: [...nodes.values()],
    edges: [...edges.values()],
    structuralPlans: [...structuralPlans.values()],
    planMembership,
    planCounts: { ...previous.planCounts, ...incoming.planCounts },
    availability: { ...previous.availability, ...incoming.availability },
    ticketMetadata: {
      ...previous.ticketMetadata,
      ...incoming.ticketMetadata,
    },
    node_tags: { ...previous.node_tags, ...incoming.node_tags },
    total: Math.max(previous.total, incoming.total),
    omitted: groups.size > 0 || incoming.next_cursor !== null,
    omitted_groups: [...groups],
    next_cursor: incoming.next_cursor,
    ...(incoming.partialTotal !== undefined && {
      partialTotal: incoming.partialTotal,
    }),
  };
}

/** Refresh every accumulated item in bounded hydrate-only batches, keeping Plan metadata. */
export async function hydrateWorkspaceGraph(
  previous: PlanIslandGraph,
  request: WorkspaceGraphRequest,
  adjacencyLimit: number,
): Promise<PlanIslandGraph> {
  const ids = previous.nodes.map((node) => node.id);
  const chunks: string[][] = [];
  for (let offset = 0; offset < ids.length; offset += NODE_LIMIT) {
    chunks.push(ids.slice(offset, offset + NODE_LIMIT));
  }
  if (!chunks.length) chunks.push([]);
  const chunkOf = new Map<string, number>();
  chunks.forEach((chunk, index) => {
    for (const id of chunk) chunkOf.set(id, index);
  });
  const nodes = new Map<string, WorkspaceGraph["nodes"][number]>();
  const edges = new Map<string, WorkspaceGraph["edges"][number]>();
  for (const edge of previous.edges) {
    const sourceChunk = chunkOf.get(edge.source);
    const targetChunk = chunkOf.get(edge.target);
    // Only pairs that sit in different chunks cannot be re-queried together.
    if (sourceChunk !== undefined && sourceChunk === targetChunk) continue;
    edges.set(`${edge.source}:${edge.kind}:${edge.target}`, edge);
  }
  const groups = new Set<string>();
  if (previous.next_cursor !== null) {
    for (const group of previous.omitted_groups) {
      if (WINDOW_OMITTED_GROUPS.has(group)) groups.add(group);
    }
  }
  const tags: Record<string, string> = {};
  let connectionCounts: Record<string, number> | undefined;
  let total = previous.total;
  let omitted = false;
  for (let index = 0; index < chunks.length; index++) {
    const page = await client.workspaceGraph({
      ...request,
      cursor: null,
      adjacency_limit: adjacencyLimit,
      visible_ids: chunks[index]!,
      node_limit: NODE_LIMIT,
      edge_limit: EDGE_LIMIT,
      hydrate_only: true,
    });
    if (index === 0) total = page.total;
    else total = Math.max(total, page.total);
    for (const node of page.nodes) nodes.set(node.id, node);
    for (const edge of page.edges) {
      edges.set(`${edge.source}:${edge.kind}:${edge.target}`, edge);
    }
    for (const group of page.omitted_groups) groups.add(group);
    Object.assign(tags, page.node_tags);
    connectionCounts = mergeRecords(connectionCounts, page.connection_counts);
    omitted = omitted || page.omitted;
  }
  const keptEdges = [...edges.values()].filter(
    (edge) => nodes.has(edge.source) && nodes.has(edge.target),
  );
  const orderedNodes: WorkspaceGraph["nodes"] = [];
  const emitted = new Set<string>();
  const structuralPlanIds = new Set(
    previous.structuralPlans.map((plan) => plan.id),
  );
  const keepPlanNodes = !request.kind || request.kind === "plan";
  for (const node of previous.nodes) {
    const refreshed =
      nodes.get(node.id) ??
      (keepPlanNodes && node.kind === "plan" && structuralPlanIds.has(node.id)
        ? node
        : undefined);
    if (refreshed) {
      nodes.set(node.id, refreshed);
      orderedNodes.push(refreshed);
      emitted.add(node.id);
    }
  }
  for (const [id, node] of nodes) {
    if (!emitted.has(id)) orderedNodes.push(node);
  }
  return {
    ...previous,
    ...(connectionCounts && { connection_counts: connectionCounts }),
    nodes: orderedNodes,
    edges: keptEdges,
    structuralPlans: previous.structuralPlans.map(
      (plan) => nodes.get(plan.id) ?? plan,
    ),
    node_tags: tags,
    total,
    omitted: omitted || groups.size > 0 || previous.next_cursor !== null,
    omitted_groups: [...groups],
  };
}

/** Hydrate one bounded, authoritative Plan window, reusing one filter search. */
export async function planWorkspaceGraph(
  id: string,
  request: WorkspaceGraphRequest,
  source?: Source,
  sharedMatches?: Matches,
): Promise<PlanIslandGraph> {
  const state = continuation(request.cursor);
  const current = source ?? (await planSource(id, 119, state.memberOffset));
  const { members, view } = current;
  const ids = [
    id,
    ...members.map((ticket) => ticket.id),
    ...view.documents
      .filter((document) => !document.trashed)
      .map((document) => document.id),
  ];
  const matches =
    sharedMatches === undefined ? await filterMatches(request) : sharedMatches;
  const wanted = new Set(ids.filter((id) => !matches || matches.ids.has(id)));
  const nodes = new Map<string, WorkspaceGraph["nodes"][number]>();
  const edges = new Map<string, WorkspaceGraph["edges"][number]>();
  const groups = new Set<string>();
  const tags: Record<string, string> = {};
  let work = 0;
  function join(
    source: string,
    target: string,
    kind: WorkspaceGraph["edges"][number]["kind"],
    explanation: string | null = null,
  ) {
    if (++work > RELATIONSHIP_WORK || edges.size >= EDGE_LIMIT) {
      groups.add("Plan relationship budget");
      return;
    }
    if (
      !nodes.has(source) ||
      !nodes.has(target) ||
      (request.relationship && request.relationship !== kind)
    )
      return;
    edges.set(`${source}:${kind}:${target}`, {
      source,
      target,
      kind,
      explanation,
    });
  }
  const wantedIds = ids.filter((id) => wanted.has(id));
  for (let offset = 0; offset < wantedIds.length; offset += NODE_LIMIT) {
    const page = await client.workspaceGraph({
      ...request,
      relationship: null,
      visible_ids: wantedIds.slice(offset, offset + NODE_LIMIT),
      node_limit: NODE_LIMIT,
      edge_limit: EDGE_LIMIT,
      cursor: null,
      hydrate_only: true,
    });
    page.nodes.forEach((node) => {
      if (wanted.has(node.id)) nodes.set(node.id, node);
    });
    page.edges.forEach((edge) => {
      if (
        edges.size < EDGE_LIMIT &&
        wanted.has(edge.source) &&
        wanted.has(edge.target)
      )
        edges.set(`${edge.source}:${edge.kind}:${edge.target}`, edge);
    });
    page.omitted_groups.forEach((group) => groups.add(group));
    Object.assign(tags, page.node_tags);
  }
  const planNode: WorkspaceGraph["nodes"][number] = {
    id,
    kind: "plan",
    label: view.plan.name,
    state: view.plan.archived ? "Archived" : "Active",
    trashed: false,
    activity_detail: false,
  };
  if ((!request.kind || request.kind === "plan") && wanted.has(id))
    nodes.set(id, planNode);
  const expected = members.filter(
    (ticket) =>
      (!request.kind || request.kind === "ticket") && wanted.has(ticket.id),
  );
  const documents = view.documents.filter(
    (document) =>
      !document.trashed &&
      (!request.kind || request.kind === "document") &&
      wanted.has(document.id),
  );
  if (
    expected.some((ticket) => !nodes.has(ticket.id)) ||
    documents.some((document) => !nodes.has(document.id))
  )
    throw new Error(
      "Some Plan members could not be loaded. Retry to load this island window.",
    );
  for (const ticket of members) join(id, ticket.id, "membership");
  view.documents.forEach((document) =>
    join(
      id,
      document.id,
      document.id === view.plan.spec_document_id ? "spec" : "document",
      document.id === view.plan.spec_document_id ? "Primary spec" : null,
    ),
  );
  if (!current.omitted && work < RELATIONSHIP_WORK && edges.size < EDGE_LIMIT)
    ["membership", "document", "spec"].forEach((kind) => groups.delete(kind));
  if (request.relationship) {
    const connected = new Set<string>();
    for (const [key, edge] of edges) {
      if (edge.kind !== request.relationship) edges.delete(key);
      else {
        connected.add(edge.source);
        connected.add(edge.target);
      }
    }
    for (const id of nodes.keys()) if (!connected.has(id)) nodes.delete(id);
  }
  if (current.omitted) groups.add("Plan member window");
  if (matches?.nextCursor) groups.add("Plan filter window");
  return {
    windowCursor: request.cursor,
    ticketMetadata: Object.fromEntries(
      members.map((ticket) => [ticket.id, ticket]),
    ),
    structuralPlans: [planNode],
    planMembership: Object.fromEntries(
      ids.filter((target) => target !== id).map((target) => [target, [id]]),
    ),
    planCounts: { [id]: view.counts },
    availability: Object.fromEntries(
      members.map((ticket) => [ticket.id, ticket.availability]),
    ),
    nodes: [...nodes.values()],
    edges: [...edges.values()],
    node_tags: tags,
    omitted: groups.size > 0,
    omitted_groups: [...groups],
    next_cursor: matches?.nextCursor
      ? cursor({ ...state, filterCursor: matches.nextCursor })
      : current.omitted
        ? cursor({
            ...state,
            memberOffset: current.offset + current.limit,
            filterCursor: null,
          })
        : null,
    total: nodes.size,
    partialTotal: current.omitted || !!matches?.nextCursor,
  };
}

/** Bounded Plan islands and workspace candidates; membership never depends on edge caps. */
export async function workspacePlanIslands(
  request: WorkspaceGraphRequest,
): Promise<PlanIslandGraph> {
  const state = continuation(request.cursor);
  const [page, planPage] = await Promise.all([
    client.workspaceGraph({
      ...request,
      cursor: state.workspaceCursor,
      // Refresh every identity in the current bounded window, including the
      // workspace candidates outside its Plan member slice.
      ...(request.hydrate_only && { node_limit: NODE_LIMIT }),
      visible_ids: request.visible_ids.slice(
        0,
        request.hydrate_only ? NODE_LIMIT : 100,
      ),
    }),
    client.listPlans(PLAN_WINDOW + 1, state.planOffset),
  ]);
  const plans = planPage.slice(0, PLAN_WINDOW);
  const limit = Math.max(
    1,
    Math.floor(
      (ISLAND_IDENTITIES - plans.length) / Math.max(1, plans.length) / 2,
    ),
  );
  const sources = await Promise.all(
    plans.map((plan) => planSource(plan.id, limit, state.memberOffset)),
  );
  const matches = plans.length ? await filterMatches(request) : null;
  const islands = await Promise.all(
    plans.map((plan, index) =>
      planWorkspaceGraph(plan.id, request, sources[index], matches),
    ),
  );
  const nodes = new Map(
    islands.flatMap((island) => island.nodes).map((node) => [node.id, node]),
  );
  const groups = new Set([
    ...page.omitted_groups,
    ...islands.flatMap((island) => island.omitted_groups),
  ]);
  // The backend cursor advances past a whole candidate page. Keep its raw
  // position until every candidate fits; duplicates and island members still
  // consume their page positions, even when they add no drawn identity.
  let workspaceOffset = request.hydrate_only ? 0 : state.workspaceOffset;
  while (workspaceOffset < page.nodes.length) {
    const node = page.nodes[workspaceOffset]!;
    if (nodes.size >= NODE_LIMIT && !nodes.has(node.id)) break;
    nodes.set(node.id, node);
    workspaceOffset++;
  }
  const moreCandidates =
    !request.hydrate_only && workspaceOffset < page.nodes.length;
  if (moreCandidates) groups.add("Workspace node window");
  const membership: Record<string, string[]> = {};
  const availability: Record<string, string | null> = {};
  for (const island of islands) {
    for (const [id, owners] of Object.entries(island.planMembership))
      membership[id] = [...new Set([...(membership[id] ?? []), ...owners])];
    Object.assign(availability, island.availability);
  }
  const allMembershipLoaded =
    planPage.length <= PLAN_WINDOW &&
    state.planOffset === 0 &&
    state.memberOffset === 0 &&
    !sources.some((source) => source.omitted);
  const ticketMetadata = Object.assign(
    {},
    ...islands.map((island) => island.ticketMetadata),
  ) as Record<string, TicketMetadata>;
  const unknownIds = page.nodes
    .filter((node) => node.kind === "ticket" && !ticketMetadata[node.id])
    .slice(0, 50)
    .map((node) => node.id);
  if (unknownIds.length) {
    const metadata = await client.findTicketMetadata(
      {
        query: "",
        project: null,
        unlinked: false,
        plan: null,
        status: null,
        tags: [],
        availability: null,
        family: null,
        limit: 50,
        offset: 0,
      },
      unknownIds,
    );
    for (const ticket of metadata.items) {
      ticketMetadata[ticket.id] = ticket;
      membership[ticket.id] = ticket.plan_id ? [ticket.plan_id] : [];
      availability[ticket.id] = ticket.availability;
    }
  }
  if (allMembershipLoaded)
    for (const node of nodes.values())
      if (node.kind !== "ticket") membership[node.id] ??= [];
  const structural = new Map(
    [
      ...page.nodes.filter((node) => node.kind === "plan"),
      ...islands.flatMap((island) => island.structuralPlans),
    ].map((node) => [node.id, node]),
  );
  const outside = [...new Set(Object.values(membership).flat())]
    .filter((id) => !structural.has(id))
    .slice(0, 50);
  if (outside.length) {
    const metadata = await client.workspaceGraph({
      ...request,
      kind: "plan",
      relationship: null,
      visible_ids: outside,
      cursor: null,
      hydrate_only: true,
    });
    metadata.nodes.forEach((node) => structural.set(node.id, node));
  }
  const edges = new Map<string, WorkspaceGraph["edges"][number]>();
  let work = 0;
  const join = (edge: WorkspaceGraph["edges"][number]) => {
    if (++work > RELATIONSHIP_WORK || edges.size >= EDGE_LIMIT) {
      groups.add("Plan relationship budget");
      return;
    }
    if (
      nodes.has(edge.source) &&
      nodes.has(edge.target) &&
      (!request.relationship || request.relationship === edge.kind)
    )
      edges.set(`${edge.source}:${edge.kind}:${edge.target}`, edge);
  };
  const joinPage = (values: WorkspaceGraph["edges"]) => {
    for (const edge of values) {
      if (work >= RELATIONSHIP_WORK) {
        groups.add("Plan relationship budget");
        break;
      }
      join(edge);
    }
  };
  for (const island of islands) joinPage(island.edges);
  joinPage(page.edges);
  // The workspace page already joins its own candidates and visible IDs.
  // Only separately hydrated Plan islands need a cross-island join.
  if (nodes.size && islands.length) {
    const connections = await client.workspaceGraph({
      ...request,
      visible_ids: [...nodes.keys()],
      cursor: null,
      hydrate_only: true,
      node_limit: NODE_LIMIT,
      edge_limit: EDGE_LIMIT,
    });
    joinPage(connections.edges);
    connections.omitted_groups.forEach((group) => groups.add(group));
  }
  const moreMembers = sources.some((source) => source.omitted);
  const morePlans = planPage.length > PLAN_WINDOW;
  if (morePlans || state.planOffset > 0) groups.add("Plan island window");
  const next =
    matches?.nextCursor && plans.length
      ? cursor({ ...state, filterCursor: matches.nextCursor })
      : moreCandidates
        ? cursor({ ...state, workspaceOffset })
        : moreMembers
          ? cursor({
              ...state,
              memberOffset: state.memberOffset + limit,
              filterCursor: null,
              workspaceCursor: page.next_cursor,
              workspaceOffset: 0,
            })
          : morePlans
            ? cursor({
                planOffset: state.planOffset + PLAN_WINDOW,
                memberOffset: 0,
                filterCursor: null,
                workspaceCursor: page.next_cursor,
                workspaceOffset: 0,
              })
            : page.next_cursor
              ? cursor({
                  planOffset: state.planOffset + plans.length,
                  memberOffset: 0,
                  filterCursor: null,
                  workspaceCursor: page.next_cursor,
                  workspaceOffset: 0,
                })
              : null;
  return {
    ...page,
    windowCursor: request.cursor,
    ticketMetadata,
    nodes: [...nodes.values()],
    edges: [...edges.values()],
    structuralPlans: [...structural.values()],
    planMembership: membership,
    planCounts: Object.assign(
      {},
      ...islands.map((island) => island.planCounts),
    ),
    availability,
    node_tags: Object.assign(
      {},
      page.node_tags,
      ...islands.map((island) => island.node_tags),
    ),
    omitted: page.omitted || groups.size > 0,
    omitted_groups: [...groups],
    next_cursor: next,
  };
}
