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
  drawn = false,
}: {
  /**
   * The drawing of design version 9: text keeps its size as the graph shrinks,
   * and what the chosen step does not touch steps back. Needs the layout of
   * `drawnGraphLayout`.
   */
  drawn?: boolean;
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
  // The drawn graph keeps a margin around itself.
  const margin = drawn ? 32 : 0;
  const fit = Math.max(
    MIN_GRAPH_ZOOM,
    Math.min(
      1,
      paneWidth > 0 ? paneWidth / (layout.width + margin) : 1,
      paneHeight > 56 ? (paneHeight - 56) / (layout.height + margin) : 1,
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
    // The drawn graph starts at its left edge, and centers only on a phone.
    viewport.scrollLeft =
      drawn && viewport.clientWidth >= 500
        ? 0
        : Math.max(0, layout.center * zoom - viewport.clientWidth / 2);
  }, [activeCenter, drawn, layout.center, paneWidth, zoom]);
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
  // The ways of the chosen step stand out; what it does not touch steps back.
  const targets = new Map(steps.map(({ key }, index) => [key, index]));
  const ends = layout.outcomes.map(({ from, route }) => {
    const id = route?.to.id;
    return { from, to: (id && targets.get(id)) ?? id };
  });
  const chosen = drawn && activeIndex >= 0 ? activeIndex : undefined;
  const near = new Set<number | string | undefined>([chosen]);
  for (const { from, to } of ends) {
    if (from === chosen) near.add(to);
    if (to === chosen) near.add(from);
  }
  const quiet = (what: number | string | undefined) =>
    chosen !== undefined && !near.has(what) ? true : undefined;
  const wayState = (at: number) => {
    if (chosen === undefined) return {};
    const { from, to } = ends[at]!;
    if (from === chosen) return { "data-strong": true };
    return to === chosen ? {} : { "data-quiet": true };
  };
  const terminalQuiet = (kind: "pause" | "duplicate") =>
    chosen !== undefined &&
    !ends.some(
      ({ from }, at) =>
        from === chosen &&
        (kind === "pause"
          ? layout.outcomes[at]!.route?.way === "pause"
          : layout.outcomes[at]!.route?.to.kind === "Duplicate"),
    )
      ? true
      : undefined;
  const closed = (step: Step | undefined) =>
    step?.kind === "Done" || step?.kind === "Canceled";
  if (!steps.length) return null;
  return (
    <section
      className="wf-graph"
      aria-label={`${name} graph`}
      data-drawn={drawn || undefined}
    >
      <div ref={scroller} className="wf-graph-scroll q-scroll">
        <div
          className="wf-graph-room"
          style={{
            width: layout.width * zoom,
            height: layout.height * zoom,
            // A drawn graph too wide for its pane keeps a margin at the left.
            marginInlineStart:
              drawn && paneWidth >= 500 && layout.width * zoom > paneWidth
                ? 12
                : undefined,
          }}
        >
          <div
            className="wf-graph-paper"
            style={
              {
                width: layout.width,
                height: layout.height,
                "--wf-graph-zoom": zoom,
                ...(drawn && {
                  "--flow-label-scale": Math.min(1.34, 1 / zoom),
                }),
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
                {drawn && (
                  <marker
                    id={`${arrow}-strong`}
                    markerWidth="8"
                    markerHeight="8"
                    refX="7"
                    refY="4"
                    orient="auto"
                    markerUnits="userSpaceOnUse"
                  >
                    <path data-strong d="M 1 1 L 7 4 L 1 7" />
                  </marker>
                )}
              </defs>
              {(drawn ? [] : steps.slice(1)).map(({ key }, index) => (
                <path
                  key={key}
                  className="wf-graph-guide"
                  d={`M ${layout.center} ${layout.stepTop(index) + STEP_HEIGHT} V ${layout.stepTop(index + 1)}`}
                />
              ))}
              {layout.outcomes.map(({ id, line, route, from }, at) => {
                const state = wayState(at);
                return (
                  line && (
                    <path
                      key={`${steps[from]!.key}-${id}`}
                      d={line}
                      data-way={route?.way}
                      {...state}
                      markerEnd={`url(#${arrow}${"data-strong" in state ? "-strong" : ""})`}
                    />
                  )
                );
              })}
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
                  data-quiet={quiet(index)}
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
                  {(index < steps.length - 1 ||
                    (!busy && !(drawn && closed(step)))) && (
                    <button
                      type="button"
                      className="wf-graph-insert"
                      data-last={
                        (drawn
                          ? index === steps.length - 2
                          : index >= steps.length - 2) || undefined
                      }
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
            {layout.outcomes.map(({ id, from, x, y, name, route }, at) => (
              <button
                key={`${steps[from]!.key}-${id}`}
                type="button"
                className="wf-graph-outcome"
                style={{ left: x, top: y }}
                data-centered={
                  (drawn && Math.abs(x - layout.center) > STEP_WIDTH / 2) ||
                  undefined
                }
                {...wayState(at)}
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
                data-quiet={terminalQuiet("pause")}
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
                data-quiet={terminalQuiet("duplicate")}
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
