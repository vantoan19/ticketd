// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { client, type WorkspaceGraphRequest } from "@/lib/api/client";
import { plansClient } from "@/lib/api/plans";
import { WorkspaceGraph } from "./WorkspaceGraph";

afterEach(cleanup);

vi.mock("./ContextGraphCanvas", () => ({
  ContextGraphCanvas: ({
    edges,
    nodes,
    notice,
    footnote,
    onSelect,
  }: {
    edges: { label?: string }[];
    nodes: { id: string; label: string }[];
    onSelect: (id: string) => void;
    notice?: import("react").ReactNode;
    footnote?: import("react").ReactNode;
  }) => (
    <div data-testid="canvas">
      {nodes.map((node) => (
        <button
          key={node.id}
          data-card={node.id}
          onClick={() => onSelect(node.id)}
        >
          {node.label.replace(/^[^:]+: /, "")}
        </button>
      ))}
      {edges.map((edge, index) => (
        <span key={index}>{edge.label}</span>
      ))}
      {notice}
      <p>{footnote}</p>
    </div>
  ),
}));
vi.mock("@xyflow/react", () => ({
  ReactFlow: () => <div>Canvas</div>,
  Background: () => null,
  BackgroundVariant: { Dots: "dots" },
  Controls: () => null,
  MarkerType: { ArrowClosed: "arrowclosed" },
}));
vi.mock("@/lib/api/plans", () => ({
  plansClient: {
    show: vi.fn(),
  },
}));
vi.mock("@/lib/api/client", () => ({
  client: {
    workspaceGraph: vi.fn(),
    listPlans: vi.fn().mockResolvedValue([]),
    findTicketMetadata: vi.fn(async (_filter, ids: string[]) => ({
      items: ids.map((id) => ({
        id,
        reference: id === "one" ? "T-KQ1" : "T-KQ2",
        title: id === "one" ? "First" : "Second",
        status: "Todo",
        trashed: false,
        project_id: null,
        plan_id: null,
        availability: "Ready",
        updated_at: "2026-11-06T00:00:00Z",
      })),
      omitted: false,
    })),
  },
}));

test("filters workspace results and focuses a selected item deliberately", async () => {
  vi.mocked(client.workspaceGraph).mockResolvedValue({
    node_tags: {},
    total: 1,
    nodes: [
      {
        id: "doc",
        kind: "document",
        label: "Discovery",
        state: null,
        trashed: false,
        activity_detail: false,
      },
    ],
    edges: [],
    connection_counts: { doc: 2 },
    next_cursor: null,
    omitted: false,
    omitted_groups: [],
  });
  const focus = vi.fn();
  render(
    <WorkspaceGraph
      active
      revision={0}
      onBack={vi.fn()}
      onFocus={focus}
      onOpen={vi.fn()}
    />,
  );
  fireEvent.click(
    (await screen.findAllByRole("button", { name: "Discovery" })).at(-1)!,
  );
  fireEvent.click(screen.getByRole("button", { name: "Center here" }));
  expect(focus).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Filter" }));
  fireEvent.change(screen.getByLabelText("Search"), {
    target: { value: "needle" },
  });
  await waitFor(() =>
    expect(client.workspaceGraph).toHaveBeenCalledWith(
      expect.objectContaining({ search: "needle" }),
    ),
  );
});

test("expands omitted connections while retaining the selected item", async () => {
  vi.mocked(client.workspaceGraph).mockResolvedValue({
    node_tags: {},
    total: 1,
    nodes: [
      {
        id: "one",
        kind: "ticket",
        label: "T-KQ1 · First",
        state: "Todo",
        trashed: false,
        activity_detail: false,
      },
    ],
    edges: [],
    connection_counts: { one: 3 },
    next_cursor: null,
    omitted: true,
    omitted_groups: ["blocks"],
  });
  render(
    <WorkspaceGraph
      active
      revision={0}
      onBack={vi.fn()}
      onFocus={vi.fn()}
      onOpen={vi.fn()}
    />,
  );
  fireEvent.click(
    (await screen.findAllByRole("button", { name: "T-KQ1 · First" })).at(-1)!,
  );
  fireEvent.click(
    screen.getByRole("button", { name: "Show more connections" }),
  );
  await waitFor(() =>
    expect(client.workspaceGraph).toHaveBeenCalledWith(
      expect.objectContaining({ adjacency_limit: 6 }),
    ),
  );
  expect(screen.getByRole("button", { name: "Center here" })).toBeTruthy();
});

