/** Pins over a picture, and picking a new region on it by pointer or keyboard. */
import { useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { Button } from "@/components/ui/button";
import { moveRegion, regionBetween, regionStyle, type Region } from "./region";

const START: Region = {
  kind: "image_region",
  x: 4500,
  y: 4500,
  width: 1000,
  height: 1000,
};

/** The same function every time: a new one would take the focus again on each update. */
const takeFocus = (node: HTMLElement | null) =>
  node?.focus({ preventScroll: true });

export type Pin = { id: string; number: number; region: Region };

/** A press that moves less than this, in pixels, marks a point. */
const POINT = 4;

/** Mounted only while picking, so nothing of an abandoned pick is left for the next. */
function Picker({
  draft,
  focused,
  onPick,
  onCancel,
}: {
  draft: Region | null;
  focused: boolean;
  onPick: (region: Region) => void;
  onCancel: () => void;
}) {
  const [cursor, setCursor] = useState<Region | null>(null);
  const start = useRef<{ x: number; y: number } | null>(null);
  const shown = cursor ?? draft;

  // The picker reaches past the picture, so a drag can start just outside it.
  const at = (event: PointerEvent<HTMLElement>) => {
    const layer = event.currentTarget.parentElement ?? event.currentTarget;
    const box = layer.getBoundingClientRect();
    return {
      x: (event.clientX - box.left) / box.width,
      y: (event.clientY - box.top) / box.height,
      box,
    };
  };
  const between = (event: PointerEvent<HTMLElement>) => {
    const from = start.current!;
    const to = at(event);
    const still =
      Math.abs(to.x - from.x) * to.box.width < POINT &&
      Math.abs(to.y - from.y) * to.box.height < POINT;
    return regionBetween(from, still ? from : to);
  };
  const keys = (event: KeyboardEvent) => {
    const moved = moveRegion(shown ?? START, event.key, event.shiftKey);
    if (moved) setCursor(moved);
    else if (event.key === "Enter") {
      // Nothing is picked that has not been on screen first.
      if (shown) onPick(shown);
      else setCursor(START);
    } else if (event.key === "Escape") onCancel();
    else return;
    event.preventDefault();
    event.stopPropagation();
  };

  return (
    <>
      <div
        className="file-regions-picker"
        role="application"
        aria-label="Pick a region. Arrows move, Shift and arrows resize, Enter confirms, Escape cancels."
        tabIndex={0}
        ref={focused ? takeFocus : undefined}
        onKeyDown={keys}
        onPointerDown={(event) => {
          if (event.button !== 0) return;
          // A page that scrolls would take the drag to move itself.
          event.stopPropagation();
          start.current = at(event);
          event.currentTarget.setPointerCapture?.(event.pointerId);
          setCursor(regionBetween(start.current, start.current));
        }}
        onPointerMove={(event) => {
          if (start.current) setCursor(between(event));
        }}
        onPointerUp={(event) => {
          if (!start.current) return;
          const picked = between(event);
          start.current = null;
          onPick(picked);
        }}
        onPointerCancel={() => {
          start.current = null;
          setCursor(null);
        }}
      />
      {shown && <DraftBox region={shown} />}
    </>
  );
}

function DraftBox({ region }: { region: Region }) {
  return (
    <span
      className="file-regions-box"
      data-draft=""
      data-point={region.width || region.height ? undefined : ""}
      data-testid="draft-region"
      style={regionStyle(region)}
    />
  );
}

export function RegionLayer({
  pins,
  active,
  onPin,
  picking,
  focused = true,
  draft,
  onPick,
  onCancel,
}: {
  pins: Pin[];
  active: string | null;
  onPin: (id: string) => void;
  picking: boolean;
  /** Whether picking here takes the keyboard; of several pages, only one does. */
  focused?: boolean;
  draft: Region | null;
  onPick: (region: Region) => void;
  onCancel: () => void;
}) {
  return (
    <div className="file-regions">
      {picking && (
        <Picker
          draft={draft}
          focused={focused}
          onPick={onPick}
          onCancel={onCancel}
        />
      )}
      {pins.map((pin) => (
        <span
          key={pin.id}
          className="file-regions-box"
          data-active={pin.id === active ? "" : undefined}
          data-point={pin.region.width || pin.region.height ? undefined : ""}
          style={regionStyle(pin.region)}
        >
          {/* Still numbered while picking, but the drag goes through it. */}
          <span className="file-regions-pin" data-still={picking || undefined}>
            <Button
              type="button"
              variant={pin.id === active ? "default" : "outline"}
              size="icon-control"
              aria-label={`Pin ${pin.number}`}
              aria-pressed={pin.id === active}
              disabled={picking}
              onClick={() => onPin(pin.id)}
            >
              {pin.number}
            </Button>
          </span>
        </span>
      ))}
      {!picking && draft && <DraftBox region={draft} />}
    </div>
  );
}
