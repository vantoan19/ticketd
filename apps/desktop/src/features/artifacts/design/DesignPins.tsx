import type { PlaceMark } from "../preview-discussion";
import { placeDestination } from "./design-comments";

const PARTS = 100;

/** The pins on one destination's frame, each at the point it was made. */
export function DesignPins({
  pins,
  destination,
  onOpen,
}: {
  pins: PlaceMark[];
  destination: string;
  onOpen: (id: string) => void;
}) {
  return pins.map(({ id, number, locator, count, current, waits }) =>
    locator.kind === "design" && placeDestination(locator) === destination ? (
      <button
        key={id}
        type="button"
        className="design-anchor"
        data-keep-size=""
        data-many={count > 1 || undefined}
        data-waits={waits || undefined}
        aria-current={current || undefined}
        aria-label={`Comment ${number} on ${locator.words || "a region"}${
          count > 1 ? `, ${count} open` : ""
        }${waits ? ". Waits for Send" : ""}`}
        style={{
          left: `${(locator.x + locator.width) / PARTS}%`,
          top: `${locator.y / PARTS}%`,
        }}
        onClick={() => onOpen(id)}
      >
        {number}
      </button>
    ) : null,
  );
}