test("connects visible items across candidate pages", async () => {
  const first = {
    id: "one",
    kind: "ticket" as const,
    label: "T-KQ1 · First",
    state: null,
    trashed: false,
    activity_detail: false,
  };
  const second = {
    id: "two",
    kind: "ticket" as const,
    label: "T-KQ2 · Second",
    state: null,
    trashed: false,
    activity_detail: false,
  };
  vi.mocked(client.workspaceGraph)
    .mockReset()
    .mockResolvedValueOnce({
      node_tags: {},
      total: 1,
      nodes: [first],
      edges: [],
      next_cursor: "cursor",
      omitted: true,
      omitted_groups: [],
    })
    .mockResolvedValueOnce({
      node_tags: {},
      total: 1,
      nodes: [first, second],
      edges: [
        { source: "one", target: "two", kind: "blocks", explanation: null },
      ],
      next_cursor: null,
      omitted: false,
      omitted_groups: [],
    });
  render(
    <WorkspaceGraph
      active
      revision={0}
      onBack={vi.fn()}
      onFocus={vi.fn()}
      onOpen={vi.fn()}
    />,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Load more" }));
  await waitFor(() =>
    expect(client.workspaceGraph).toHaveBeenCalledWith(
      expect.objectContaining({ cursor: "cursor", visible_ids: ["one"] }),
    ),
  );
  expect((await screen.findAllByText("blocks")).length).toBeGreaterThan(0);
});

test("a filter with no matches says so and can be cleared", async () => {
  vi.mocked(client.workspaceGraph).mockReset().mockResolvedValue({
    node_tags: {},
    total: 0,
    nodes: [],
    edges: [],
    next_cursor: null,
    omitted: false,
    omitted_groups: [],
  });
  render(
    <WorkspaceGraph
      active
      revision={0}
      onBack={vi.fn()}
      onFocus={vi.fn()}
      onOpen={vi.fn()}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Filter" }));
  fireEvent.change(await screen.findByLabelText("Search"), {
    target: { value: "zzz" },
  });
  expect(await screen.findByText(/No items match these filters/)).toBeTruthy();
  fireEvent.click(screen.getAllByRole("button", { name: "Clear filters" })[0]!);
  expect((screen.getByLabelText("Search") as HTMLInputElement).value).toBe("");
});

const nodeOf = (id: string, label: string, trashed = false) => ({
  id,
  kind: "ticket" as const,
  label,
  state: null,
  trashed,
  activity_detail: false,
});
const graphOf = (
  nodes: ReturnType<typeof nodeOf>[],
  next_cursor: string | null,
) => ({
  node_tags: {},
  total: nodes.length,
  nodes,
  edges: [],
  next_cursor,
  omitted: next_cursor !== null,
  omitted_groups: [],
});

test("a slow refresh does not erase pages loaded after it started", async () => {
  const first = nodeOf("one", "T-KQ1 · First");
  const second = nodeOf("two", "T-KQ2 · Second");
  let releaseHydrate: (value: ReturnType<typeof graphOf>) => void = () => {};
  vi.mocked(client.workspaceGraph)
    .mockReset()
    .mockImplementation((request) => {
      if (request.hydrate_only && request.visible_ids.length === 1)
        return new Promise((resolve) => {
          releaseHydrate = resolve;
        });
      if (request.hydrate_only)
        return Promise.resolve(graphOf([first, second], null));
      if (request.cursor)
        return Promise.resolve(graphOf([first, second], null));
      return Promise.resolve(graphOf([first], "cursor"));
    });
  const props = {
    active: true,
    onBack: vi.fn(),
    onFocus: vi.fn(),
    onOpen: vi.fn(),
  };
  const { rerender } = render(<WorkspaceGraph {...props} revision={0} />);
  (await screen.findAllByRole("button", { name: "T-KQ1 · First" })).at(-1)!;
  rerender(<WorkspaceGraph {...props} revision={1} />);
  // Answer the slow refresh the moment page two reaches the DOM, before React's
  // passive effects run, which is the earliest a real response could land.
  const answered = new Promise<void>((resolve) => {
    const observer = new MutationObserver(() => {
      if (!screen.queryAllByRole("button", { name: "T-KQ2 · Second" }).length)
        return;
      observer.disconnect();
      releaseHydrate(graphOf([first], "cursor"));
      resolve();
    });
    observer.observe(document.body, { childList: true, subtree: true });
  });
  fireEvent.click(screen.getByRole("button", { name: "Load more" }));
  await answered;
  await waitFor(() =>
    expect(client.workspaceGraph).toHaveBeenCalledWith(
      expect.objectContaining({
        hydrate_only: true,
        visible_ids: ["one", "two"],
      }),
    ),
  );
  expect(
    screen.getAllByRole("button", { name: "T-KQ2 · Second" }).length,
  ).toBeGreaterThan(0);
  expect(screen.queryByRole("button", { name: "Load more" })).toBeNull();
});

test("marks items in the Trash", async () => {
  vi.mocked(client.workspaceGraph)
    .mockReset()
    .mockResolvedValue(graphOf([nodeOf("one", "T-KQ1 · Old", true)], null));
  render(
    <WorkspaceGraph
      active
      revision={0}
      onBack={vi.fn()}
      onFocus={vi.fn()}
      onOpen={vi.fn()}
    />,
  );
  expect(
    await screen.findByRole("button", { name: "T-KQ1 · Old (Trash)" }),
  ).toBeTruthy();
});

test("a crowded workspace opens Graph with every loaded item", async () => {
  vi.mocked(client.workspaceGraph).mockResolvedValue({
    node_tags: {},
    connection_counts: { n0: 49 },
    total: 13,
    nodes: Array.from({ length: 13 }, (_, i) => ({
      id: `n${i}`,
      kind: "document" as const,
      label: `Doc ${i}`,
      state: null,
      trashed: false,
      activity_detail: false,
    })),
    edges: [],
    next_cursor: null,
    omitted: false,
    omitted_groups: [],
  });
  render(
    <WorkspaceGraph
      active
      revision={0}
      onBack={vi.fn()}
      onFocus={vi.fn()}
      onOpen={vi.fn()}
    />,
  );
  await screen.findByRole("button", { name: "Doc 0" });
  expect(
    screen.getByRole("radio", { name: "Graph" }).getAttribute("aria-checked"),
  ).toBe("true");
  expect(
    screen.getByTestId("canvas").querySelectorAll("[data-card]"),
  ).toHaveLength(13);
  expect(screen.getByRole("radio", { name: "List" })).toBeTruthy();
  fireEvent.click(screen.getByRole("radio", { name: "List" }));
  fireEvent.click(screen.getByRole("button", { name: "Doc 0" }));
  expect(screen.getByText(/49 connections in total/)).toBeTruthy();
});

test("items with no relationship remain available on the canvas", async () => {
  vi.mocked(client.workspaceGraph)
    .mockReset()
    .mockResolvedValue(graphOf([nodeOf("lone", "T-KQ4 · Dark mode")], null));
  render(
    <WorkspaceGraph
      active
      revision={0}
      onBack={vi.fn()}
      onFocus={vi.fn()}
      onOpen={vi.fn()}
    />,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "T-KQ4 · Dark mode" }),
  );
  expect(screen.getByRole("button", { name: "Open T-KQ4" })).toBeTruthy();
});

