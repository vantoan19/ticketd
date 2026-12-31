/**
 * Comment mode over one frame: it takes the pointer and the keyboard itself, so the
 * page is never activated, and asks the page only what stands where.
 */
import {
  useEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
  type RefObject,
} from "react";
import {
  useHtmlPreviewBridge,
  type HtmlPreviewElement,
} from "@/features/attachments/html-preview-bridge";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import { elementAt } from "./design-comments";
import type { Destination } from "./design-model";

/** A shorter drag is a click. */
const DRAG = 6;

export type Target =
  | { element: HtmlPreviewElement; x: number; y: number }
  | {
      element: null;
      x: number;
      y: number;
      width?: number;
      height?: number;
    };

type Box = { x: number; y: number; width: number; height: number };

export function CommentSurface({
  session,
  destination,
  frame,
  onPick,
  onLeave,
}: {
  session: HtmlPreviewSession;
  destination: Destination;
  frame: RefObject<HTMLIFrameElement | null>;
  onPick: (target: Target) => void;
  onLeave: () => void;
}) {
  const [elements, setElements] = useState<HtmlPreviewElement[]>([]);
  const [hover, setHover] = useState<HtmlPreviewElement | null>(null);
  const [drag, setDrag] = useState<Box | null>(null);
  const from = useRef<{
    x: number;
    y: number;
    /** On the glass: the surface itself moves under a drag that pans. */
    client: [number, number];
    area: boolean;
  } | null>(null);
  const bridge = useHtmlPreviewBridge(session, frame, {
    onElements: setElements,
  });
  const ask = useRef(bridge.listElements);
  useEffect(() => {
    ask.current = bridge.listElements;
  });
  // The page may still be loading, so it is asked again when it has.
  useEffect(() => {
    const element = frame.current;
    const request = () => ask.current();
    request();
    element?.addEventListener("load", request);
    return () => element?.removeEventListener("load", request);
  }, [frame]);

  const at = (event: PointerEvent<HTMLElement>) => {
    // The canvas scales the surface, so its drawn box says how much.
    const box = event.currentTarget.getBoundingClientRect();
    const scale = box.width / destination.screen.width || 1;
    return {
      x: (event.clientX - box.left) / scale,
      y: (event.clientY - box.top) / scale,
    };
  };
  const between = (
    a: { x: number; y: number },
    b: { x: number; y: number },
  ) => ({
    x: Math.min(a.x, b.x),
    y: Math.min(a.y, b.y),
    width: Math.abs(a.x - b.x),
    height: Math.abs(a.y - b.y),
  });
  const pick = (element: HtmlPreviewElement | null, x: number, y: number) =>
    onPick({ element, x, y });
  // The keyboard pins toward the lower right of the element, clear of its words.
  const pickByKey = () =>
    hover &&
    pick(hover, hover.x + hover.width * 0.82, hover.y + hover.height * 0.6);
  const whole = () =>
    onPick({
      element: null,
      x: 0,
      y: 0,
      width: destination.screen.width,
      height: destination.screen.height,
    });
  const step = (by: number) => {
    if (!elements.length) return;
    const current = hover ? elements.indexOf(hover) : by > 0 ? -1 : 0;
    setHover(elements[(current + by + elements.length) % elements.length]!);
  };
  const keys = (event: KeyboardEvent<HTMLElement>) => {
    // F2 writes the words of the part, as a double-click on them does.
    if (event.key === "F2" && hover) {
      // The box is there for words that cannot be written in place.
      pickByKey();
      event.currentTarget.dispatchEvent(
        new CustomEvent("design-write", {
          bubbles: true,
          detail: {
            x: hover.x + hover.width / 2,
            y: hover.y + hover.height / 2,
          },
        }),
      );
    } else if (event.key === "ArrowDown" || event.key === "ArrowRight") step(1);
    else if (event.key === "ArrowUp" || event.key === "ArrowLeft") step(-1);
    else if (event.key === "Enter") {
      if (hover) pickByKey();
      else whole();
    } else if (event.key === "Tab") {
      // Tab walks through the parts in reading order and leaves at either end.
      const next =
        (hover
          ? elements.indexOf(hover)
          : event.shiftKey
            ? elements.length
            : -1) + (event.shiftKey ? -1 : 1);
      if (next < 0 || next >= elements.length) return;
      setHover(elements[next]!);
    } else if (event.key === "Escape") onLeave();
    else return;
    event.preventDefault();
    event.stopPropagation();
  };
  const shown = drag ?? hover;

  return (
    <div
      className="design-point"
      role="application"
      aria-label={`Comment on ${destination.title}. Tab chooses a part, Enter comments. Hold Shift and drag to mark an area.`}
      tabIndex={0}
      onKeyDown={keys}
      onFocus={() => bridge.listElements()}
      onPointerEnter={() => elements.length || bridge.listElements()}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        // With Shift the drag is an area; without, the canvas moves you around.
        from.current = {
          ...at(event),
          client: [event.clientX, event.clientY],
          area: event.shiftKey,
        };
        if (!event.shiftKey) return;
        event.stopPropagation();
        event.currentTarget.setPointerCapture?.(event.pointerId);
      }}
      onPointerMove={(event) => {
        const to = at(event);
        const box = from.current && between(from.current, to);
        if (
          box &&
          from.current!.area &&
          (box.width > DRAG || box.height > DRAG)
        )
          setDrag(box);
        else if (!from.current) setHover(elementAt(elements, to.x, to.y));
      }}
      onPointerUp={(event) => {
        if (!from.current) return;
        const { area, client } = from.current;
        const to = at(event);
        const box = between(from.current, to);
        from.current = null;
        setDrag(null);
        const dragged =
          Math.hypot(event.clientX - client[0], event.clientY - client[1]) >
          DRAG;
        if (dragged) {
          if (area) onPick({ element: null, ...box });
          return;
        }
        const element = elementAt(elements, to.x, to.y);
        if (element) pick(element, to.x, to.y);
        else whole();
      }}
      onPointerCancel={() => {
        from.current = null;
        setDrag(null);
      }}
    >
      {shown && (
        <span
          className="design-comment-target"
          style={{
            left: shown.x,
            top: shown.y,
            width: shown.width,
            height: shown.height,
          }}
        >
          {!drag && hover?.name && <b data-keep-size="">{hover.name}</b>}
        </span>
      )}
      <span className="sr-only" role="status">
        {hover ? (hover.name ?? hover.words) || "Unnamed control" : ""}
      </span>
    </div>
  );
}
