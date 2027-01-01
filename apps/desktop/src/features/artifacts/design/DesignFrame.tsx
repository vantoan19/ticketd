import { useEffect, useRef, useState, type ReactNode } from "react";
import { useHtmlPreviewBridge } from "@/features/attachments/html-preview-bridge";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import { frameSource, type Destination } from "./design-model";

/** A step that no page ever answers for is not covered for good. */
const COVERED_MS = 4_000;

type Size = { width: number; height: number; scale: number };

const sized = ({ width, height, scale }: Size) => ({
  page: { width, height, transform: `scale(${scale})` },
  box: { width: width * scale, height: height * scale },
});

/** The played prototype. Its own controls work, and its moves are reported. */
export function PlayFrame({
  session,
  destination,
  scale,
  command,
  unfinished,
  onReached,
  onEscape,
  cover,
}: {
  session: HtmlPreviewSession;
  destination: Destination;
  scale: number;
  command: number;
  unfinished: boolean;
  onReached: (reached: { path: string; query: string; hash: string }) => void;
  onEscape: () => void;
  /** Stands over the page until it has drawn, at the start and at each step. */
  cover?: ReactNode;
}) {
  const frame = useRef<HTMLIFrameElement>(null);
  // Later moves go through the bridge, so that they add nothing to history.
  const [source] = useState(() => frameSource(session, destination.location));
  const [covered, setCovered] = useState(true);
  const [step, setStep] = useState(command);
  if (step !== command) {
    setStep(command);
    setCovered(true);
  }
  const pending = useRef(0);
  // Loaded, or moved, is not yet drawn: the page shows two frames later.
  const drawn = () => {
    cancelAnimationFrame(pending.current);
    pending.current = requestAnimationFrame(() => {
      pending.current = requestAnimationFrame(() => setCovered(false));
    });
  };
  useEffect(() => () => cancelAnimationFrame(pending.current), []);
  useEffect(() => {
    if (!covered || unfinished) return;
    const timer = setTimeout(() => setCovered(false), COVERED_MS);
    return () => clearTimeout(timer);
  }, [covered, step, unfinished]);
  const bridge = useHtmlPreviewBridge(session, frame, {
    onDestination: (reached) => {
      drawn();
      onReached(reached);
    },
    onPageFailure: () => {
      cancelAnimationFrame(pending.current);
      setCovered(true);
    },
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
        onLoad={unfinished ? undefined : drawn}
      />
      {covered && <span className="design-play-cover">{cover}</span>}
    </span>
  );
}
