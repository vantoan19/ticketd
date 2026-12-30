import { useEffect, useMemo, useRef, useState } from "react";
import { type Viewport } from "@xyflow/react";
import { Unlink } from "@/lib/icons";
import { useSteady } from "@/lib/steady";
import "@xyflow/react/dist/style.css";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import {
  GraphNodeMenuRows,
  GraphPanel,
  GraphPanelActions,
  GraphPanelHead,
  GraphPanelSection,
} from "@/components/ui/graph-kit";
import { PaneHeader, ReturnCrumb } from "@/components/ui/list-header";
import { Pager } from "@/components/ui/pager";
import { Reference } from "@/components/ui/reference";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Switch } from "@/components/ui/switch";
import { DependencyView } from "@/features/tickets/DependencyGraph";
import { type ContextGraph as Graph, type Project } from "@/lib/api/client";
import type { FailureDescription } from "@/lib/api/describe-failure";
import type { Plan } from "@/lib/api/plans";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { skip, useRead } from "@/lib/workspace-reads";
import { contextGraphRead } from "./context-graph-read";
import { ContextGraphCanvas } from "./ContextGraphCanvas";
import type { Point } from "./context-layout";
import { layoutFailure } from "./graph-failure";
import {
  cardParts,
  flowEdges,
  kindNames,
  labelledConnections,
  MAP_LIMIT,
  nodeAriaLabel,
  nodeCopies,
  openLabel,
  passageBetween,
  opensAsMap,
  statusOf,
  stateLine,
} from "./graph-text";
import { KindIcon } from "./KindIcon";
import { GraphItemRow } from "./GraphItemRow";
import "./context-graph.css";

const GROUP_PAGE = 10;

type GraphNode = Graph["nodes"][number];

/**
 * The graph around one item (a ticket, Document or Plan): its connections as
 * a map or a list with the selection panel at the right, built from the
 * graph kit. For a ticket, "Dependencies" shows the tickets joined to it by
 * "blocks", with Ready and Blocked. Centring on another item keeps a way back.
 */