test("an item created while the graph is open is added, not left counted but unseen", async () => {
  const first = nodeOf("one", "T-KQ1 · First");
  const created = nodeOf("new", "Untitled");
  vi.mocked(client.workspaceGraph)
    .mockReset()
    .mockImplementation((request) => {
      // Hydration only refreshes the shown items, but the total already counts the new one.
      if (request.hydrate_only)
        return Promise.resolve({ ...graphOf([first], null), total: 2 });
      if (request.visible_ids.length)
        return Promise.resolve(graphOf([first, created], null));
      return Promise.resolve(graphOf([first], null));
    });
  const props = {
    active: true,
    onBack: vi.fn(),
    onFocus: vi.fn(),
    onOpen: vi.fn(),
  };
  const { rerender } = render(<WorkspaceGraph {...props} revision={0} />);
  await screen.findByText("1 item · 0 connections");
  rerender(<WorkspaceGraph {...props} revision={1} />);
  await screen.findByText("2 items · 0 connections");
  expect(screen.getByRole("button", { name: "Untitled" })).toBeTruthy();
});

test("a selected ticket offers Open and, with connections, Center here", async () => {
  vi.mocked(client.workspaceGraph).mockResolvedValue({
    node_tags: {},
    total: 1,
    nodes: [
      {
        id: "one",
        kind: "ticket",
        label: "T-KQ1 · First",
        state: "Todo",
        trashed: false,
        activity_detail: false,
      },
    ],
    edges: [],
    connection_counts: { one: 1 },
    next_cursor: null,
    omitted: false,
    omitted_groups: [],
  });
  const open = vi.fn();
  const focus = vi.fn();
  render(
    <WorkspaceGraph
      active
      revision={0}
      onBack={vi.fn()}
      onFocus={focus}
      onOpen={open}
    />,
  );
  fireEvent.click(
    (await screen.findAllByRole("button", { name: "T-KQ1 · First" })).at(-1)!,
  );
  fireEvent.click(screen.getByRole("button", { name: "Open T-KQ1" }));
  expect(open).toHaveBeenCalledWith(expect.objectContaining({ id: "one" }));
  fireEvent.click(screen.getByRole("button", { name: "Center here" }));
  expect(focus).not.toHaveBeenCalled();
});

