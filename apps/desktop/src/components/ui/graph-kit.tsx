import {
  useEffect,
  useRef,
  type ComponentProps,
  type CSSProperties,
  type ReactNode,
  type Ref,
} from "react";
import { cn } from "cn";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { Appear } from "@/components/ui/motion";
import { Reference } from "@/components/ui/reference";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
import { useMenuParts } from "@/components/ui/menu-parts";
import { useCopyText } from "@/components/ui/use-copy-text";
import { isEditableTarget } from "@/lib/context-menu-policy";
import { matchesShortcut, shortcutLabel } from "@/lib/shortcuts";
import { GRAPH_ZOOM } from "./graph-zoom";
import "./graph-kit.css";

/**
 * The graph kit (DESIGN.md section 10): one canvas, legend, zoom control, node
 * card, selection panel and row for every graph (a ticket's dependencies, a
 * Plan's dependencies, the workspace and context graphs). Features own their
 * data and layout; the look lives here, under `ui-graph-`.
 */

/** A line sample or a status mark in the legend. */
export type LegendMark =
  "blocks" | "line" | "dashed" | "dotted" | "ready" | "blocked" | "outside";

function LegendSample({ mark }: { mark: LegendMark }) {
  if (mark === "ready" || mark === "blocked") return <StatusDot tone={mark} />;
  if (mark === "outside")
    return <span aria-hidden="true" className="ui-graph-legend-outside" />;
  return (
    <svg
      aria-hidden="true"
      width="18"
      height="8"
      viewBox="0 0 18 8"
      data-mark={mark}
    >
      <path d={mark === "blocks" ? "M0 4H11" : "M0 4H18"} />
      {mark === "blocks" && <polygon points="10,0 18,4 10,8" />}
    </svg>
  );
}

/**
 * One row inside the canvas, top-right, naming only what the graph shows, in
 * the words the lines use. Nothing renders without items.
 */
export function GraphLegend({
  items,
}: {
  items: { mark: LegendMark; label: string }[];
}) {
  if (items.length === 0) return null;
  return (
    <ul className="ui-graph-legend" aria-label="Legend">
      {items.map((item) => (
        <li key={`${item.mark}:${item.label}`}>
          <LegendSample mark={item.mark} />
          {item.label}
        </li>
      ))}
    </ul>
  );
}

/**
 * Zoom out, the percentage (click for 100%), zoom in and Fit, bottom-left
 * inside the canvas. Buttons stay focusable at the limits so the next Tab
 * stays in the control group. `notInView` counts cards outside or cut by the edge.
 */
export function ZoomControls({
  zoom,
  onZoomOut,
  onZoomIn,
  onReset,
  onFit,
  notInView = 0,
  min = GRAPH_ZOOM.min,
  max = GRAPH_ZOOM.max,
}: {
  zoom: number;
  onZoomOut: () => void;
  onZoomIn: () => void;
  onReset: () => void;
  onFit: () => void;
  notInView?: number;
  min?: number;
  max?: number;
}) {
  const percent = Math.round(zoom * 100);
  const atMin = zoom <= min + 0.001;
  const atMax = zoom >= max - 0.001;
  return (
    <div className="ui-graph-zoom" role="group" aria-label="Zoom">
      <IconButton
        label="Zoom out"
        tooltipSide="top"
        type="button"
        aria-disabled={atMin || undefined}
        onClick={atMin ? undefined : onZoomOut}
      >
        <DesktopIcon name="Minus" />
      </IconButton>
      <Tooltip content="Zoom to 100%" side="top">
        <button
          type="button"
          className="ui-graph-zoom-percent"
          aria-label={`Zoom ${percent}%, zoom to 100%`}
          onClick={onReset}
        >
          {percent}%
        </button>
      </Tooltip>
      <IconButton
        label="Zoom in"
        tooltipSide="top"
        type="button"
        aria-disabled={atMax || undefined}
        onClick={atMax ? undefined : onZoomIn}
      >
        <DesktopIcon name="Plus" />
      </IconButton>
      <IconButton
        type="button"
        label="Fit to view"
        tooltipSide="top"
        onClick={onFit}
      >
        <DesktopIcon name="Maximize" />
      </IconButton>
      {notInView > 0 && (
        <span className="ui-graph-zoom-note">{notInView} not in view</span>
      )}
    </div>
  );
}

/**
 * The canvas frame: the surface with neutral dots, the graph filling it, the
 * legend top-right, the zoom control bottom-left and `notice` (an empty or
 * limited state, an EmptyState with `anchor="center"`) centred over it.
 */
