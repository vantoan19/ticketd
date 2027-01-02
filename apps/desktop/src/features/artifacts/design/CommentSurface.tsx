/**
 * Comment mode over one frame: it takes the pointer and the keyboard itself, so the
 * page is never activated, and asks the page only what stands where.
 */
import {
  useContext,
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
import { CommentsContext } from "./comments/context";
import { nameSide } from "./comments/part";
import { elementAt } from "./design-comments";
import type { Destination } from "./design-model";

/** A shorter drag is a click. */
const DRAG = 5;
/** How long a click waits for the page to say what stands where. */
const ANSWER_MS = 1_000;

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
  onLeave: () => boolean;
}) {
  const [elements, setElements] = useState<HtmlPreviewElement[]>([]);
  const [hover, setHover] = useState<HtmlPreviewElement | null>(null);
  const [drag, setDrag] = useState<Box | null>(null);
  const from = useRef<{
    x: number;
    y: number;
    client: [number, number];
  } | null>(null);
  // While a box is open its outline says which part; nothing else is named.
  const boxed = !!useContext(CommentsContext)?.open;
  const presses = useRef(0);
  // A click that came before the page's first answer waits for it.
  const answered = useRef(false);
  const waiting = useRef<{
    take: (parts: HtmlPreviewElement[]) => void;
    timer: number;
  } | null>(null);
  const bridge = useHtmlPreviewBridge(session, frame, {
    onElements: (parts) => {
      answered.current = true;
      setElements(parts);
      const click = waiting.current;
      if (!click) return;
      waiting.current = null;
      window.clearTimeout(click.timer);
      click.take(parts);
    },
  });
  useEffect(() => () => window.clearTimeout(waiting.current?.timer), []);
  const ask = useRef(bridge.listElements);
  useEffect(() => {
    ask.current = bridge.listElements;
  });
  // A box that closes gives the keys back to the screen, where they were.
  const surface = useRef<HTMLDivElement>(null);
  const had = useRef(boxed);
  // The parts are still known then, so the page is not asked again.
  const returning = useRef(false);
  useEffect(() => {
    if (had.current && !boxed && document.activeElement === document.body) {
      returning.current = true;
      surface.current?.focus({ preventScroll: true });
      returning.current = false;
    }
    had.current = boxed;
  }, [boxed]);
  // The page may still be loading, so it is asked again when it has.
  useEffect(() => {
    const element = frame.current;
    // Version history can replace the live page before its ref update reaches us.
    if (!element?.isConnected) return;
    const request = () => {
      if (element.isConnected) ask.current();
    };
    request();
    element.addEventListener("load", request);
    return () => element.removeEventListener("load", request);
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
  /** On the glass: up to five pixels is still a click. */
  const dragged = (event: PointerEvent) =>
    !!from.current &&
    Math.hypot(
      event.clientX - from.current.client[0],
      event.clientY - from.current.client[1],
    ) >= DRAG;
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
  const stopDrawing = () => {
    from.current = null;
    setDrag(null);
  };
  const keys = (event: KeyboardEvent<HTMLElement>) => {
    // Arrows go from screen to screen, so they pass to the canvas.
    if (event.key === "Escape" && from.current) stopDrawing();
    // F2 writes the words of the part, as a double-click on them does.
    else if (event.key === "F2" && hover) {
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
    } else if (event.key === "Enter") {
      if (hover) pickByKey();
      else whole();
    } else if (event.key === "Tab") {
      // Tab walks through the parts in reading order and leaves at either end.
      // The page may have been asked again, so a part is known by its place.
      const next =
        (hover
          ? elements.findIndex((each) => each.selector === hover.selector)
          : event.shiftKey
            ? elements.length
            : -1) + (event.shiftKey ? -1 : 1);
      if (next < 0 || next >= elements.length) return;
      setHover(elements[next]!);
    } else if (event.key === "Escape") {
      // With nothing open, comment mode ends and the screen keeps the keys.
      if (!onLeave())
        surface.current
          ?.closest("[data-screen]")
          ?.querySelector<HTMLElement>(".design-screen-pick")
          ?.focus({ preventScroll: true });
    } else return;
    event.preventDefault();
    event.stopPropagation();
  };
  const shown = drag ?? (boxed ? null : hover);

  return (
    <div
      ref={surface}
      className="design-point"
      role="application"
      aria-label={`Comment on ${destination.title}. Tab chooses a part, Enter comments. Click a part, or drag to mark an area.`}
      tabIndex={0}
      onKeyDown={keys}
      onFocus={() => {
        if (!returning.current) bridge.listElements();
      }}
      onPointerEnter={() => elements.length || bridge.listElements()}
      onPointerDown={(event) => {
        // The middle button and Space and drag still move the canvas.
        if (event.button !== 0) return;
        if (event.currentTarget.closest("[data-space]")) return;
        event.stopPropagation();
        presses.current += 1;
        // WebKit gives a pressed element no focus, and Escape ends a drag.
        event.currentTarget.focus({ preventScroll: true });
        event.currentTarget.setPointerCapture?.(event.pointerId);
        from.current = {
          ...at(event),
          client: [event.clientX, event.clientY],
        };
      }}
      // A double-click on the screen's name opens it, and its second click lands
      // here: it belongs to that press, not to a part of the page.
      onMouseDown={(event) => {
        if (event.detail > 1 && presses.current === 1) from.current = null;
      }}
      onPointerMove={(event) => {
        const to = at(event);
        if (!from.current) setHover(elementAt(elements, to.x, to.y));
        else if (dragged(event)) setDrag(between(from.current, to));
      }}
      onPointerUp={(event) => {
        if (!from.current) return;
        const moved = dragged(event);
        const to = at(event);
        const box = between(from.current, to);
        stopDrawing();
        if (moved) {
          onPick({ element: null, ...box });
          return;
        }
        const take = (parts: HtmlPreviewElement[]) => {
          const element = elementAt(parts, to.x, to.y);
          // Where the keys go on from, once the box is closed.
          setHover(element);
          if (element) pick(element, to.x, to.y);
          else whole();
        };
        if (answered.current) return take(elements);
        window.clearTimeout(waiting.current?.timer);
        waiting.current = {
          take,
          timer: window.setTimeout(() => {
            waiting.current = null;
            take([]);
          }, ANSWER_MS),
        };
        bridge.listElements();
      }}
      onPointerCancel={stopDrawing}
    >
      {shown && (
        <span
          className="design-comment-target"
          data-area={drag ? "" : undefined}
          style={{
            left: shown.x,
            top: shown.y,
            width: shown.width,
            height: shown.height,
          }}
        >
          {!drag && hover?.name && (
            <b
              data-keep-size=""
              data-side={nameSide(hover, elements, destination.screen)}
            >
              {hover.name}
            </b>
          )}
        </span>
      )}
      <span className="sr-only" role="status">
        {drag
          ? "Marking an area"
          : hover
            ? (hover.name ?? hover.words) || "Unnamed control"
            : ""}
      </span>
    </div>
  );
}
