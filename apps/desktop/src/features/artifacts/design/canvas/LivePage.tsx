import {
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import { useHtmlPreviewBridge } from "@/features/attachments/html-preview-bridge";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import { ProposalContext } from "./proposal";
import { frameSource, type Destination } from "../design-model";

/** Keeps the picture visible until the live page is ready to replace it. */
export function LivePage({
  session,
  item,
  label = item.title,
  style,
  onFrame,
}: {
  session: HtmlPreviewSession;
  item: Destination;
  label?: string;
  style?: CSSProperties;
  onFrame?: (frame: HTMLIFrameElement | null) => void;
}) {
  const [source] = useState(() => frameSource(session, item.location));
  const [drawn, setDrawn] = useState(false);
  const frame = useRef<HTMLIFrameElement | null>(null);
  const setFrame = useCallback(
    (node: HTMLIFrameElement | null) => {
      frame.current = node;
      onFrame?.(node);
    },
    [onFrame],
  );
  const proposed = useContext(ProposalContext)?.shown;
  const report =
    proposed?.session?.token === session.token && proposed.screen === item.id
      ? proposed.onDisplay
      : undefined;
  const pending = useRef(0);
  const show = () => {
    cancelAnimationFrame(pending.current);
    // Loaded is not yet drawn: the page shows two frames later.
    pending.current = requestAnimationFrame(() => {
      pending.current = requestAnimationFrame(() => {
        setDrawn(true);
        report?.(true);
      });
    });
  };
  useHtmlPreviewBridge(session, frame, {
    onDestination: show,
    onPageFailure: () => {
      cancelAnimationFrame(pending.current);
      setDrawn(false);
      report?.(false);
    },
  });
  useEffect(() => () => cancelAnimationFrame(pending.current), []);
  return (
    <iframe
      ref={setFrame}
      className="design-page"
      data-drawn={drawn || undefined}
      src={source}
      style={style}
      aria-label={label}
      sandbox="allow-scripts allow-same-origin"
      allow="autoplay 'none'"
      referrerPolicy="no-referrer"
      scrolling="no"
      tabIndex={-1}
      aria-hidden="true"
      inert
    />
  );
}
