/**
 * Looks for the parts that earlier comments were made on. It opens one page of this
 * version at a time, out of sight, until every comment has its answer. Where only the
 * address would tell, it also reads the page the comment was made on.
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
import { useDesignPreview } from "../use-design";
import { isDesignPlace } from "../comments/part";
import { partFor, reworded } from "./compare";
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

/** The page a comment was made on, as far as it can still be read. */
function Before({
  artifactId,
  versionId,
  on,
  onParts,
}: {
  artifactId: string;
  versionId: string;
  on: string;
  onParts: (parts: HtmlPreviewElement[]) => void;
}) {
  const { preview } = useDesignPreview(artifactId, versionId);
  const here = preview.state === "open" && preview.versionId === versionId;
  const design =
    here && preview.status.status === "ready" ? preview.status.design : null;
  const destination = design && destinationsOf(design).get(on);
  const session = here ? preview.session : null;
  // Without its page there is only the address to go by.
  const unreadable =
    preview.state === "failed" ||
    (here && preview.status.status !== "ready") ||
    (!!design && !destination);
  const none = useEffectEvent(() => onParts([]));
  useEffect(() => {
    if (unreadable) none();
  }, [unreadable]);
  if (!session || !destination) return null;
  return (
    <Probe session={session} destination={destination} onParts={onParts} />
  );
}

export function PinProbe({
  artifactId,
  versionId,
  design,
  session,
  pins,
}: {
  artifactId: string;
  versionId: string;
  design: ArtifactDesign;
  session: HtmlPreviewSession;
  pins: Pick<OlderPin, "id" | "locator" | "versionId">[] | undefined;
}) {
  useMoves();
  /** The parts of pages comments were made on, by version and page. */
  const [was, setWas] = useState<Record<string, HtmlPreviewElement[]>>({});
  /** The comment whose own page is needed before it has an answer. */
  const [asking, setAsking] = useState<{ version: string; on: string }>();
  const destinations = useMemo(() => destinationsOf(design), [design]);
  const unknown = (pins ?? []).flatMap((pin) =>
    isDesignPlace(pin.locator) && placeOn(versionId, pin.id) === undefined
      ? [
          {
            id: pin.id,
            place: pin.locator,
            on: placeDestination(pin.locator),
            made: pin.versionId,
          },
        ]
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
  if (asking && asking.on === next.on && !was[`${asking.version}/${next.on}`])
    return (
      <Before
        key={`${asking.version}/${asking.on}`}
        artifactId={artifactId}
        versionId={asking.version}
        on={asking.on}
        onParts={(parts) =>
          setWas((now) => ({
            ...now,
            [`${asking.version}/${asking.on}`]: parts,
          }))
        }
      />
    );
  const destination = destinations.get(next.on)!;
  return (
    <Probe
      key={`${versionId}/${next.on}`}
      session={session}
      destination={destination}
      onParts={(parts) => {
        for (const each of waiting.filter(({ on: at }) => at === next.on)) {
          const before = was[`${each.made}/${each.on}`];
          const part = partFor(each.place, parts, before);
          if (part && !before && reworded(each.place, part)) {
            setAsking({ version: each.made, on: each.on });
            continue;
          }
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
