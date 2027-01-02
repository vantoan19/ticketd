/**
 * The pins on one screen, each beside the top right corner of its part. Pins that
 * would lie over each other, measured where the canvas rests, stand as one.
 */
import { useContext, useState } from "react";
import type { PlaceMark } from "../preview-discussion";
import { ChangesContext } from "./changes/context";
import { CommentsContext } from "./comments/context";
import { clusterPins, PIN, restZoom } from "./comments/pins";
import { useRestView } from "./comments/use-seat";
import { placeDestination } from "./design-comments";
import { AskerMark } from "./questions/AskerMark";
import "./questions/questions.css";
import type { Destination } from "./design-model";

/** The gap between the corner of a part and the pin, on the glass. */
const GAP = 6;

export function DesignPins({
  pins,
  destination,
  onOpen,
}: {
  pins: PlaceMark[];
  destination: Destination;
  onOpen: (id: string) => void;
}) {
  const list = useContext(CommentsContext)?.list;
  const [canvas, setCanvas] = useState<Element | null>(null);
  const zoom = restZoom(useRestView(canvas));
  // A pin marks the version in front of you, so none stands on the one before.
  const before = useContext(ChangesContext)?.before;
  const here = pins.filter(
    ({ locator }) =>
      locator.kind === "design" && placeDestination(locator) === destination.id,
  );
  if (before) return null;
  return clusterPins(here, destination.screen, zoom).map((pin) => (
    <button
      key={pin.id}
      ref={(element) => {
        if (element && !canvas) setCanvas(element.closest(".design-canvas"));
      }}
      type="button"
      className="design-anchor"
      data-keep-size=""
      data-many={pin.items.length > 1 || undefined}
      data-waits={pin.waits || undefined}
      data-asks={pin.asker ? true : undefined}
      data-fresh={pin.fresh || undefined}
      data-with={pin.working || undefined}
      aria-current={pin.current || undefined}
      aria-label={pin.label}
      style={{
        left: `${pin.left}%`,
        top: `${pin.top}%`,
        translate: `${GAP}px ${pin.shift - PIN / 2}px`,
        transformOrigin: `${-GAP}px ${PIN / 2 - pin.shift}px`,
      }}
      onClick={() =>
        pin.items.length > 1 && list ? list(pin.items) : onOpen(pin.id)
      }
    >
      {pin.asker ? <AskerMark name={pin.asker} /> : pin.text}
    </button>
  ));
}
