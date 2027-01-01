/**
 * Looks for the parts that earlier comments were made on. It opens one page of this
 * version at a time, out of sight, until every comment has its answer.
 */
import { useEffect, useEffectEvent, useMemo, useRef, useState } from "react";
import {
  useHtmlPreviewBridge,
  type HtmlPreviewElement,
} from "@/features/attachments/html-preview-bridge";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import type { OlderPin } from "../../preview-discussion";
import { placeDestination, type DesignPlace } from "../design-comments";
import { destinationsOf, frameSource, type Destination } from "../design-model";
import { isDesignPlace } from "../comments/part";
import { partFor } from "./compare";
import { keepPlace, placeOn, useMoves } from "./pin-moves";

const SETTLE_MS = 300;
const SCALE = 10_000;

function on(
  destination: Destination,
  place: DesignPlace,
  part: HtmlPreviewElement,
): DesignPlace {
  const { width, height } = destination.screen;
  const share = (value: number, of: number) =>
    Math.round(Math.min(1, Math.max(0, value / of)) * SCALE);
  return {
    ...place,
    selector: part.selector,
    x: share(part.x, width),
    y: share(part.y, height),
    width: share(part.width, width),
    height: share(part.height, height),
  };
}

function Probe({
  session,
  destination,
  onParts,
}: {
  session: HtmlPreviewSession;
  destination: Destination;
  onParts: (parts: HtmlPreviewElement[]) => void;
}) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [source] = useState(() => frameSource(session, destination.location));
  const bridge = useHtmlPreviewBridge(session, frame, { onElements: onParts });
  const ask = useEffectEvent(() => bridge.listElements());
  useEffect(() => {
    const element = frame.current!;
    let timer = 0;
    // Its parts are asked once it has had a moment to lay itself out.
    const request = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(ask, SETTLE_MS);
    };
    element.addEventListener("load", request);
    return () => {
      window.clearTimeout(timer);
      element.removeEventListener("load", request);
    };
  }, []);
  return (
    <iframe
      ref={frame}
      className="design-probe"
      style={{
        width: destination.screen.width,
        height: destination.screen.height,
      }}
      src={source}
      sandbox="allow-scripts allow-same-origin"
      allow="autoplay 'none'"
      referrerPolicy="no-referrer"
      tabIndex={-1}
      aria-hidden="true"
      inert
    />
  );
}

export function PinProbe({
  versionId,
  design,
  session,
  pins,
}: {
  versionId: string;
  design: ArtifactDesign;
  session: HtmlPreviewSession;
  pins: Pick<OlderPin, "id" | "locator">[] | undefined;
}) {
  useMoves();
  const destinations = useMemo(() => destinationsOf(design), [design]);
  const unknown = (pins ?? []).flatMap(({ id, locator }) =>
    isDesignPlace(locator) && placeOn(versionId, id) === undefined
      ? [{ id, place: locator, on: placeDestination(locator) }]
      : [],
  );
  const waiting = unknown.filter(({ place }) => place.selector);
  // An area or a whole screen has no part to look for: it stays with its screen.
  const areas = unknown.filter(
    ({ place, on }) => !place.selector && destinations.has(on),
  );
  const next = waiting.find((each) => destinations.has(each.on));
  // A screen that is gone takes its comments with it: they stay where they were.
  const lost = unknown
    .filter((each) => !destinations.has(each.on))
    .map((each) => each.id)
    .join("\n");
  useEffect(() => {
    if (lost) for (const id of lost.split("\n")) keepPlace(versionId, id, null);
  }, [lost, versionId]);
  useEffect(() => {
    for (const { id, place } of areas) keepPlace(versionId, id, place);
  });
  if (!next) return null;
  const destination = destinations.get(next.on)!;
  return (
    <Probe
      key={`${versionId}/${next.on}`}
      session={session}
      destination={destination}
      onParts={(parts) => {
        for (const each of waiting.filter(({ on: at }) => at === next.on)) {
          const part = partFor(each.place, parts);
          keepPlace(
            versionId,
            each.id,
            part && on(destination, each.place, part),
          );
        }
      }}
    />
  );
}
