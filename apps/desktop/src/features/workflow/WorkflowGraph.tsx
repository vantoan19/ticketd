import {
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from "react";
import { IconButton } from "@/components/ui/icon-button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import type { Step } from "./steps";
import {
  MIN_GRAPH_ZOOM,
  STEP_HEIGHT,
  STEP_WIDTH,
  type workflowGraphLayout,
} from "./workflow-graph-layout";
import { outcomeLabel } from "./workflow-routes";

export function WorkflowGraph({
  name,
  steps,
  layout,
  paneWidth,
  paneHeight,
  activeStep,
  busy,
  card,
  onInsert,
  onMove,
  onOutcome,
}: {
  name: string;
  steps: readonly Step[];
  layout: ReturnType<typeof workflowGraphLayout>;
  paneWidth: number;
  paneHeight: number;
  activeStep?: string | undefined;
  busy: boolean;
  card: (step: Step, index: number) => ReactNode;
  onInsert: (index: number, opener: HTMLButtonElement) => void;
  onMove: (from: number, to: number) => void;
  onOutcome: (step: Step, id: string, opener: HTMLButtonElement) => void;
}) {
  const arrow = useId();
  const [drag, setDrag] = useState<number | null>(null);
  const [target, setTarget] = useState<number | null>(null);
  const [requestedZoom, setRequestedZoom] = useState<number>();
  const scroller = useRef<HTMLDivElement>(null);
  const fit = Math.max(
    MIN_GRAPH_ZOOM,
    Math.min(
      1,
      paneWidth > 0 ? paneWidth / layout.width : 1,
      paneHeight > 56 ? (paneHeight - 56) / layout.height : 1,
    ),
  );
  const zoom = requestedZoom ?? fit;
  const activeIndex = steps.findIndex(({ key }) => key === activeStep);
  const special =
    activeIndex < 0
      ? layout.outcomes.find(({ route }) => route?.to.id === activeStep)?.route
      : undefined;
  const activeTerminal =
    special?.way === "pause"
      ? layout.pause
      : special?.to.kind === "Duplicate"
        ? layout.duplicate
        : null;
  const activeTop =
    activeIndex >= 0
      ? layout.stepTop(activeIndex) * zoom
      : activeTerminal
        ? activeTerminal.y * zoom
        : undefined;
  const activeCenter = activeTerminal
    ? (activeTerminal.x + 84) * zoom
    : undefined;
  useLayoutEffect(() => {
    const viewport = scroller.current;
    if (!viewport) return;
    viewport.scrollLeft = Math.max(
      0,
      layout.center * zoom - viewport.clientWidth / 2,
    );
  }, [activeCenter, layout.center, paneWidth, zoom]);
  useLayoutEffect(() => {
    const viewport = scroller.current;
    if (!viewport || activeTop === undefined) return;
    const top = viewport.scrollTop;
    const height = viewport.clientHeight;
    const cardBottom = activeTop + STEP_HEIGHT * zoom;
    if (activeCenter !== undefined)
      viewport.scrollLeft = Math.max(
        0,
        activeCenter - viewport.clientWidth / 2,
      );
    if (activeTop < top + 8 || cardBottom > top + height - 8)
      viewport.scrollTop = Math.max(
        0,
        activeTop - (height - STEP_HEIGHT * zoom) / 2,
      );
  }, [activeCenter, activeTop, paneHeight, zoom]);
  if (!steps.length) return null;
  return (
    <section className="wf-graph" aria-label={`${name} graph`}>
      <div ref={scroller} className="wf-graph-scroll q-scroll">
        <div
          className="wf-graph-room"
          style={{ width: layout.width * zoom, height: layout.height * zoom }}
        >
          <div
            className="wf-graph-paper"
            style={
              {
                width: layout.width,
                height: layout.height,
                "--wf-graph-zoom": zoom,
              } as CSSProperties
            }
          >
            <svg
              aria-hidden="true"
              className="wf-graph-lines"
              width={layout.width}
              height={layout.height}
            >
              <defs>
                <marker
                  id={arrow}
                  markerWidth="8"
                  markerHeight="8"
                  refX="7"
                  refY="4"
                  orient="auto"
                  markerUnits="userSpaceOnUse"
                >
                  <path d="M 1 1 L 7 4 L 1 7" />
                </marker>
              </defs>
              {steps.slice(1).map(({ key }, index) => (
                <path
                  key={key}
                  className="wf-graph-guide"
                  d={`M ${layout.center} ${layout.stepTop(index) + STEP_HEIGHT} V ${layout.stepTop(index + 1)}`}
                />
              ))}
              {layout.outcomes.map(
                ({ id, line, route, from }) =>
                  line && (
                    <path
                      key={`${steps[from]!.key}-${id}`}
                      d={line}
                      data-way={route?.way}
                      markerEnd={`url(#${arrow})`}
                    />
                  ),
              )}
            </svg>
            <ol className="wf-graph-steps" aria-label={`Steps of ${name}`}>
              {steps.map((step, index) => (
                <li
                  key={step.key}
                  className="wf-graph-step"
                  style={{
                    left: layout.left,
                    top: layout.stepTop(index),
                    width: STEP_WIDTH,
                  }}
                  data-drop-target={target === index || undefined}
                  draggable={!busy}
                  onDragStart={(event) => {
                    event.dataTransfer.effectAllowed = "move";
                    event.dataTransfer.setData("text/plain", step.key);
                    setDrag(index);
                  }}
                  onDragEnd={() => {
                    setDrag(null);
                    setTarget(null);
                  }}
                  onDragOver={(event) => {
                    if (drag === null || drag === index) return;
                    event.preventDefault();
                    event.dataTransfer.dropEffect = "move";
                    setTarget(index);
                  }}
                  onDrop={(event) => {
                    if (drag === null) return;
                    event.preventDefault();
                    onMove(drag, index);
                    setDrag(null);
                    setTarget(null);
                  }}
                >
                  {card(step, index)}
                  {(index < steps.length - 1 || !busy) && (
                    <button
                      type="button"
                      className="wf-graph-insert"
                      data-last={index >= steps.length - 2 || undefined}
                      variant="outline"
                      size="icon-sm"
                      aria-label={`Add step after ${step.name}`}
                      disabled={busy}
                      onClick={(event) =>
                        onInsert(index + 1, event.currentTarget)
                      }
                    >
                      <DesktopIcon name="Plus" size={14} />
                    </button>
                  )}
                </li>
              ))}
            </ol>
            {layout.outcomes.map(({ id, from, x, y, name, route }) => (
              <button
                key={`${steps[from]!.key}-${id}`}
                type="button"
                className="wf-graph-outcome"
                style={{ left: x, top: y }}
                aria-label={outcomeLabel(name, route?.to.name)}
                onClick={(event) =>
                  onOutcome(steps[from]!, id, event.currentTarget)
                }
              >
                <span>{name}</span>
              </button>
            ))}
            {layout.pause && (
              <div
                className="wf-graph-terminal"
                aria-current={
                  activeTerminal === layout.pause ? "step" : undefined
                }
                style={{ left: layout.pause.x, top: layout.pause.y }}
              >
                <StatusIcon status="Todo" color="yellow" decorative />
                <div>
                  <strong>Needs info</strong>
                  <small>Until you answer</small>
                </div>
              </div>
            )}
            {layout.duplicate && (
              <div
                className="wf-graph-terminal"
                aria-current={
                  activeTerminal === layout.duplicate ? "step" : undefined
                }
                style={{ left: layout.duplicate.x, top: layout.duplicate.y }}
              >
                <StatusIcon status="Duplicate" decorative />
                <div>
                  <strong>Duplicate</strong>
                  <small>Links the first one</small>
                </div>
              </div>
            )}
          </div>
        </div>
      </div>
      <div className="wf-graph-zoom" aria-label="Graph zoom">
        <IconButton
          label="Zoom out"
          size="icon-compact"
          disabled={zoom === MIN_GRAPH_ZOOM}
          onClick={() =>
            setRequestedZoom(Math.max(MIN_GRAPH_ZOOM, zoom - 0.125))
          }
        >
          <DesktopIcon name="Minus" size="inherit" />
        </IconButton>
        <span aria-live="polite">{Math.round(zoom * 100)}%</span>
        <IconButton
          label="Zoom in"
          size="icon-compact"
          disabled={zoom >= 1.5}
          onClick={() => setRequestedZoom(Math.min(1.5, zoom + 0.125))}
        >
          <DesktopIcon name="Plus" size="inherit" />
        </IconButton>
        <IconButton
          label="Fit graph"
          size="icon-compact"
          onClick={() => setRequestedZoom(undefined)}
        >
          <DesktopIcon name="Scan" size="inherit" />
        </IconButton>
      </div>
    </section>
  );
}