export function GraphCanvas({
  label,
  children,
  legend,
  zoom,
  notice,
  footnote,
  legendInFoot = false,
  className,
  ...props
}: Omit<ComponentProps<"section">, "children"> & {
  label: string;
  children?: ReactNode;
  legend?: ReactNode;
  zoom?: ReactNode;
  notice?: ReactNode;
  /** One caption at the canvas foot, beside the zoom control ("Showing 7 of 30"). */
  footnote?: ReactNode;
  /**
   * Seat the legend at the end of the foot row instead of top-right, for a
   * canvas whose top edge carries content (the workspace graph's island
   * titles). The zoom control, caption and legend then share one row and wrap
   * rather than overlap.
   */
  legendInFoot?: boolean;
}) {
  return (
    <section
      data-slot="graph-canvas"
      aria-label={label}
      className={cn("ui-graph-canvas", className)}
      {...props}
    >
      {children}
      {notice && <div className="ui-graph-notice">{notice}</div>}
      {!legendInFoot && legend}
      {(zoom || footnote || (legendInFoot && legend)) && (
        <div className="ui-graph-foot">
          {zoom}
          {footnote && <p className="ui-graph-footnote">{footnote}</p>}
          {legendInFoot && legend}
        </div>
      )}
    </section>
  );
}

/**
 * A 224×64 node card. Line 1 (icon, Reference, meta, trailing mark) never
 * wraps; only the meta and the title truncate. Hover is `--hover`, selected the
 * accent fill with a 1px interactive ring, an item outside the scope is dashed.
 */
export function GraphNodeCard({
  icon,
  reference,
  meta,
  signal,
  trailing,
  title,
  variant,
  reason,
  selected = false,
  outside = false,
  className,
  ref,
  ...props
}: Omit<ComponentProps<"button">, "title"> & {
  icon: ReactNode;
  reference?: string | null | undefined;
  meta?: string;
  /** Who works on the ticket right now, in place of its state word. */
  signal?: ReactNode;
  trailing?: ReactNode;
  title: string;
  variant?: "flow" | "workspace" | "chip";
  reason?: string;
  selected?: boolean;
  outside?: boolean;
  ref?: Ref<HTMLButtonElement>;
}) {
  return (
    <button
      ref={ref}
      type="button"
      // The visible parts are separate spans; name them as one phrase.
      aria-label={[reference, meta, title].filter(Boolean).join(" ")}
      data-variant={variant}
      data-slot="graph-node"
      data-selected={selected || undefined}
      data-outside={outside || undefined}
      className={cn("ui-graph-node", className)}
      {...props}
    >
      <span className="ui-graph-node-line">
        <span className="ui-graph-node-icon">{icon}</span>
        {reference && <Reference>{reference}</Reference>}{" "}
        {(signal || meta) && (
          <span className="ui-graph-node-meta">{signal || meta}</span>
        )}{" "}
        {trailing && <span className="ui-graph-node-trailing">{trailing}</span>}
      </span>{" "}
      <span className="ui-graph-node-title">{title}</span>
      {reason && <span className="ui-graph-node-reason">{reason}</span>}
    </button>
  );
}

/** "● Ready" or "● Blocked" for a ticket; nothing for any other availability. */
export function AvailabilityMark({
  availability,
  children,
}: {
  availability: string | null | undefined;
  /** Replaces the word ("Blocked by T-FV1"). */
  children?: ReactNode;
}) {
  if (availability !== "Ready" && availability !== "Blocked") return null;
  return (
    <span data-slot="availability" className="ui-graph-availability">
      <StatusDot tone={availability === "Ready" ? "ready" : "blocked"} />
      {children ?? availability}
    </span>
  );
}

/**
 * The fixed 280px selection panel at the canvas's right edge. The body scrolls;
 * `footer` (Open, then Center here) stays pinned at the bottom.
 */
export function GraphPanel({
  label,
  children,
  footer,
  className,
}: {
  label: string;
  children: ReactNode;
  footer?: ReactNode;
  className?: string;
}) {
  return (
    <aside
      data-slot="graph-panel"
      aria-label={label}
      className={cn("ui-graph-panel", className)}
    >
      <div className="ui-graph-panel-body">{children}</div>
      {footer && <div className="ui-graph-panel-footer">{footer}</div>}
    </aside>
  );
}

/** The selected item: a 12px line with its icon and Reference or kind, the title, a state caption. */
export function GraphPanelHead({
  icon,
  eyebrow,
  title,
  caption,
  headingRef,
}: {
  icon: ReactNode;
  eyebrow: ReactNode;
  title: string;
  caption?: string;
  headingRef?: Ref<HTMLHeadingElement>;
}) {
  return (
    <div className="ui-graph-panel-head">
      <span className="ui-graph-panel-eyebrow">
        {icon}
        {eyebrow}
      </span>
      <h2 ref={headingRef} tabIndex={headingRef ? -1 : undefined}>
        {title}
      </h2>
      {caption && <p className="ui-graph-panel-caption">{caption}</p>}
    </div>
  );
}

