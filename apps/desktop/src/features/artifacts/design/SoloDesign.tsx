/**
 * A Design with one page and no list of screens opens as one screen, with the
 * same tools. The page says how large it is.
 */
import { useEffect, useEffectEvent, useMemo, useRef, useState } from "react";
import { useHtmlPreviewBridge } from "@/features/attachments/html-preview-bridge";
import { previewPageUrl } from "@/features/attachments/html-preview-session";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import { useElementSize } from "./use-design";

/** The ID comments on the one screen carry. */
export const SOLO_SCREEN = "page";

/** How narrow and how wide the screen may be. */
const WIDTH = [320, 1280] as const;
/** The first height, which a page that fills the window takes. */
const FIRST_HEIGHT = [400, 900] as const;
const TALLEST = 4000;
/** A page that has not said its height by now keeps the first one. */
const WAIT_MS = 1500;
/** The canvas' margin around a screen, and the room over the field. */
const MARGIN = { x: 80, y: 148 };

const clamp = (value: number, [low, high]: readonly [number, number]) =>
  Math.min(high, Math.max(low, Math.round(value)));

function designOf(
  title: string,
  file: string,
  width: number,
  height: number,
): ArtifactDesign {
  return {
    screens: [
      {
        id: SOLO_SCREEN,
        title,
        width,
        height,
        destination: { file, query: "", hash: "" },
        page: "",
        position: null,
      },
    ],
    states: [],
    flows: [],
    pages: [],
    sections: [],
    notes: [],
    controls: [],
    omitted: [],
  };
}

/**
 * The one screen's list once its page has said its size. Until then `probe`
 * loads the page unseen, in the room `setRoom` names. Each version is measured
 * anew, and the size of the one before stands until it is. All absent without a
 * `session` and nothing measured.
 */
export function useSoloDesign(
  session: HtmlPreviewSession | null,
  /** The version the session serves. */
  versionId: string,
  title: string,
) {
  const [room, setRoom] = useState<HTMLDivElement | null>(null);
  const size = useElementSize(room);
  const page = session?.pages[0];
  const frame = useRef<HTMLIFrameElement>(null);
  // The size the page is first laid out in; a later change of the pane keeps it.
  const [first, setFirst] = useState<{ width: number; height: number }>();
  if (!first && size.width > 0 && size.height > 0)
    setFirst({
      width: clamp(size.width - MARGIN.x, WIDTH),
      height: clamp(size.height - MARGIN.y, FIRST_HEIGHT),
    });
  /** What the page of a version said, or the first height once it is too late. */
  const [said, setSaid] = useState<{ version: string; height: number }>();
  const say = (height: number) =>
    setSaid((now) =>
      now?.version === versionId ? now : { version: versionId, height },
    );
  const bridge = useHtmlPreviewBridge(session, frame, {
    onMetrics: (metrics) =>
      say(clamp(metrics.height, [first?.height ?? 0, TALLEST])),
  });
  const silent = useEffectEvent(() => say(first!.height));
  const [measured, setMeasured] = useState<{
    version: string;
    file: string;
    width: number;
    height: number;
  }>();
  const due = !!page && !!first && measured?.version !== versionId;
  useEffect(() => {
    if (!due) return;
    const timer = setTimeout(silent, WAIT_MS);
    return () => clearTimeout(timer);
  }, [due, versionId]);
  if (due && said?.version === versionId)
    setMeasured({
      version: versionId,
      file: page,
      width: first.width,
      height: said.height,
    });
  // Another version may call its page otherwise, before it is measured.
  const file = page ?? measured?.file;
  const { width, height } = measured ?? {};
  const design = useMemo(
    () =>
      file && width && height
        ? designOf(title, file, width, height)
        : undefined,
    [title, file, width, height],
  );
  const probe = due && (
    <iframe
      key={versionId}
      ref={frame}
      aria-label={title}
      className="design-solo-probe"
      style={{ width: first.width, height: first.height }}
      src={previewPageUrl(session!, page)}
      sandbox="allow-scripts allow-same-origin"
      allow="autoplay 'none'"
      referrerPolicy="no-referrer"
      tabIndex={-1}
      aria-hidden="true"
      inert
      onLoad={() => bridge.measureLayout(frame.current?.contentWindow)}
    />
  );
  return { design, probe, setRoom };
}
