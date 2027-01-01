import type { WorkflowSetup } from "@/lib/api/ticket-types";
import { useWorkspaceStatusColumns } from "@/features/tickets/workspace-statuses";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { useEffect, useRef, useState } from "react";
import {
  Handle,
  Position,
  ReactFlow,
  ReactFlowProvider,
  type Edge,
  type Node,
  type NodeProps,
} from "@xyflow/react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Spinner } from "@/components/ui/spinner";
import { useCardSize } from "./use-card-size";
import "@xyflow/react/dist/style.css";
import { StatusDot } from "@/components/ui/status-dot";
import {
  useGroupedListFocus,
  type GroupedListItemProps,
} from "@/components/ui/use-grouped-list";
import {
  CARD_WIDTH,
  layoutFlow,
  LEAST_ZOOM,
  TRIGGER_ID,
} from "@/features/automations/canvas-layout";
import type {
  AutomationAgent,
  AutomationRunDetail,
} from "@/features/automations/client";
import {
  CARD_ICONS,
  cardColor,
  cardWords,
  cardName,
  openCard,
  PATH_LABEL_SHAPE,
  PATH_LABELS,
  stepCard,
  triggerCard,
  type Card,
} from "@/features/automations/flow-cards";
import { FlowView } from "@/features/automations/FlowView";
import { duration } from "@/features/chats/model";
import type { Project } from "@/lib/api/client";
import {
  everyStep,
  flowSteps,
  STEP_STATE_LABELS,
  stepPlaces,
  stepStates,
  took,
  wasTakenOver,
  type StepState,
} from "@/features/automations/runs-model";

/** The mark beside a step's status. The word is always there too. */
export function StepMark({
  state,
  size = 14,
}: {
  state: StepState;
  size?: 14 | 16;
}) {
  switch (state) {
    case "running":
      return (
        <span className="contents text-status-unread">
          <Spinner size={size} />
        </span>
      );
    case "completed":
      return (
        <span className="contents text-status-ready">
          <DesktopIcon name="CircleCheck" size={size} />
        </span>
      );
    case "failed":
      return <StatusDot tone="blocked" />;
    case "waiting":
    case "not_run":
      return <DesktopIcon name="CircleDashed" size={size} />;
  }
}

/** How long a step has been running, counted here; the name of the step does not tick. */
function Elapsed({ since }: { since: string }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);
  const ran = now - new Date(since).getTime();
  return (
    <span aria-hidden="true">
      {" "}
      {/* Past its first minute, the card counts minutes only. */}·{" "}
      {duration(ran < 60_000 ? ran : ran - (ran % 60_000))}
    </span>
  );
}

type RunCardData = {
  card: Card;
  /** Where the step is on its path; undefined for the trigger. */
  place: string | undefined;
  /** When the step started, while it is running. */
  since: string | undefined;
  /** How long it took, once it has ended. */
  took: string | null;
  /** The person replied in its Chat, which ended the run here. */
  takenOver: boolean;
  /** null for the trigger, which has no status. */
  state: StepState | null;
  selected: boolean;
  keyboard: GroupedListItemProps;
  onSelect: (id: string) => void;
};

function RunCardNode({ data }: NodeProps<Node<RunCardData>>) {
  const { card, place, state, since, selected, onSelect, keyboard } = data;
  const { took: time, takenOver } = data;
  const Icon = CARD_ICONS[card.icon];
  const words = cardWords(card);
  const label = takenOver ? "Taken over" : state && STEP_STATE_LABELS[state];
  const name = [cardName(card), place, label].filter(Boolean).join(", ");
  return (
    <>
      <Handle type="target" position={Position.Top} isConnectable={false} />
      <div
        className="flow-card"
        data-kind={cardColor(card)}
        data-selected={selected || undefined}
        data-run={(takenOver ? "taken" : state) ?? undefined}
      >
        <button
          type="button"
          className="flow-card-main nodrag nopan"
          aria-label={name}
          aria-pressed={selected}
          data-flow-card={card.id}
          {...keyboard}
          onClick={() => openCard(card.id, selected, onSelect)}
        >
          <span className="flow-card-icon">
            <Icon size={16} aria-hidden />
          </span>
          <span className="flow-card-text">
            <span className="flow-card-kind">{words.kind}</span>
            <span className="flow-card-title">{words.title}</span>
            {card.detail && (
              <span className="flow-card-detail">{card.detail}</span>
            )}
            {state && (
              <span className="flow-card-status">
                {takenOver ? (
                  <span className="contents text-violet">
                    <DesktopIcon name="UserRound" size={14} />
                  </span>
                ) : (
                  <StepMark state={state} />
                )}
                {label === "Failed" ? <strong>{label}</strong> : label}
                {since && <Elapsed since={since} />}
                {time && <span className="mgmt-card-duration">{time}</span>}
              </span>
            )}
          </span>
        </button>
      </div>
      {/* The line to the next step leaves the bottom; a failure path, the side. */}
      <Handle type="source" position={Position.Bottom} isConnectable={false} />
      <Handle
        id="failure"
        type="source"
        position={Position.Right}
        isConnectable={false}
      />
    </>
  );
}

