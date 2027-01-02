/** One screen's share of what changed: the version before over it, and the outlines. */
import {
  useContext,
  useEffect,
  useEffectEvent,
  useRef,
  useState,
  type RefObject,
} from "react";
import {
  useHtmlPreviewBridge,
  type HtmlPreviewPart,
} from "@/features/attachments/html-preview-bridge";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import { frameSource, type Destination } from "../design-model";
import { useScreenPicture } from "../canvas/use-screen-picture";
import { ChangesContext, type Changes } from "./context";
import { framed, newParts } from "./compare";

const WIDTH = 800;
/** Room around a new part, in the page's pixels. */
const ROOM = 6;
/** A page lays out a moment after it has loaded, so it is asked twice. */
const SETTLE_MS = 300;

/** The parts of one live page, asked when it has loaded. */
function useParts(
  session: HtmlPreviewSession | null,
  frame: RefObject<HTMLIFrameElement | null>,
  element: HTMLIFrameElement | null,
) {
  const [parts, setParts] = useState<HtmlPreviewPart[] | null>(null);
  const bridge = useHtmlPreviewBridge(session, frame, { onParts: setParts });
  const ask = useEffectEvent(() => bridge.listParts());
  useEffect(() => {
    if (!element || !session) return;
    let timer = 0;
    const request = () => {
      ask();
      window.clearTimeout(timer);
      timer = window.setTimeout(ask, SETTLE_MS);
    };
    request();
    element.addEventListener("load", request);
    return () => {
      window.clearTimeout(timer);
      element.removeEventListener("load", request);
    };
  }, [element, session]);
  return element ? parts : null;
}

function OldPage({
  session,
  item,
  shown,
  onFrame,
}: {
  session: HtmlPreviewSession;
  item: Destination;
  shown: boolean;
  onFrame: (frame: HTMLIFrameElement | null) => void;
}) {
  const [source] = useState(() => frameSource(session, item.location));
  return (
    <iframe
      ref={onFrame}
      className="design-change-page"
      data-shown={shown || undefined}
      style={{ width: item.screen.width, height: item.screen.height }}
      src={source}
      aria-label={`${item.title}, before`}
      sandbox="allow-scripts allow-same-origin"
      allow="autoplay 'none'"
      referrerPolicy="no-referrer"
      scrolling="no"
      tabIndex={-1}
      inert
    />
  );
}

/** Both pages of the open screen, and what is new on the one now. */
function Compared({
  changes,
  item,
  before,
  frame,
}: {
  changes: Changes;
  item: Destination;
  before: Destination;
  frame: HTMLIFrameElement | null;
}) {
  const [oldFrame, setOldFrame] = useState<HTMLIFrameElement | null>(null);
  const oldRef = useRef<HTMLIFrameElement | null>(null);
  const newRef = useRef<HTMLIFrameElement | null>(null);
  useEffect(() => {
    oldRef.current = oldFrame;
    newRef.current = frame;
  });
  const session = changes.old!.session;
  const was = useParts(session, oldRef, oldFrame);
  const now = useParts(changes.session, newRef, frame);
  // Another size moves everything, so nothing there is new on its own.
  const sameSize =
    before.screen.width === item.screen.width &&
    before.screen.height === item.screen.height;
  const outlines =
    changes.flash && !changes.before && sameSize && was && now
      ? newParts(was, now).flatMap(
          (part) => framed(part, item.screen, ROOM) ?? [],
        )
      : [];
  return (
    <>
      {session && (
        <OldPage
          session={session}
          item={before}
          shown={changes.before}
          onFrame={setOldFrame}
        />
      )}
      {outlines.map((place, at) => (
        <span key={at} className="design-change-new" style={place} />
      ))}
    </>
  );
}

/** Away from the open screen only the pictures change places. */
function OldPicture({
  changes,
  item,
}: {
  changes: Changes;
  item: Destination;
}) {
  const { url } = useScreenPicture(changes.old!.pictures, item.id, WIDTH);
  return url ? (
    <img className="design-change-picture" src={url} alt="" draggable={false} />
  ) : null;
}

/** Beside the name of a screen that shows the version before: which one. */
export function BeforeVersion({ id }: { id: string }) {
  const changes = useContext(ChangesContext);
  if (!changes?.before || !changes.old?.destinations.has(id)) return null;
  if (!changes.different.some((each) => each.id === id)) return null;
  return (
    <span className="design-change-was">v{changes.changes.base_number}</span>
  );
}

export function ChangesMarks({
  item,
  here,
  frame,
}: {
  item: Destination;
  here: boolean;
  frame: HTMLIFrameElement | null;
}) {
  const changes = useContext(ChangesContext);
  const setHere = changes?.setHere;
  useEffect(() => {
    if (!here || !setHere) return;
    setHere(item.id);
    return () => setHere(null);
  }, [here, setHere, item.id]);
  if (!changes?.old) return null;
  if (!changes.different.some(({ id }) => id === item.id)) return null;
  const before = changes.old.destinations.get(item.id);
  if (!before)
    return changes.before ? (
      <span className="design-change-blank">
        <span data-keep-size="">Not in v{changes.changes.base_number}</span>
      </span>
    ) : null;
  if (here && changes.old.session)
    return (
      <Compared changes={changes} item={item} before={before} frame={frame} />
    );
  return changes.before ? <OldPicture changes={changes} item={item} /> : null;
}
