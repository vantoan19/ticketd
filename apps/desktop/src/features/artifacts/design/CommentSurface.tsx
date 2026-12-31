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
  const from = useRef<{ x: number; y: number } | null>(null);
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
  const step = (by: number) => {
    if (!elements.length) return;
    const current = hover ? elements.indexOf(hover) : by > 0 ? -1 : 0;
    setHover(elements[(current + by + elements.length) % elements.length]!);
  };
  const keys = (event: KeyboardEvent) => {
    if (event.key === "ArrowDown" || event.key === "ArrowRight") step(1);
    else if (event.key === "ArrowUp" || event.key === "ArrowLeft") step(-1);
    else if (event.key === "Enter") pickByKey();
    else if (event.key === "Escape") onLeave();
    else return;
    event.preventDefault();
    event.stopPropagation();
  };
  const shown = drag ?? hover;

  return (
    <div
      className="design-comment"
      role="application"
      aria-label={`Comment on ${destination.title}. Arrows choose an element, Enter comments, Escape leaves comment mode.`}
      tabIndex={0}
      onKeyDown={keys}
      onFocus={() => bridge.listElements()}
      onPointerEnter={() => elements.length || bridge.listElements()}
      onPointerDown={(event) => {
        from.current = at(event);
        event.currentTarget.setPointerCapture?.(event.pointerId);
      }}
      onPointerMove={(event) => {
        const to = at(event);
        const box = from.current && between(from.current, to);
        if (box && (box.width > DRAG || box.height > DRAG)) setDrag(box);
        else setHover(elementAt(elements, to.x, to.y));
      }}
      onPointerUp={(event) => {
        if (!from.current) return;
        const to = at(event);
        const box = between(from.current, to);
        from.current = null;
        setDrag(null);
        if (box.width > DRAG || box.height > DRAG)
          onPick({ element: null, ...box });
        else pick(elementAt(elements, to.x, to.y), to.x, to.y);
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
        />
      )}
      <span className="sr-only" role="status">
        {hover ? hover.words || "Unnamed control" : ""}
      </span>
    </div>
  );
}
