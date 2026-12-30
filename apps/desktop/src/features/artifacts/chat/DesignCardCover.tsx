import { useEffect, useState, type ReactNode } from "react";
import { destinationsOf } from "../design/design-model";
import { StillFrame } from "../design/DesignFrame";
import { useDesignPreview, useElementSize } from "../design/use-design";

/** The design's cover: how tall a screen stands, and the room around them. */
const HEIGHT = 152;
const INSET = 14;
const GAP = 12;

/**
 * The first three screens of exactly this version, drawn as still frames. The
 * preview is open only while the card is within a screen of the conversation's
 * view; `fallback` stands until then, and whenever the screens cannot be drawn.
 */
export function DesignCardCover({
  artifactId,
  versionId,
  fallback,
}: {
  artifactId: string;
  versionId: string;
  fallback: ReactNode;
}) {
  const [element, setElement] = useState<HTMLSpanElement | null>(null);
  const near = useNearScroller(element);
  return (
    <span
      className="chat-artifact-cover is-screens"
      aria-hidden="true"
      ref={setElement}
    >
      {near ? (
        <Screens
          artifactId={artifactId}
          versionId={versionId}
          fallback={fallback}
          element={element}
        />
      ) : (
        fallback
      )}
    </span>
  );
}

function Screens({
  artifactId,
  versionId,
  fallback,
  element,
}: {
  artifactId: string;
  versionId: string;
  fallback: ReactNode;
  element: HTMLElement | null;
}) {
  const { preview } = useDesignPreview(artifactId, versionId);
  const { width } = useElementSize(element);
  if (
    preview.state !== "open" ||
    preview.status.status !== "ready" ||
    !preview.session ||
    width === 0
  )
    return fallback;
  const { session } = preview;
  const { design } = preview.status;
  const screens = design.screens.slice(0, 3);
  const destinations = destinationsOf(design);
  const screenWidth = screens.reduce((sum, screen) => sum + screen.width, 0);
  const room = width - 2 * INSET - GAP * (screens.length - 1);
  if (room <= 0 || screenWidth === 0) return fallback;
  const scale = Math.min(
    HEIGHT / Math.max(...screens.map((screen) => screen.height)),
    room / screenWidth,
  );
  return screens.map((screen) => (
    <StillFrame
      key={screen.id}
      session={session}
      destination={destinations.get(screen.id)!}
      scale={scale}
      loaded
    />
  ));
}

/** Two-way: near the conversation's view now, not merely once. */
function useNearScroller(element: Element | null) {
  const supported = typeof IntersectionObserver !== "undefined";
  const [near, setNear] = useState(!supported);
  useEffect(() => {
    if (!supported || !element) return;
    const observer = new IntersectionObserver(
      (entries) => {
        const last = entries.at(-1);
        if (last) setNear(last.isIntersecting);
      },
      // The margin only reaches past the box that scrolls when it is the root.
      { root: element.closest(".chat-scroll"), rootMargin: "100% 0px" },
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, [element, supported]);
  return near;
}
