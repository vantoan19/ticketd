import {
  useEffect,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
} from "react";
import type { BrowseTicket } from "@/lib/api/client";
import { ticketStatusChoices } from "./ticket-source";
import {
  builtInBoardColumns,
  columnById,
  canDropInStatusColumn,
} from "./board-columns";
import { useWorkspaceStatusColumns } from "./workspace-statuses";
import type { TicketWorkspace } from "./useTicketWorkspace";

type Gesture = {
  ticket: BrowseTicket;
  element: HTMLButtonElement;
  pointer: number;
  startX: number;
  startY: number;
  x: number;
  y: number;
  width: number;
  offsetX: number;
  offsetY: number;
  dragging: boolean;
};
/** What the board renders for a drag; the pointer position lives in the gesture. */
type Drag = Pick<Gesture, "ticket" | "width" | "offsetX" | "offsetY"> & {
  target: string | null;
  /** Where the preview starts; later moves set its position directly. */
  x: number;
  y: number;
};

type CachedColumn = {
  element: HTMLElement;
  status: string;
  left: number;
  right: number;
  body: HTMLElement | null;
  bodyTop: number;
  bodyBottom: number;
};

type BoardBoundsCache = {
  container: HTMLDivElement;
  scrollLeft: number;
  clientWidth: number;
  clientHeight: number;
  scrollWidth: number;
  childElementCount: number;
  bounds: DOMRect;
  columns: CachedColumn[];
};

/** Moves the preview without rendering: the board renders only when the target changes. */
function place(preview: HTMLElement | null, active: Gesture) {
  preview?.style.setProperty("--drag-x", `${active.x - active.offsetX}px`);
  preview?.style.setProperty("--drag-y", `${active.y - active.offsetY}px`);
}