test("Loading workspace graph waits 300 ms before appearing", () => {
  vi.useFakeTimers();
  try {
    vi.mocked(client.workspaceGraph).mockImplementation(
      () => new Promise(() => {}),
    );
    render(
      <WorkspaceGraph
        active
        revision={0}
        onBack={vi.fn()}
        onFocus={vi.fn()}
        onOpen={vi.fn()}
      />,
    );
    act(() => void vi.advanceTimersByTime(299));
    expect(screen.queryByText("Loading workspace graph…")).toBeNull();
    act(() => void vi.advanceTimersByTime(1));
    expect(screen.getByText("Loading workspace graph…")).toBeTruthy();
  } finally {
    vi.useRealTimers();
  }
});

type FakePlan = {
  id: string;
  name: string;
  archived: boolean;
  spec_document_id: string | null;
  memberIds: string[];
};

type FakeEdge = {
  source: string;
  target: string;
  kind: "blocks" | "related" | "membership";
  explanation: string | null;
};

function installStrictGraphBackend({
  plans,
  orderedIds,
  edges = [],
  onWorkspaceGraph,
}: {
  plans: FakePlan[];
  orderedIds: string[];
  edges?: FakeEdge[];
  onWorkspaceGraph?: (request: WorkspaceGraphRequest) => void;
}) {
  const planById = new Map(plans.map((plan) => [plan.id, plan]));
  const planOfMember = new Map<string, string>();
  for (const plan of plans) {
    for (const memberId of plan.memberIds) planOfMember.set(memberId, plan.id);
  }
  const nodesById = new Map<
    string,
    {
      id: string;
      kind: "plan" | "ticket";
      label: string;
      state: string | null;
      trashed: boolean;
      activity_detail: boolean;
    }
  >();
  for (const plan of plans) {
    nodesById.set(plan.id, {
      id: plan.id,
      kind: "plan",
      label: plan.name,
      state: plan.archived ? "Archived" : "Active",
      trashed: false,
      activity_detail: false,
    });
  }
  for (const id of orderedIds) {
    if (!nodesById.has(id)) {
      nodesById.set(id, {
        id,
        kind: "ticket",
        label: `T-${id.toUpperCase()} · Item ${id}`,
        state: "Todo",
        trashed: false,
        activity_detail: false,
      });
    }
  }
  const ticketMetadataOf = (id: string) => ({
    id,
    reference: `T-${id.toUpperCase()}`,
    title: `Item ${id}`,
    status: "Todo" as const,
    trashed: false,
    project_id: null,
    plan_id: planOfMember.get(id) ?? null,
    availability: "Ready" as const,
  });
  const previousWorkspaceGraph =
    vi.mocked(client.workspaceGraph).getMockImplementation() ?? undefined;
  const previousListPlans =
    vi.mocked(client.listPlans).getMockImplementation() ?? undefined;
  const previousFindTicketMetadata =
    vi.mocked(client.findTicketMetadata).getMockImplementation() ?? undefined;
  const previousShowPlan =
    vi.mocked(plansClient.show).getMockImplementation() ?? undefined;
  const seenWorkspaceRequests: WorkspaceGraphRequest[] = [];

  vi.mocked(client.workspaceGraph).mockImplementation(async (request) => {
    seenWorkspaceRequests.push(request);
    onWorkspaceGraph?.(request);
    if (request.cursor && !request.cursor.includes("|")) {
      throw new Error(
        "invalid cursor; pass a next_cursor returned by a previous page",
      );
    }
    const nodeLimit = request.hydrate_only
      ? Math.max(1, Math.min(250, request.node_limit ?? 100))
      : 100;
    const ids = new Set(request.visible_ids.slice(0, nodeLimit));
    const remaining = Math.min(50, Math.max(0, nodeLimit - ids.size));
    let more = false;
    let nextCursor: string | null = null;
    if (!request.hydrate_only) {
      let start = 0;
      if (request.cursor) {
        const afterId = request.cursor.split("|")[1] ?? "";
        const found = orderedIds.indexOf(afterId);
        start = found >= 0 ? found + 1 : 0;
      }
      const slice = orderedIds.slice(start, start + remaining + 1);
      more = slice.length > remaining;
      const candidates = slice.slice(0, remaining);
      nextCursor = more
        ? candidates.length
          ? `2026-12-26T00:00:00Z|${candidates.at(-1)!}`
          : request.cursor
        : null;
      candidates.forEach((id) => ids.add(id));
    }
    const nodes = [...ids].flatMap((id) => {
      const node = nodesById.get(id);
      return node ? [node] : [];
    });
    const nodeIds = new Set(nodes.map((node) => node.id));
    return {
      node_tags: {},
      connection_counts: {},
      total: orderedIds.length,
      nodes,
      edges: edges.filter(
        (edge) => nodeIds.has(edge.source) && nodeIds.has(edge.target),
      ),
      next_cursor: nextCursor,
      omitted: more || request.visible_ids.length > nodeLimit,
      omitted_groups: [],
    };
  });
  vi.mocked(client.listPlans).mockImplementation(async (limit, offset = 0) =>
    plans
      .slice(offset, limit === undefined ? undefined : offset + limit)
      .map((plan) => ({
        id: plan.id,
        name: plan.name,
        archived: plan.archived,
        purpose: "",
      })),
  );
  vi.mocked(plansClient.show).mockImplementation(async (id) => {
    const plan = planById.get(id);
    if (!plan) throw new Error(`missing plan ${id}`);
    const { memberIds, ...summary } = plan;
    return {
      plan: { ...summary, purpose: "" },
      counts: {
        todo: memberIds.length,
        in_progress: 0,
        in_review: 0,
        done: 0,
        canceled: 0,
        duplicate: 0,
      },
      documents: [],
      latest_updates: {},
      status_since: {},
      pull_request: null,
      work: null,
      work_summary: null,
      members: [],
    };
  });
  vi.mocked(client.findTicketMetadata).mockImplementation(
    async (filter, ids) => {
      if (ids?.length) {
        return {
          items: ids.map(ticketMetadataOf),
          omitted: false,
        };
      }
      const plan = filter.plan ? planById.get(filter.plan) : undefined;
      if (!plan) return { items: [], omitted: false };
      const slice = plan.memberIds.slice(
        filter.offset,
        filter.offset + filter.limit,
      );
      return { items: slice.map(ticketMetadataOf), omitted: false };
    },
  );

  return {
    seenWorkspaceRequests,
    restore() {
      vi.mocked(client.workspaceGraph).mockReset();
      if (previousWorkspaceGraph) {
        vi.mocked(client.workspaceGraph).mockImplementation(
          previousWorkspaceGraph,
        );
      }
      vi.mocked(client.listPlans).mockReset();
      if (previousListPlans) {
        vi.mocked(client.listPlans).mockImplementation(previousListPlans);
      }
      vi.mocked(client.findTicketMetadata).mockReset();
      if (previousFindTicketMetadata) {
        vi.mocked(client.findTicketMetadata).mockImplementation(
          previousFindTicketMetadata,
        );
      }
      vi.mocked(plansClient.show).mockReset();
      if (previousShowPlan) {
        vi.mocked(plansClient.show).mockImplementation(previousShowPlan);
      }
    },
  };
}