export function ContextGraph({
  active = true,
  origin,
  originLabel,
  dependencies: startWithDependencies = false,
  revision = 0,
  projects = [],
  plans = [],
  onBack,
  onOpen,
  onOpenTicket,
}: {
  active?: boolean;
  origin: string;
  /** What Back returns to once the history is empty; defaults to the item the graph was opened from. */
  originLabel?: string;
  /** Opens on the ticket's dependencies instead of all its connections. */
  dependencies?: boolean;
  revision?: number;
  projects?: Project[];
  plans?: Plan[];
  /** Gets the item the graph was opened from, so Back can return to it. */
  onBack: (origin: GraphNode | null) => void;
  onOpen: (node: GraphNode) => void;
  /** Opens a ticket named only by its reference (from the dependencies). */
  onOpenTicket?: (reference: string) => void;
}) {
  const changeVersion = useWorkspaceChange();
  const [center, setCenter] = useState(origin);
  const [selected, setSelected] = useState<string | null>(null);
  const [includeDetails, setIncludeDetails] = useState(false);
  const [dependencies, setDependencies] = useState(startWithDependencies);
  const [dependencyView, setDependencyView] = useState<"graph" | "list">(
    "graph",
  );
  const [dependencyCount, setDependencyCount] = useState<number | null>(null);
  const [expandedIds, setExpandedIds] = useState<string[]>([]);
  const [pages, setPages] = useState<
    { anchor: string; group: number; offset: number }[]
  >([]);
  const [positions, setPositions] = useState<Record<string, Point>>({});
  const [viewport, setViewport] = useState<Viewport>({ x: 0, y: 0, zoom: 1 });
  const [history, setHistory] = useState<
    {
      center: string;
      /** What Back names: the item that was centred when the view was left. */
      label: string;
      selected: string | null;
      includeDetails: boolean;
      dependencies: boolean;
      expandedIds: string[];
      pages: { anchor: string; group: number; offset: number }[];
      positions: Record<string, Point>;
      viewport: Viewport;
    }[]
  >([]);
  const [fit, setFit] = useState(true);
  // Set by Center: put this card in the middle of the view at the current zoom.
  const [centerOn, setCenterOn] = useState<string | null>(null);
  // Centering and going back unmount the control that had focus.
  const restoreFocus = useRef(false);
  const previewHeading = useRef<HTMLHeadingElement | null>(null);
  // The item this graph was opened from; centring elsewhere does not change it.
  const [originNode, setOriginNode] = useState<GraphNode | null>(null);
  // Bumped by Retry after a layout failure: a new canvas lays the graph out again.
  const [layoutRun, setLayoutRun] = useState(0);
  const [layoutError, setLayoutError] = useState<FailureDescription | null>(
    null,
  );
  const graphRead = useRead(
    contextGraphRead,
    center ? { center, includeDetails, expandedIds, pages } : skip,
    { active },
  );
  const graph = graphRead.value ?? null;
  const error = graphRead.failure;
  const [appliedGraph, setAppliedGraph] = useState<Graph | null>(null);
  if (graph && appliedGraph !== graph) {
    setAppliedGraph(graph);
    if (center === origin)
      setOriginNode(
        graph.nodes.find((node) => node.id === graph.center) ?? null,
      );
    // An expansion or page whose item is no longer shown has nothing to expand.
    const shown = new Set(graph.nodes.map((node) => node.id));
    setExpandedIds((ids) =>
      ids.every((id) => shown.has(id))
        ? ids
        : ids.filter((id) => shown.has(id)),
    );
    setPages((items) =>
      items.every((item) => shown.has(item.anchor))
        ? items
        : items.filter((item) => shown.has(item.anchor)),
    );
    setSelected((previous) =>
      previous && graph.nodes.some((node) => node.id === previous)
        ? previous
        : graph.center,
    );
  }
  useEffect(() => {
    if (graph && restoreFocus.current) {
      restoreFocus.current = false;
      previewHeading.current?.focus({ preventScroll: true });
    }
  }, [graph]);
  const nodeById = useMemo(
    () => new Map((graph?.nodes ?? []).map((node) => [node.id, node])),
    [graph],
  );
  const centerNode = graph ? nodeById.get(graph.center) : undefined;
  const centerLabel = centerNode?.label;
  function focus(id: string) {
    restoreFocus.current = true;
    setFit(false);
    setCenterOn(id);
    setHistory((entries) => [
      ...entries,
      {
        center,
        label:
          centerNode?.ticket_reference ??
          centerLabel ??
          (center === origin ? originLabel : undefined) ??
          "previous item",
        selected,
        includeDetails,
        dependencies,
        expandedIds,
        pages,
        positions,
        viewport,
      },
    ]);
    setExpandedIds([]);
    setPages([]);
    setPositions({});
    setSelected(id);
    setCenter(id);
  }
  function back() {
    const previous = history.at(-1);
    if (!previous) {
      onBack(originNode);
      return;
    }
    restoreFocus.current = true;
    // Back returns to the exact view that was left, not a fresh fit.
    setFit(false);
    setCenterOn(null);
    setHistory((entries) => entries.slice(0, -1));
    setExpandedIds(previous.expandedIds);
    setPages(previous.pages);
    setPositions(previous.positions);
    setSelected(previous.selected);
    setIncludeDetails(previous.includeDetails);
    setDependencies(previous.dependencies);
    setViewport(previous.viewport);
    setCenter(previous.center);
  }
  // The canvas routes from these inputs. A pan or selection does not change them.
  const graphNodes = graph?.nodes;
  const nodes = useMemo(
    () =>
      graphNodes && graphNodes.length > 1
        ? graphNodes.map((node) => {
            const card = cardParts(node);
            return {
              id: node.id,
              label: nodeAriaLabel(node),
              ...card,
              caption: node.kind === "ticket" ? stateLine(node) : card.caption,
              kind: node.kind,
              status: statusOf(node),
            };
          })
        : [],
    [graphNodes],
  );
  const graphEdges = graph?.edges;
  const edges = useMemo(() => flowEdges(graphEdges ?? []), [graphEdges]);
  const preview = selected ? nodeById.get(selected) : undefined;
  // A crowded neighbourhood opens as a grouped list; the map is one click away.
  // The choice holds for the whole graph session, whichever item is centred.
  const neighbours = graph ? graph.nodes.length - 1 : 0;
  const [mapChoice, setMapChoice] = useState<boolean | null>(null);
  const tooDense = neighbours > MAP_LIMIT;
  // The automatic map/list choice is made once per centre and kept, so expanding
  // (or coming Back to that centre) must not flip the view.
  const [autoChoices, setAutoChoices] = useState<Record<string, boolean>>({});
  if (graph && autoChoices[graph.center] === undefined)
    setAutoChoices((choices) => ({
      ...choices,
      [graph.center]: opensAsMap(neighbours, null),
    }));
  const showMap =
    neighbours <= MAP_LIMIT &&
    (mapChoice ??
      (graph ? autoChoices[graph.center] : undefined) ??
      opensAsMap(neighbours, null));
  const [shownPerKind, setShownPerKind] = useState<Record<string, number>>({});
  const hiddenDetails = !!graph?.hidden_details && !includeDetails;
  // Support connections stay hidden until update details are shown.
  const pending = (graph?.continuations ?? []).filter(
    (item) => !(item.kind === "support" && hiddenDetails),
  );
  const loadable = pending.filter((item) => item.next_offset !== null);
  const room = Math.max(0, 8 - expandedIds.length - pages.length);
  const reachedLimit =
    !!graph &&
    (graph.nodes.length >= graph.max_nodes ||
      graph.edges.length >= graph.max_edges);
  const moreExists = pending.length > 0;
  const canLoadMore = loadable.length > 0 && room > 0 && !reachedLimit;
  // Connected items group by how they connect, named from the centre's side
  // ("Blocked by", "In Plan"); items only reached through an expansion come last.
  const listGroups = useMemo(() => {
    if (!graph) return [];
    const groups = labelledConnections(graph.center, graph).map((row) => ({
      key: row.label,
      title: row.label,
      nodes: row.items.flatMap((item) => nodeById.get(item.id) ?? []),
    }));
    const direct = new Set(
      groups.flatMap((group) => group.nodes.map((n) => n.id)),
    );
    const further = graph.nodes.filter(
      (node) => node.id !== graph.center && !direct.has(node.id),
    );
    return [
      ...groups,
      ...(further.length
        ? [{ key: "further", title: "Further connections", nodes: further }]
        : []),
    ];
  }, [graph, nodeById]);
  const connections = graph?.edges.length ?? 0;
  const status = graph && (
    <>
      {graph.nodes.length} {graph.nodes.length === 1 ? "item" : "items"} ·{" "}
      {connections} {connections === 1 ? "connection" : "connections"}
      {hiddenDetails ? " · Update details hidden" : ""}
      {moreExists && !canLoadMore ? " · View limit reached" : ""}
      {canLoadMore && (
        <>
          {" · "}
          <Button
            variant="link"
            size="sm"
            onClick={() =>
              setPages((previous) => [
                ...previous,
                ...loadable.slice(0, room).map((item) => ({
                  anchor: item.anchor,
                  group: item.group,
                  offset: item.next_offset!,
                })),
              ])
            }
          >
            Load more
          </Button>
        </>
      )}
    </>
  );
  const ticketReference =
    centerNode?.kind === "ticket"
      ? (centerNode.ticket_reference ?? null)
      : null;
  // Dependencies are a ticket's: for a Document or Plan the choice waits.
  const showDependencies = dependencies && !!ticketReference;
  const view = showDependencies ? dependencyView : showMap ? "graph" : "list";
  const backLabel = history.length
    ? history.at(-1)!.label
    : (originLabel ??
      originNode?.ticket_reference ??
      originNode?.label ??
      "source");
  const isolated = !!graph && neighbours === 0;
  const handleOpen = useSteady(onOpen);
  const handleFocus = useSteady((id: string) => focus(id));
  const handlePositions = useSteady((value: Record<string, Point>) => {
    setLayoutError(null);
    setPositions(value);
  });
  const handleLayoutError = useSteady((details: string) =>
    setLayoutError(layoutFailure(details)),
  );
  const handleFitted = useSteady(() => {
    setFit(false);
    setCenterOn(null);
  });
  const renderNodeMenu = useSteady((id: string) => {
    const node = nodeById.get(id);
    if (!node) return null;
    const shown = expandedIds.includes(id);
    return (
      <GraphNodeMenuRows
        open={{ onSelect: () => handleOpen(node) }}
        {...(id !== graph?.center && {
          onCenter: () => handleFocus(id),
          connections: {
            onSelect: () => setExpandedIds((ids) => [...ids, id]),
            ...((shown || room === 0) && {
              reason: shown
                ? "Its connections are shown."
                : "View limit reached; center on an item to explore further.",
            }),
          },
        })}
        {...nodeCopies(node)}
      />
    );
  });
  const panel = useMemo(
    () =>
      preview &&
      graph && (
        <GraphPanel
          label="Selected item"
          footer={
            <GraphPanelActions
              openLabel={openLabel(preview)}
              onOpen={() => handleOpen(preview)}
              {...(preview.id !== graph.center && {
                onCenter: () => handleFocus(preview.id),
              })}
            />
          }
        >
          <GraphPanelHead
            icon={<KindIcon kind={preview.kind} status={statusOf(preview)} />}
            eyebrow={
              cardParts(preview).ref ? (
                <Reference>{cardParts(preview).ref}</Reference>
              ) : (
                kindNames[preview.kind]
              )
            }
            title={cardParts(preview).title}
            caption={stateLine(preview)}
            headingRef={previewHeading}
          />
          {/* In the list the centre's connections are the list itself, so the
              panel says only how many there are. */}
          {preview.id === graph.center && view === "list" && (
            <p className="cgraph-caption" data-inline="">
              {connections} {connections === 1 ? "connection" : "connections"}{" "}
              shown in the list.
            </p>
          )}
          {(preview.id !== graph.center || view === "graph") &&
            labelledConnections(preview.id, graph).map((row) => (
              <GraphPanelSection
                key={row.label}
                title={row.label}
                count={row.items.length}
              >
                <ul className="cgraph-rows">
                  {row.items.flatMap((item) => {
                    const node = nodeById.get(item.id);
                    const passage = node
                      ? passageBetween(preview.id, node.id, graph)
                      : undefined;
                    return node
                      ? [
                          <li key={node.id}>
                            <GraphItemRow
                              node={node}
                              current={false}
                              {...(passage && { caption: passage })}
                              onSelect={() => setSelected(node.id)}
                            />
                          </li>,
                        ]
                      : [];
                  })}
                </ul>
              </GraphPanelSection>
            ))}
          {preview.id !== graph.center && (
            <div className="cgraph-expand">
              <Button
                variant="ghost"
                size="sm"
                disabled={expandedIds.includes(preview.id) || room === 0}
                onClick={() => setExpandedIds((ids) => [...ids, preview.id])}
              >
                Show its connections here
              </Button>
              {(expandedIds.includes(preview.id) || room === 0) && (
                <p>
                  {expandedIds.includes(preview.id)
                    ? "Its connections are shown."
                    : "View limit reached; center on an item to explore further."}
                </p>
              )}
            </div>
          )}
        </GraphPanel>
      ),
    [
      preview,
      graph,
      view,
      connections,
      nodeById,
      expandedIds,
      room,
      handleOpen,
      handleFocus,
    ],
  );
  const emptyNotice = isolated && (
    <EmptyState
      anchor="center"
      icon={<Unlink />}
      title="Nothing connected yet"
      description="Mention this item by its reference, or attach it to a ticket, to connect it."
    />
  );
  return (
    <section className="cgraph-page" aria-label="Graph">
      <PaneHeader
        leading={<ReturnCrumb origin={backLabel} onReturn={back} />}
        title="Graph"
        count={
          // The centred item, then how much is drawn: "T-FV1 · 5 tickets".
          // The return crumb often names the item already.
          centerNode && (
            <Count>
              <span
                className="cgraph-subject"
                data-same={
                  (centerNode.ticket_reference ?? centerNode.label) ===
                    backLabel || undefined
                }
              >
                {centerNode.ticket_reference ?? centerNode.label}
              </span>
              {showDependencies
                ? dependencyCount !== null &&
                  ` · ${dependencyCount} ${dependencyCount === 1 ? "ticket" : "tickets"}`
                : ` · ${graph!.nodes.length} ${graph!.nodes.length === 1 ? "item" : "items"}`}
            </Count>
          )
        }
        actions={
          <SegmentedControl
            aria-label="View"
            value={view}
            onValueChange={(value) =>
              showDependencies
                ? setDependencyView(value)
                : setMapChoice(value === "graph")
            }
            options={[
              {
                value: "graph",
                label: "Graph",
                disabled: !showDependencies && tooDense,
              },
              { value: "list", label: "List" },
            ]}
          />
        }
      />
      <div className="cgraph-filters">
        <SegmentedControl
          compact
          aria-label="Show"
          value={showDependencies ? "dependencies" : "all"}
          onValueChange={(value) => setDependencies(value === "dependencies")}
          options={[
            { value: "all", label: "All connections" },
            {
              value: "dependencies",
              label: "Dependencies",
              disabled: !ticketReference,
            },
          ]}
        />
        {!showDependencies && (
          <label className="cgraph-switch">
            <Switch
              aria-label="Include update details"
              checked={includeDetails}
              // Expand choices stay; ones whose item disappears are dropped
              // when the graph reloads.
              onCheckedChange={setIncludeDetails}
            />
            Update details
          </label>
        )}
      </div>
      {showDependencies && ticketReference ? (
        <DependencyView
          key={ticketReference}
          reference={ticketReference}
          revision={revision + changeVersion}
          projects={projects}
          plans={plans}
          view={dependencyView}
          onCount={setDependencyCount}
          onOpen={(reference) => {
            if (onOpenTicket) onOpenTicket(reference);
            else if (centerNode && reference === ticketReference)
              onOpen(centerNode);
          }}
          onCenter={focus}
        />
      ) : !graph && error ? (
        <div className="cgraph-body" data-state="failed">
          <FailureState
            failure={error}
            onRetry={() => void graphRead.retry()}
          />
        </div>
      ) : (
        <>
          {error && (
            <div className="cgraph-alert">
              <FailureAlert
                size="compact"
                failure={error}
                onRetry={() => void graphRead.retry()}
              />
            </div>
          )}
          <div className="cgraph-body">
            {view === "graph" ? (
              active && (
                <ContextGraphCanvas
                  key={layoutRun}
                  nodes={nodes}
                  edges={edges}
                  selected={selected}
                  positions={positions}
                  onPositions={handlePositions}
                  viewport={viewport}
                  onViewport={setViewport}
                  onSelect={setSelected}
                  onError={handleLayoutError}
                  fit={fit}
                  centerOn={centerOn}
                  centerId={graph?.center}
                  loading={!graph}
                  onFitted={handleFitted}
                  notice={
                    layoutError ? (
                      <FailureAlert
                        size="compact"
                        failure={layoutError}
                        onRetry={() => {
                          setLayoutError(null);
                          setLayoutRun((value) => value + 1);
                        }}
                      />
                    ) : (
                      emptyNotice
                    )
                  }
                  footnote={!isolated && status}
                  nodeMenu={renderNodeMenu}
                />
              )
            ) : (
              <div className="cgraph-scroll">
                {graph && !isolated && (
                  <p className="cgraph-caption">{status}</p>
                )}
                {tooDense && (
                  <p className="cgraph-caption">
                    Too many connections for a map. Focus on an item to see its
                    own.
                  </p>
                )}
                {isolated && (
                  <div className="cgraph-list-empty">{emptyNotice}</div>
                )}
                {listGroups.map((group) => {
                  const limit = shownPerKind[group.key] ?? GROUP_PAGE;
                  return (
                    <section
                      key={group.key}
                      className="cgraph-group"
                      aria-label={group.title}
                    >
                      <h3>
                        {group.title} <Count>{group.nodes.length}</Count>
                      </h3>
                      <ul className="cgraph-rows">
                        {group.nodes.slice(0, limit).map((node) => (
                          <li key={node.id}>
                            <GraphItemRow
                              node={node}
                              current={selected === node.id}
                              onSelect={() => setSelected(node.id)}
                              onFocus={() => focus(node.id)}
                            />
                          </li>
                        ))}
                      </ul>
                      {group.nodes.length > limit && (
                        <Pager
                          more={Math.min(
                            GROUP_PAGE,
                            group.nodes.length - limit,
                          )}
                          noun={group.title}
                          onMore={() =>
                            setShownPerKind((value) => ({
                              ...value,
                              [group.key]: limit + GROUP_PAGE,
                            }))
                          }
                        />
                      )}
                    </section>
                  );
                })}
              </div>
            )}
            {panel}
          </div>
        </>
      )}
    </section>
  );
}