/** A titled group in the panel ("Blocked by 2") with its rows. */
export function GraphPanelSection({
  title,
  count,
  children,
}: {
  title: string;
  count?: number;
  children: ReactNode;
}) {
  return (
    <section className="ui-graph-panel-section" aria-label={title}>
      <h3>
        {title} {count !== undefined && <Count>{count}</Count>}
      </h3>
      {children}
    </section>
  );
}

/**
 * A row naming one item, in the panel and in graph lists: `[icon][Reference]
 * [caption]` on line 1, the title on line 2 (two lines at most). The whole row
 * is the button; the current one takes the accent fill and `aria-current`.
 */
export function GraphRow({
  icon,
  reference,
  caption,
  title,
  current = false,
  onClick,
  label,
  trailing,
}: {
  icon: ReactNode;
  reference?: string | null | undefined;
  caption?: string;
  title: string;
  current?: boolean;
  onClick: () => void;
  /** The accessible name, when the visible words are not the clearest. */
  label?: string;
  /** A hover action after the row (an IconButton); it is not part of the row's button. */
  trailing?: ReactNode;
}) {
  return (
    <div className="ui-graph-row" data-current={current || undefined}>
      <button
        type="button"
        aria-current={current ? "true" : undefined}
        // The visible parts are separate spans; name them as one phrase.
        aria-label={
          label ??
          [reference, title].filter(Boolean).join(" ") +
            (caption ? `, ${caption}` : "")
        }
        onClick={onClick}
      >
        <span className="ui-graph-row-icon">{icon}</span>
        {reference ? (
          <Reference>{reference}</Reference>
        ) : (
          <span className="ui-graph-row-title" data-inline="">
            {title}
          </span>
        )}{" "}
        {caption && <span className="ui-graph-row-caption">{caption}</span>}{" "}
        {reference && <span className="ui-graph-row-title">{title}</span>}
      </button>
      {trailing && <span className="ui-graph-row-trailing">{trailing}</span>}
    </div>
  );
}

/** Open the selected item (primary) and centre the graph on it (ghost). */
export function GraphPanelActions({
  openLabel,
  onOpen,
  centerLabel = "Center here",
  onCenter,
}: {
  openLabel: string;
  onOpen?: () => void;
  centerLabel?: string;
  /** Left out when the item is already the centre. */
  onCenter?: () => void;
}) {
  return (
    <>
      {onOpen && (
        <Button size="sm" onClick={onOpen}>
          {openLabel}
        </Button>
      )}
      {onCenter && (
        <Button variant="ghost" size="sm" onClick={onCenter}>
          {centerLabel}
        </Button>
      )}
    </>
  );
}

/** Flow uses the graph cards in three readable wells, without graph pan or zoom. */
export function GraphFlowLane({
  title,
  caption,
  index = 0,
  children,
}: {
  title: string;
  caption: string;
  /** Place in the cascade of lanes: the heading fades up in its turn, and the lane's panel fades in with it (plan-flow.css reads `--enter-step`). */
  index?: number;
  children: ReactNode;
}) {
  return (
    <section
      className="ui-graph-flow-lane"
      aria-label={title}
      style={{ "--enter-step": index } as CSSProperties}
    >
      <Appear index={index}>
        <header>
          <h2>{title}</h2>
          <span>{caption}</span>
        </header>
      </Appear>
      {children}
    </section>
  );
}

/** A Plan's well and selectable label; its members stay independent canvas cards. */
export function GraphIsland({
  title,
  caption,
  icon,
  onSelect,
}: {
  title: string;
  caption: string;
  icon?: ReactNode;
  onSelect: () => void;
}) {
  return (
    <div className="ui-graph-island" data-unplanned={!caption || undefined}>
      {caption ? (
        <button type="button" onClick={onSelect}>
          {icon}
          {title}
          {caption && (
            <>
              <span>·</span>
              <span>{caption}</span>
            </>
          )}
        </button>
      ) : (
        <span className="ui-graph-island-label">{title}</span>
      )}
    </div>
  );
}

/**
 * The rows of a graph node's right-click menu: Open, Center here and Show its
 * connections here, then Copy reference and Copy Markdown link. A row is left
 * out where the graph cannot do it (a Plan Flow has no view to centre).
 */