/** Pointer geometry stays in the desktop; every drop uses the shared status action. */
export function useBoardDrag(workspace: TicketWorkspace) {
  const board = useRef<HTMLDivElement>(null);
  const columns = useWorkspaceStatusColumns();
  const latest = useRef(workspace);
  const workspaceColumns = useRef(columns);
  useEffect(() => {
    latest.current = workspace;
    workspaceColumns.current = columns;
  });
  const gesture = useRef<Gesture | null>(null);
  const suppressedClick = useRef<HTMLButtonElement | null>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  const preview = useRef<HTMLDivElement>(null);
  const shown = useRef<Drag | null>(null);

  useEffect(() => {
    let frame = 0;
    let boundsCache: BoardBoundsCache | null = null;

    function clearBoundsCache() {
      boundsCache = null;
    }

    function currentTicket(active: Gesture) {
      const targetReference = active.ticket.reference;
      for (const column of latest.current.board.columns) {
        for (const ticket of column.tickets) {
          if (ticket.reference === targetReference) return ticket;
        }
      }
      return undefined;
    }

    function readBoundsCache(container: HTMLDivElement): BoardBoundsCache {
      const {
        scrollLeft,
        clientWidth,
        clientHeight,
        scrollWidth,
        childElementCount,
      } = container;
      if (
        boundsCache &&
        boundsCache.container === container &&
        boundsCache.scrollLeft === scrollLeft &&
        boundsCache.clientWidth === clientWidth &&
        boundsCache.clientHeight === clientHeight &&
        boundsCache.scrollWidth === scrollWidth &&
        boundsCache.childElementCount === childElementCount
      ) {
        return boundsCache;
      }
      const bounds = container.getBoundingClientRect();
      const cachedColumns: CachedColumn[] = [];
      for (const element of container.querySelectorAll<HTMLElement>(
        "[data-board-status]",
      )) {
        const status = element.dataset.boardStatus;
        if (!status) continue;
        const rect = element.getBoundingClientRect();
        const body = element.querySelector<HTMLElement>(".board-column-body");
        const bodyRect = body?.getBoundingClientRect();
        cachedColumns.push({
          element,
          status,
          left: rect.left,
          right: rect.right,
          body,
          bodyTop: bodyRect?.top ?? 0,
          bodyBottom: bodyRect?.bottom ?? 0,
        });
      }
      boundsCache = {
        container,
        scrollLeft,
        clientWidth,
        clientHeight,
        scrollWidth,
        childElementCount,
        bounds,
        columns: cachedColumns,
      };
      return boundsCache;
    }

    function columnAt(active: Gesture): CachedColumn | null {
      const container = board.current;
      if (!container) return null;
      const cache = readBoundsCache(container);
      const { bounds } = cache;
      if (
        active.x < bounds.left ||
        active.x >= bounds.right ||
        active.y < bounds.top ||
        active.y >= bounds.bottom
      ) {
        return null;
      }
      for (const column of cache.columns) {
        if (active.x >= column.left && active.x < column.right) return column;
      }
      return null;
    }

    function destination(
      ticket: BrowseTicket | undefined,
      column: CachedColumn | null,
    ) {
      const status = column?.status;
      if (
        !ticket ||
        ticket.trashed ||
        latest.current.statusAction.pending.has(ticket.reference) ||
        latest.current.statusAction.review?.ticket.reference ===
          ticket.reference ||
        !status
      )
        return null;
      const source = latest.current.board.source ?? builtInBoardColumns;
      const target = columnById(source, status);
      if (
        status === source.columnOf(ticket) ||
        !canDropInStatusColumn(
          ticket,
          target,
          latest.current.projects,
          workspaceColumns.current,
          source.namedWorkflow,
        ) ||
        !ticketStatusChoices(ticket).includes(target.kind)
      )
        return null;
      return status;
    }

    function show(active: Gesture) {
      const liveTicket = currentTicket(active);
      const ticket = liveTicket ?? active.ticket;
      const column = columnAt(active);
      const target = destination(liveTicket, column);
      const last = shown.current;
      if (last && last.ticket === ticket && last.target === target)
        return place(preview.current, active);
      shown.current = {
        ticket,
        target,
        width: active.width,
        offsetX: active.offsetX,
        offsetY: active.offsetY,
        x: active.x,
        y: active.y,
      };
      setDrag(shown.current);
      place(preview.current, active);
    }

    function hide() {
      shown.current = null;
      setDrag(null);
    }

    function edgeSpeed(position: number, start: number, end: number) {
      const edge = Math.min(40, (end - start) / 3);
      if (position < start + edge) return -18 * (1 - (position - start) / edge);
      if (position > end - edge) return 18 * (1 - (end - position) / edge);
      return 0;
    }

    function edgeSpeeds(active: Gesture, container: HTMLDivElement) {
      const cache = readBoundsCache(container);
      const column = columnAt(active);
      if (!column) return { dx: 0, dy: 0, column: null as CachedColumn | null };
      const dx = edgeSpeed(active.x, cache.bounds.left, cache.bounds.right);
      const dy = column.body
        ? edgeSpeed(active.y, column.bodyTop, column.bodyBottom)
        : 0;
      return { dx, dy, column };
    }

    function scroll() {
      frame = 0;
      const active = gesture.current;
      const container = board.current;
      if (!active?.dragging || !container) return;
      const { dx, dy, column } = edgeSpeeds(active, container);
      if (dx === 0 && dy === 0) return;
      if (column) {
        if (dx !== 0) {
          container.scrollLeft = Math.max(
            0,
            Math.min(
              container.scrollWidth - container.clientWidth,
              container.scrollLeft + dx,
            ),
          );
        }
        if (dy !== 0 && column.body) {
          column.body.scrollTop = Math.max(
            0,
            Math.min(
              column.body.scrollHeight - column.body.clientHeight,
              column.body.scrollTop + dy,
            ),
          );
        }
      }
      show(active);
      frame = requestAnimationFrame(scroll);
    }

    function stopScrolling() {
      cancelAnimationFrame(frame);
      frame = 0;
    }

    function move(event: PointerEvent) {
      const active = gesture.current;
      if (!active || event.pointerId !== active.pointer) return;
      active.x = event.clientX;
      active.y = event.clientY;
      if (
        !active.dragging &&
        Math.hypot(active.x - active.startX, active.y - active.startY) < 6
      )
        return;
      if (!active.dragging) {
        clearBoundsCache();
      }
      active.dragging = true;
      suppressedClick.current = active.element;
      event.preventDefault();
      show(active);
      const container = board.current;
      if (!frame && container) {
        const { dx, dy } = edgeSpeeds(active, container);
        if (dx !== 0 || dy !== 0) {
          frame = requestAnimationFrame(scroll);
        }
      }
    }

    function finish(event: PointerEvent) {
      const active = gesture.current;
      if (!active || event.pointerId !== active.pointer) return;
      gesture.current = null;
      stopScrolling();
      hide();
      if (!active.dragging) {
        clearBoundsCache();
        return;
      }
      active.x = event.clientX;
      active.y = event.clientY;
      const ticket = currentTicket(active);
      const status = destination(ticket, columnAt(active));
      clearBoundsCache();
      active.element.focus({ preventScroll: true });
      if (status && ticket)
        void latest.current.statusAction.choose(ticket, status);
    }

    function cancel() {
      const active = gesture.current;
      gesture.current = null;
      stopScrolling();
      clearBoundsCache();
      hide();
      if (active?.dragging) active.element.focus({ preventScroll: true });
    }

    function escape(event: KeyboardEvent) {
      if (event.key === "Escape" && gesture.current) {
        event.preventDefault();
        cancel();
      }
    }

    function pointerCancel(event: PointerEvent) {
      if (event.pointerId === gesture.current?.pointer) cancel();
    }

    window.addEventListener("pointermove", move, { passive: false });
    window.addEventListener("pointerup", finish);
    window.addEventListener("pointercancel", pointerCancel);
    window.addEventListener("blur", cancel);
    window.addEventListener("keydown", escape);
    window.addEventListener("resize", clearBoundsCache);
    return () => {
      stopScrolling();
      clearBoundsCache();
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", finish);
      window.removeEventListener("pointercancel", pointerCancel);
      window.removeEventListener("blur", cancel);
      window.removeEventListener("keydown", escape);
      window.removeEventListener("resize", clearBoundsCache);
    };
  }, []);

  return {
    board,
    preview,
    drag,
    start(event: ReactPointerEvent<HTMLButtonElement>, ticket: BrowseTicket) {
      suppressedClick.current = null;
      if (
        event.button !== 0 ||
        event.pointerType === "touch" ||
        ticket.trashed ||
        workspace.statusAction.pending.has(ticket.reference) ||
        workspace.statusAction.review?.ticket.reference === ticket.reference
      )
        return;
      const rect = event.currentTarget.getBoundingClientRect();
      gesture.current = {
        ticket,
        element: event.currentTarget,
        pointer: event.pointerId,
        startX: event.clientX,
        startY: event.clientY,
        x: event.clientX,
        y: event.clientY,
        width: rect.width,
        offsetX: event.clientX - rect.left,
        offsetY: event.clientY - rect.top,
        dragging: false,
      };
      event.currentTarget.setPointerCapture?.(event.pointerId);
    },
    open(element: HTMLButtonElement, detail: number) {
      if (detail > 0 && suppressedClick.current === element) {
        suppressedClick.current = null;
        return false;
      }
      return true;
    },
  };
}