function visibleCardIds() {
  return [...document.querySelectorAll("[data-card]")].map(
    (element) => element.getAttribute("data-card") ?? "",
  );
}

function headerCounts() {
  const text = document.querySelector('[data-slot="count"]')?.textContent ?? "";
  const match = text.match(/(\d+)\s+items?\s*·\s*(\d+)\s+connections?/);
  if (!match) throw new Error(`unexpected header count: ${text}`);
  return { items: Number(match[1]), connections: Number(match[2]) };
}

test("reaches every item without errors or lost items across more than 1,000 items with Plans", async () => {
  const plans: FakePlan[] = Array.from({ length: 9 }, (_, index) => {
    const count = index === 0 ? 130 : 15;
    return {
      id: `plan-${index + 1}`,
      name: `Plan ${index + 1}`,
      archived: false,
      spec_document_id: null,
      memberIds: Array.from(
        { length: count },
        (_, member) => `p${index + 1}-m${member + 1}`,
      ),
    };
  });
  const planMemberIds = plans.flatMap((plan) => plan.memberIds);
  const planNodeIds = plans.map((plan) => plan.id);
  const looseIds = Array.from(
    { length: 1005 - planNodeIds.length - planMemberIds.length },
    (_, index) => `loose-${index + 1}`,
  );
  const orderedIds = [...planMemberIds, ...planNodeIds, ...looseIds];
  expect(orderedIds).toHaveLength(1005);
  const backend = installStrictGraphBackend({
    plans,
    orderedIds,
    edges: [
      {
        source: "p1-m1",
        target: "p1-m2",
        kind: "blocks",
        explanation: null,
      },
    ],
  });
  try {
    render(
      <WorkspaceGraph
        active
        revision={0}
        onBack={vi.fn()}
        onFocus={vi.fn()}
        onOpen={vi.fn()}
      />,
    );
    await screen.findByText(/^\d+ items · \d+ connections$/);
    expect(screen.queryByRole("alert")).toBeNull();
    let seenCards = new Set(visibleCardIds());
    let seenCounts = headerCounts();
    let seenBlocksEdges = screen.queryAllByText("blocks").length;
    expect(seenCards.size).toBeGreaterThan(0);
    expect(seenBlocksEdges).toBe(1);
    let clicks = 0;
    while (screen.queryByRole("button", { name: "Load more" })) {
      clicks += 1;
      expect(clicks).toBeLessThanOrEqual(40);
      const beforeCards = new Set(seenCards);
      const beforeCounts = seenCounts;
      const beforeBlocksEdges = seenBlocksEdges;
      fireEvent.click(screen.getByRole("button", { name: "Load more" }));
      await waitFor(() => {
        expect(screen.queryByRole("alert")).toBeNull();
        const loadMore = screen.queryByRole("button", { name: "Load more" });
        expect(!loadMore || !loadMore.hasAttribute("disabled")).toBe(true);
      });
      const currentCards = visibleCardIds();
      const currentCounts = headerCounts();
      expect(currentCards.length).toBe(new Set(currentCards).size);
      for (const id of beforeCards) expect(currentCards).toContain(id);
      const currentBlocksEdges = screen.queryAllByText("blocks").length;
      expect(currentBlocksEdges).toBeGreaterThanOrEqual(beforeBlocksEdges);
      expect(currentCounts.items).toBeGreaterThanOrEqual(beforeCounts.items);
      expect(currentCounts.connections).toBeGreaterThanOrEqual(
        beforeCounts.connections,
      );
      const addedItem = currentCounts.items > beforeCounts.items;
      const addedConnection =
        currentCounts.connections > beforeCounts.connections;
      expect(addedItem || addedConnection).toBe(true);
      seenCards = new Set(currentCards);
      seenCounts = currentCounts;
      seenBlocksEdges = currentBlocksEdges;
    }
    expect(clicks).toBeGreaterThanOrEqual(3);
    expect(seenCards.size).toBe(1005 - plans.length);
    expect(screen.getByText(/1005 items ·/)).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  } finally {
    backend.restore();
  }
});