const nodeTypes = { card: RunCardNode };

/**
 * What a run did, on the canvas its Automation is built on: every step of the
 * definition the run executes with where it stands, the steps it did not reach
 * dashed, and the lines it followed marked. Nothing here can be changed.
 */
export function RunCanvas({
  run,
  agents,
  projects,
  workflow,
  only,
  selected,
  onSelect,
}: {
  run: AutomationRunDetail;
  agents: AutomationAgent[];
  /** Named on the cards, once they are read. */
  projects?: Project[] | undefined;
  workflow?: WorkflowSetup | undefined;
  /** The line the conditions add to the trigger's card. */
  only?: string | undefined;
  /** The card whose panel is open: a step's id, or the trigger's. */
  selected: string | null;
  onSelect: (id: string) => void;
}) {
  const catalog = useHarnessCatalog();
  const workspaceStatuses = useWorkspaceStatusColumns();
  const canvas = useRef<HTMLDivElement>(null);
  const size = useCardSize(canvas, run.definition.steps);
  const focus = useGroupedListFocus(
    canvas,
    [TRIGGER_ID, ...everyStep(run.definition.steps).map((step) => step.id)],
    "list-move",
    selected ?? undefined,
  );
  const { nodes, edges, ran } = (() => {
    const { trigger, steps } = run.definition;
    const states = stepStates(run);
    const cards = new Map([
      [
        TRIGGER_ID,
        triggerCard(trigger, only, projects, workspaceStatuses, { workflow }),
      ],
      ...everyStep(steps).map(
        (step) =>
          [
            step.id,
            stepCard(step, agents, projects, catalog, workspaceStatuses, {
              workflow,
            }),
          ] as const,
      ),
    ]);
    const layout = layoutFlow(flowSteps(steps), size.card, size.gap);
    const places = stepPlaces(steps);
    const nodes: Node[] = layout.items.flatMap((item) => {
      const card = cards.get(item.id);
      if (item.kind !== "card" || !card) return [];
      const record = run.steps.find((step) => step.step_id === item.id);
      return {
        id: item.id,
        type: "card",
        position: { x: item.x * size.across, y: item.y },
        width: CARD_WIDTH * size.across,
        height: size.card,
        data: {
          card,
          place: places.get(item.id),
          state: states.get(item.id) ?? null,
          since:
            record?.status === "running"
              ? (record.started_at ?? undefined)
              : undefined,
          took: record ? took(record.started_at, record.ended_at) : null,
          takenOver: !!record && wasTakenOver(run, record),
          selected: item.id === selected,
          keyboard: focus.item(item.id),
          onSelect,
        } satisfies RunCardData,
      };
    });
    const reached = (id: string) => {
      const state = states.get(id);
      return state !== undefined && state !== "waiting" && state !== "not_run";
    };
    const edges: Edge[] = layout.edges
      // A read-only canvas has no + to end a path on.
      .filter((edge) => cards.has(edge.target))
      .map(({ id, source, target, path }) => ({
        id,
        source,
        target,
        type: path ? "smoothstep" : "straight",
        focusable: false,
        ...(path === "failure" && { sourceHandle: "failure" }),
        ...(path && { label: PATH_LABELS[path], ...PATH_LABEL_SHAPE }),
        className: [
          path === "yes" && "flow-edge-yes",
          path === "failure" && "flow-edge-failure",
          reached(target) ? "flow-edge-taken" : "flow-edge-idle",
        ]
          .filter(Boolean)
          .join(" "),
      }));
    // What a run is opened on: the trigger and the steps it reached.
    const ran = nodes
      .map((node) => node.id)
      .filter((id) => id === TRIGGER_ID || reached(id));
    return { nodes, edges, ran };
  })();
  return (
    <div
      ref={canvas}
      className="flow-canvas"
      data-slim={size.slim || undefined}
      data-short={size.short || undefined}
    >
      <ReactFlowProvider>
        <ReactFlow
          aria-label="Steps"
          nodes={nodes}
          edges={edges}
          nodeTypes={nodeTypes}
          // As far out as the zoom control goes, for an overview.
          minZoom={LEAST_ZOOM}
          maxZoom={1.5}
          panOnScroll
          nodesDraggable={false}
          nodesConnectable={false}
          nodesFocusable={false}
          edgesFocusable={false}
          elementsSelectable={false}
          zoomOnDoubleClick={false}
          deleteKeyCode={null}
          proOptions={{ hideAttribution: true }}
        />
        {/* A run's steps never change: only the room for it refits it. */}
        <FlowView
          shape={`${size.scale}:${size.card}`}
          selected={selected}
          start={ran}
          followSelection
        />
      </ReactFlowProvider>
    </div>
  );
}
