import { chord, chordKeys } from "./chord";
import { useLayoutEffect, useRef, useState } from "react";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  NoteMenuRows,
  type GroupActions,
  type NoteActions,
} from "./BoardMenus";
import { wells } from "./arrange";
import type { useArrangement } from "./use-arrangement";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { Tooltip } from "@/components/ui/tooltip";
import { EmptyState } from "@/components/ui/empty-state";
import type { Note } from "./api";
import { bounds, ZOOM, type Box, type Size, type View } from "./board-view";

export type Tool = "select" | "hand" | "note" | "link" | "group";
type Arrangement = ReturnType<typeof useArrangement>;

/** The design's order; "" is no color. */
const COLORS = [
  ["", "No color"],
  ["red", "Red"],
  ["orange", "Orange"],
  ["yellow", "Yellow"],
  ["green", "Green"],
  ["teal", "Teal"],
  ["purple", "Purple"],
] as const;

/** Everything that floats over an open board. */
export function BoardChrome({
  tool,
  onTool,
  undo,
  zoom,
  slim,
  onZoom,
  onFit,
  empty,
  selected,
  boxes,
  view,
  size,
  field,
  coloring,
  onColoring,
  onColor,
  actions,
  quiet,
  tagging,
  arrangement,
  ringed,
  group,
}: {
  tool: Tool;
  onTool: (tool: Tool) => void;
  undo: {
    canUndo: boolean;
    canRedo: boolean;
    undo: () => void;
    redo: () => void;
  };
  zoom: number;
  slim: boolean;
  onZoom: (zoom: number) => void;
  onFit: () => void;
  empty: boolean;
  selected: readonly Note[];
  boxes: (notes: readonly Note[]) => Box[];
  view: View;
  size: Size;
  /** The field at the bottom. */
  field: React.ReactNode;
  /** The bar over the selection shows the colors instead of its actions. */
  coloring: boolean;
  onColoring: (coloring: boolean) => void;
  onColor: (color: string) => void;
  actions: NoteActions;
  /** Nothing floats over the selection while a note is being written. */
  quiet: boolean;
  /** Puts the tag picker on the bar's Tags button. */
  tagging: (button: React.ReactElement) => React.ReactNode;
  arrangement: Arrangement;
  /** The wholly selected group, and what its menu offers. */
  ringed: string | null;
  group: GroupActions | null;
}) {
  // A selected group's bar stands over its box, name and all.
  const anchor = () => {
    const all = boxes(selected);
    const well =
      ringed &&
      wells(selected.map((note, index) => ({ ...note, box: all[index]! }))).get(
        ringed,
      );
    return well || bounds(all);
  };
  return (
    <>
      {empty && (
        <div className="wb-void">
          <EmptyState
            anchor="center"
            icon={<DesktopIcon name="Note" size={20} />}
            title="Write the first note"
            description="Or start a Chat and see where it goes."
          />
        </div>
      )}
      <ToolRail
        tool={tool}
        onTool={onTool}
        onGroup={arrangement.group}
        canUndo={undo.canUndo}
        canRedo={undo.canRedo}
        onUndo={undo.undo}
        onRedo={undo.redo}
      />
      <ZoomBar zoom={zoom} slim={slim} onZoom={onZoom} onFit={onFit} />
      <div className="wb-dock" data-tight={size.w < 900 || undefined}>
        {field}
      </div>
      {tool === "select" && !quiet && selected.length > 0 && (
        <SelectionBar
          ids={selected.map((note) => note.id)}
          count={selected.length}
          color={
            selected.every((note) => note.color === selected[0]!.color)
              ? selected[0]!.color
              : null
          }
          coloring={coloring}
          onColoring={onColoring}
          onColor={onColor}
          actions={actions}
          linked={arrangement.linked}
          onConnect={arrangement.toggle}
          onGroup={arrangement.group}
          group={group}
          tagging={tagging}
          {...over(anchor(), view, size)}
        />
      )}
    </>
  );
}

/** Above the selection, below it at the top edge, always inside the canvas. */
function over(box: Box, view: View, size: Size) {
  const middle = view.x + (box.x + box.w / 2) * view.z;
  const top = view.y + box.y * view.z;
  const above = top - 44;
  return {
    middle,
    y: Math.min(above < 8 ? top + box.h * view.z + 8 : above, size.h - 104),
    width: size.w,
  };
}

/*
 * The open board's floating parts, drawn as the design draws them at rest. A
 * tool that has no handler yet gets one with its own ticket.
 */

function ToolRail({
  tool,
  onTool,
  canUndo,
  canRedo,
  onUndo,
  onRedo,
  onGroup,
}: {
  tool: Tool;
  onTool: (tool: Tool) => void;
  onGroup: () => void;
  canUndo: boolean;
  canRedo: boolean;
  onUndo: () => void;
  onRedo: () => void;
}) {
  const side = { tooltipSide: "right", size: "icon-compact" } as const;
  return (
    <div
      className="wb-float wb-tools"
      role="toolbar"
      aria-label="Canvas tools"
      aria-orientation="vertical"
    >
      <IconButton
        {...side}
        label="Select"
        shortcut="V"
        aria-pressed={tool === "select"}
        onClick={() => onTool("select")}
      >
        <DesktopIcon name="MousePointer2" />
      </IconButton>
      <IconButton
        {...side}
        label="Pan"
        shortcut="H"
        aria-pressed={tool === "hand"}
        onClick={() => onTool("hand")}
      >
        <DesktopIcon name="Hand" />
      </IconButton>
      <hr />
      <IconButton
        {...side}
        label="Note"
        shortcut="N"
        aria-pressed={tool === "note"}
        onClick={() => onTool("note")}
      >
        <DesktopIcon name="Note" />
      </IconButton>
      <IconButton
        {...side}
        label="Connect"
        shortcut="L"
        aria-pressed={tool === "link"}
        onClick={() => onTool("link")}
      >
        <DesktopIcon name="Spline" />
      </IconButton>
      <IconButton
        {...side}
        label="Group"
        shortcut={chordKeys("G")}
        aria-pressed={tool === "group"}
        onClick={onGroup}
      >
        <DesktopIcon name="Group" />
      </IconButton>
      <hr />
      <IconButton
        {...side}
        label="Undo"
        shortcut={chordKeys("Z")}
        disabled={!canUndo}
        onClick={onUndo}
      >
        <DesktopIcon name="Undo2" />
      </IconButton>
      <IconButton
        {...side}
        label="Redo"
        shortcut={chordKeys("Z", true)}
        disabled={!canRedo}
        onClick={onRedo}
      >
        <span className="wb-mirrored">
          <DesktopIcon name="Undo2" />
        </span>
      </IconButton>
    </div>
  );
}