test("advances past a raw candidate page containing only already-seen Plan members", async () => {
  const memberIds = Array.from({ length: 110 }, (_, index) => `m-${index + 1}`);
  const plans: FakePlan[] = [
    {
      id: "plan-only",
      name: "Big Plan",
      archived: false,
      spec_document_id: null,
      memberIds,
    },
  ];
  const orderedIds = [...memberIds, "loose-1", "loose-2", "plan-only"];
  const backend = installStrictGraphBackend({ plans, orderedIds });
  try {
    render(
      <WorkspaceGraph
        active
        revision={0}
        onBack={vi.fn()}
        onFocus={vi.fn()}
        onOpen={vi.fn()}
      />,
    );
    await screen.findByText(/111 items ·/);
    const beforeCards = new Set(visibleCardIds());
    expect(beforeCards.size).toBe(110);
    fireEvent.click(screen.getByRole("button", { name: "Load more" }));
    await waitFor(() =>
      expect(screen.queryByRole("button", { name: "Load more" })).toBeNull(),
    );
    expect(screen.queryByRole("alert")).toBeNull();
    const afterCards = visibleCardIds();
    for (const id of beforeCards) expect(afterCards).toContain(id);
    expect(afterCards).toContain("loose-1");
    expect(afterCards).toContain("loose-2");
    expect(screen.getByText(/113 items ·/)).toBeTruthy();
  } finally {
    backend.restore();
  }
});