export function GraphNodeMenuRows({
  open,
  onCenter,
  connections,
  reference,
  markdownLink,
}: {
  open?: { onSelect: () => void; key?: string };
  onCenter?: () => void;
  connections?: { onSelect: () => void; reason?: string };
  reference?: string | null | undefined;
  markdownLink?: string | undefined;
}) {
  const { Item, Separator, Shortcut, kind } = useMenuParts();
  const opening = open || onCenter || connections;
  const copying = reference || markdownLink;
  return (
    <>
      {open && (
        <Item onSelect={open.onSelect}>
          <DesktopIcon name="ArrowUpRight" />
          Open
          {open.key && kind === "context" && <Shortcut>{open.key}</Shortcut>}
        </Item>
      )}
      {onCenter && (
        <Item onSelect={onCenter}>
          <DesktopIcon name="Crosshair" />
          Center here
        </Item>
      )}
      {connections && (
        <Item
          onSelect={connections.onSelect}
          disabled={!!connections.reason}
          reason={connections.reason}
        >
          <DesktopIcon name="Waypoints" />
          Show its connections here
        </Item>
      )}
      {opening && copying && <Separator />}
      {reference && (
        <GraphNodeCopyItem label="reference" text={reference}>
          <DesktopIcon name="Copy" />
          Copy reference
        </GraphNodeCopyItem>
      )}
      {markdownLink && (
        <GraphNodeCopyItem label="Markdown link" text={markdownLink}>
          <DesktopIcon name="Link2" />
          Copy Markdown link
        </GraphNodeCopyItem>
      )}
    </>
  );
}

function GraphNodeCopyItem({
  label,
  text,
  children,
}: {
  label: string;
  text: string;
  children: ReactNode;
}) {
  const { Item } = useMenuParts();
  const copy = useCopyText();
  return <Item onSelect={() => copy(label, text)}>{children}</Item>;
}

/**
 * The rows of an empty graph canvas's right-click menu: the same four things
 * the zoom control does. Zoom in and out show the keys `GraphZoomKeys` binds.
 */
export function GraphCanvasMenuRows({
  zoom,
  onZoomOut,
  onZoomIn,
  onReset,
  onFit,
  min = GRAPH_ZOOM.min,
  max = GRAPH_ZOOM.max,
}: {
  zoom: number;
  onZoomOut: () => void;
  onZoomIn: () => void;
  onReset: () => void;
  onFit: () => void;
  min?: number;
  max?: number;
}) {
  const { Item, Shortcut } = useMenuParts();
  return (
    <>
      <Item onSelect={onZoomIn} disabled={zoom >= max - 0.001}>
        <DesktopIcon name="Plus" />
        Zoom in
        <Shortcut>{shortcutLabel("graph-zoom-in")}</Shortcut>
      </Item>
      <Item onSelect={onZoomOut} disabled={zoom <= min + 0.001}>
        <DesktopIcon name="Minus" />
        Zoom out
        <Shortcut>{shortcutLabel("graph-zoom-out")}</Shortcut>
      </Item>
      <Item onSelect={onReset}>
        <DesktopIcon name="Scan" />
        Zoom to 100%
      </Item>
      <Item onSelect={onFit}>
        <DesktopIcon name="Maximize" />
        Fit to view
      </Item>
    </>
  );
}

/**
 * Binds + (or =) and - to the canvas's Zoom in and Zoom out, the keys the
 * right-click menu shows. Render it inside a `GraphCanvas`: the keys work
 * while focus is inside the graph, or after a click in it. WebKit does not
 * focus a button or the pane on click, so focus stays on the page around the
 * canvas; a click anywhere else ends that. They never fire while typing, nor
 * with Cmd, Ctrl or Alt held (those stay page zoom).
 * Pass the same handlers and limits as the menu rows, so a key does exactly
 * what the row does, and nothing at the zoom limits where the row is disabled.
 */
export function GraphZoomKeys({
  zoom,
  onZoomIn,
  onZoomOut,
  min = GRAPH_ZOOM.min,
  max = GRAPH_ZOOM.max,
}: {
  zoom: number;
  onZoomIn: () => void;
  onZoomOut: () => void;
  min?: number;
  max?: number;
}) {
  const marker = useRef<HTMLSpanElement>(null);
  const latest = useRef({ zoom, onZoomIn, onZoomOut, min, max });
  useEffect(() => {
    latest.current = { zoom, onZoomIn, onZoomOut, min, max };
  });
  useEffect(() => {
    const canvas = marker.current?.closest<HTMLElement>(
      '[data-slot="graph-canvas"]',
    );
    if (!canvas) return;
    let clicked = false;
    const onPointerDown = (event: PointerEvent) => {
      clicked = event.target instanceof Node && canvas.contains(event.target);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      if (!(event.target instanceof Element)) return;
      if (isEditableTarget(event.target)) return;
      const inCanvas = canvas.contains(event.target);
      if (!inCanvas && !(clicked && event.target.contains(canvas))) return;
      const now = latest.current;
      if (matchesShortcut(event, "graph-zoom-in")) {
        event.preventDefault();
        if (now.zoom < now.max - 0.001) now.onZoomIn();
      } else if (matchesShortcut(event, "graph-zoom-out")) {
        event.preventDefault();
        if (now.zoom > now.min + 0.001) now.onZoomOut();
      }
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, []);
  return <span ref={marker} hidden />;
}