export function ZoomBar({
  zoom,
  slim,
  onZoom,
  onFit,
}: {
  zoom: number;
  slim: boolean;
  onZoom: (zoom: number) => void;
  onFit: () => void;
}) {
  const percent = Math.round(zoom * 100);
  const size = { size: "icon-compact", tooltipSide: "top" } as const;
  return (
    <div className="wb-float wb-zoom" role="group" aria-label="Zoom">
      {!slim && (
        <>
          <IconButton
            {...size}
            label="Zoom out"
            shortcut="−"
            onClick={() => onZoom(zoom / ZOOM.step)}
          >
            <DesktopIcon name="Minus" />
          </IconButton>
          <Tooltip content="Zoom to 100%" side="top">
            <button
              type="button"
              className="wb-percent"
              aria-label={`Zoom ${percent}%, zoom to 100%`}
              onClick={() => onZoom(1)}
            >
              {percent}%
            </button>
          </Tooltip>
          <IconButton
            {...size}
            label="Zoom in"
            shortcut="+"
            onClick={() => onZoom(zoom * ZOOM.step)}
          >
            <DesktopIcon name="Plus" />
          </IconButton>
        </>
      )}
      <IconButton {...size} label="Fit to view" shortcut="0" onClick={onFit}>
        <DesktopIcon name="Maximize" />
      </IconButton>
    </div>
  );
}

/** The bar over selected notes. */
function SelectionBar({
  ids,
  count,
  color,
  coloring,
  onColoring,
  onColor,
  actions,
  tagging,
  middle,
  y,
  width,
  linked,
  onConnect,
  onGroup,
  group,
}: {
  linked: boolean;
  onConnect: () => void;
  onGroup: () => void;
  group: GroupActions | null;
  ids: readonly string[];
  count: number;
  color: string | null;
  coloring: boolean;
  onColoring: (coloring: boolean) => void;
  onColor: (color: string) => void;
  actions: NoteActions;
  tagging: (button: React.ReactElement) => React.ReactNode;
  middle: number;
  y: number;
  width: number;
}) {
  const bar = useRef<HTMLDivElement>(null);
  const [x, setX] = useState(middle);
  // Centred on the selection, but never past an edge or under the tools.
  useLayoutEffect(() => {
    const half = (bar.current?.offsetWidth ?? 0) / 2;
    setX(Math.max(half + 56, Math.min(middle, width - half - 8)));
  }, [middle, width, count, coloring]);
  const size = { size: "icon-compact" } as const;
  return (
    <div
      ref={bar}
      className="wb-float wb-selection"
      role="toolbar"
      aria-label="Selected notes"
      style={{ left: x, top: y }}
    >
      {coloring ? (
        COLORS.map(([value, name]) => (
          <IconButton
            {...size}
            key={name}
            label={name}
            aria-pressed={value === (color ?? "")}
            onClick={() => onColor(value)}
          >
            <i className="wb-swatch" data-color={value || undefined} />
          </IconButton>
        ))
      ) : (
        <>
          <Button variant="ghost" size="compact" onClick={actions.share}>
            <DesktopIcon name="MessageSquarePlus" size={14} />
            {count === 1 ? "Add to chat" : `Add ${count} to chat`}
            <kbd>{chord("L")}</kbd>
          </Button>
          <hr />
          <IconButton {...size} label="Color" onClick={() => onColoring(true)}>
            <i className="wb-swatch" data-color={color ?? undefined} />
          </IconButton>
          {tagging(
            <IconButton {...size} label="Tags" shortcut="T">
              <DesktopIcon name="Tag" size={14} />
            </IconButton>,
          )}
          {count === 2 && (
            <IconButton
              {...size}
              label={linked ? "Remove connector" : "Connect"}
              shortcut="L"
              aria-pressed={linked}
              onClick={onConnect}
            >
              <DesktopIcon name="Spline" size={14} />
            </IconButton>
          )}
          {count > 1 && !group && (
            <IconButton
              {...size}
              label="Group"
              shortcut={chordKeys("G")}
              onClick={onGroup}
            >
              <DesktopIcon name="Group" size={14} />
            </IconButton>
          )}
          {group && (
            <IconButton {...size} label="Ungroup" onClick={group.ungroup}>
              <DesktopIcon name="Ungroup" size={14} />
            </IconButton>
          )}
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <IconButton {...size} label="More actions" tooltipLabel="More">
                <DesktopIcon name="MoreHorizontal" size={14} />
              </IconButton>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="w-64">
              <NoteMenuRows
                ids={ids}
                full={false}
                actions={actions}
                group={group}
              />
            </DropdownMenuContent>
          </DropdownMenu>
        </>
      )}
    </div>
  );
}