test("pages a Plan-only graph across three pages without invalid cursor errors", async () => {
  const memberIds = Array.from(
    { length: 250 },
    (_, index) => `pm-${index + 1}`,
  );
  const plans: FakePlan[] = [
    {
      id: "plan-paged",
      name: "Paged Plan",
      archived: false,
      spec_document_id: null,
      memberIds,
    },
  ];
  const backend = installStrictGraphBackend({
    plans,
    orderedIds: ["plan-paged", ...memberIds],
  });
  try {
    render(
      <WorkspaceGraph
        planId="plan-paged"
        active
        revision={0}
        onBack={vi.fn()}
        onFocus={vi.fn()}
        onOpen={vi.fn()}
      />,
    );
    await screen.findByText(/120 items ·/);
    expect(visibleCardIds()).toContain("pm-1");
    fireEvent.click(screen.getByRole("button", { name: "Load more" }));
    await waitFor(() => expect(visibleCardIds()).toContain("pm-120"));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(visibleCardIds()).not.toContain("pm-1");
    fireEvent.click(screen.getByRole("button", { name: "Load more" }));
    await waitFor(() => expect(visibleCardIds()).toContain("pm-239"));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByText(/13 items ·/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Load more" })).toBeNull();
  } finally {
    backend.restore();
  }
});

test("pages a Workspace without Plans across three pages and skips filterMatches", async () => {
  const orderedIds = Array.from(
    { length: 115 },
    (_, index) => `solo-${index + 1}`,
  );
  const backend = installStrictGraphBackend({ plans: [], orderedIds });
  try {
    render(
      <WorkspaceGraph
        active
        revision={0}
        onBack={vi.fn()}
        onFocus={vi.fn()}
        onOpen={vi.fn()}
      />,
    );
    await screen.findByText(/50 items ·/);
    fireEvent.click(screen.getByRole("button", { name: "Filter" }));
    fireEvent.change(screen.getByLabelText("Search"), {
      target: { value: "solo" },
    });
    await waitFor(() =>
      expect(
        backend.seenWorkspaceRequests.some(
          (request) => request.search === "solo",
        ),
      ).toBe(true),
    );
    const searchCallsBeforeMore = backend.seenWorkspaceRequests.filter(
      (request) => request.search === "solo" && !request.hydrate_only,
    ).length;
    expect(searchCallsBeforeMore).toBe(1);
    fireEvent.click(screen.getByRole("button", { name: "Load more" }));
    await waitFor(() => expect(visibleCardIds()).toContain("solo-100"));
    expect(visibleCardIds()).toContain("solo-1");
    fireEvent.click(screen.getByRole("button", { name: "Load more" }));
    await waitFor(() => expect(visibleCardIds()).toContain("solo-115"));
    expect(visibleCardIds()).toContain("solo-1");
    expect(screen.getByText(/115 items ·/)).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByRole("button", { name: "Load more" })).toBeNull();
  } finally {
    backend.restore();
  }
});

