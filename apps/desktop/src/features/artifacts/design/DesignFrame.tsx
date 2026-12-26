import {
  useEffect,
  useRef,
  useState,
  type CSSProperties,
  type Ref,
} from "react";
import { useHtmlPreviewBridge } from "@/features/attachments/html-preview-bridge";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import { frameSource, type Destination } from "./design-model";

type Size = { width: number; height: number; scale: number };

const sized = ({ width, height, scale }: Size) => ({
  page: { width, height, transform: `scale(${scale})` },
  box: { width: width * scale, height: height * scale },
});

/** A picture of a destination: live, but out of reach of pointer and keyboard. */
export function StillFrame({
  session,
  destination,
  scale,
  loaded,
  frame,
}: {
  session: HtmlPreviewSession;
  destination: Destination;
  scale: number;
  /** Off for a frame far from view, which keeps only its place. */
  loaded: boolean;
  /** For asking the page what stands where. */
  frame?: Ref<HTMLIFrameElement> | undefined;
}) {
  const { page, box } = sized({ ...destination.screen, scale });
  return (
    <span className="design-frame" style={box}>
      {loaded && (
        <StillPage
          session={session}
          destination={destination}
          style={page}
          frame={frame}
        />
      )}
    </span>
  );
}

function StillPage({
  session,
  destination,
  style,
  frame,
}: {
  session: HtmlPreviewSession;
  destination: Destination;
  style: CSSProperties;
  frame: Ref<HTMLIFrameElement> | undefined;
}) {
  // A later session of the same contents must not load the page again, but a
  // page that comes back into view needs the session that is open then.
  const [source] = useState(() => frameSource(session, destination.location));
  return (
    <iframe
      ref={frame}
      className="design-page"
      style={style}
      src={source}
      aria-label={destination.title}
      sandbox="allow-scripts allow-same-origin"
      // A picture stays silent.
      allow="autoplay 'none'"
      referrerPolicy="no-referrer"
      tabIndex={-1}
      aria-hidden="true"
      inert
    />
  );
}

/** The played prototype. Its own controls work, and its moves are reported. */
export function PlayFrame({
  session,
  destination,
  scale,
  command,
  onReached,
  onEscape,
}: {
  session: HtmlPreviewSession;
  destination: Destination;
  scale: number;
  command: number;
  onReached: (reached: { path: string; query: string; hash: string }) => void;
  onEscape: () => void;
}) {
  const frame = useRef<HTMLIFrameElement>(null);
  // Later moves go through the bridge, so that they add nothing to history.
  const [source] = useState(() => frameSource(session, destination.location));
  const bridge = useHtmlPreviewBridge(session, frame, {
    onDestination: onReached,
    onEscape,
  });
  const followed = useRef(command);
  const { goTo } = bridge;
  useEffect(() => {
    if (followed.current === command) return;
    followed.current = command;
    const { file, query, hash } = destination.location;
    goTo({ path: file, query, hash });
  }, [command, destination, goTo]);
  const { page, box } = sized({ ...destination.screen, scale });
  return (
    <span className="design-frame" style={box}>
      <iframe
        ref={frame}
        className="design-page"
        style={page}
        src={source}
        aria-label={destination.title}
        sandbox="allow-scripts allow-same-origin allow-forms allow-modals"
        referrerPolicy="no-referrer"
      />
    </span>
  );
}