test("retries cleanly after a real read failure on page 2", async () => {
  const memberIds = Array.from(
    { length: 130 },
    (_, index) => `rm-${index + 1}`,
  );
  const plans: FakePlan[] = [
    {
      id: "plan-retry",
      name: "Retry Plan",
      archived: false,
      spec_document_id: null,
      memberIds,
    },
  ];
  let failedOnce = false;
  const backend = installStrictGraphBackend({
    plans,
    orderedIds: [...memberIds, "plan-retry"],
    onWorkspaceGraph(request) {
      if (!failedOnce && request.cursor && !request.hydrate_only) {
        failedOnce = true;
        throw new Error("database busy");
      }
    },
  });
  try {
    render(
      <WorkspaceGraph
        active
        revision={0}
        onBack={vi.fn()}
        onFocus={vi.fn()}
        onOpen={vi.fn()}
      />,
    );
    await screen.findByText(/120 items ·/);
    const beforeCards = new Set(visibleCardIds());
    fireEvent.click(screen.getByRole("button", { name: "Load more" }));
    expect(
      await screen.findByText(/Couldn't show more of the graph/),
    ).toBeTruthy();
    expect(failedOnce).toBe(true);
    expect(
      backend.seenWorkspaceRequests.every(
        (request) => !request.cursor || request.cursor.includes("|"),
      ),
    ).toBe(true);
    expect(visibleCardIds()).toHaveLength(beforeCards.size);
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => {
      expect(screen.queryByRole("alert")).toBeNull();
      expect(visibleCardIds()).toContain("rm-130");
    });
    expect(visibleCardIds()).toContain("rm-1");
    expect(headerCounts().items).toBe(131);
    if (screen.queryByRole("button", { name: "Load more" })) {
      fireEvent.click(screen.getByRole("button", { name: "Load more" }));
      await waitFor(() =>
        expect(screen.queryByRole("button", { name: "Load more" })).toBeNull(),
      );
    }
    expect(screen.queryByRole("alert")).toBeNull();
    expect(headerCounts().items).toBe(131);
  } finally {
    backend.restore();
  }
});
