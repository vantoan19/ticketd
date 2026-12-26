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

export function RegionLayer({
  pins,
  active,
  onPin,
  picking,
  draft,
  onPick,
  onCancel,
}: {
  pins: Pin[];
  active: string | null;
  onPin: (id: string) => void;
  picking: boolean;
  draft: Region | null;
  onPick: (region: Region) => void;
  onCancel: () => void;
}) {
  const [cursor, setCursor] = useState<Region | null>(null);
  const start = useRef<{ x: number; y: number } | null>(null);
  const shown = picking ? (cursor ?? draft ?? START) : draft;

  const at = (event: PointerEvent<HTMLElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    return {
      x: (event.clientX - box.left) / box.width,
      y: (event.clientY - box.top) / box.height,
    };
  };
  const finish = (region: Region) => {
    start.current = null;
    setCursor(null);
    onPick(region);
  };
  const keys = (event: KeyboardEvent) => {
    const moved = moveRegion(shown ?? START, event.key, event.shiftKey);
    if (moved) setCursor(moved);
    else if (event.key === "Enter") finish(shown ?? START);
    else if (event.key === "Escape") {
      setCursor(null);
      onCancel();
    } else return;
    event.preventDefault();
    event.stopPropagation();
  };

  return (
    <div className="file-regions">
      {picking && (
        <div
          className="file-regions-picker"
          role="application"
          aria-label="Pick a region. Arrows move, Shift and arrows resize, Enter confirms, Escape cancels."
          tabIndex={0}
          ref={takeFocus}
          onKeyDown={keys}
          onPointerDown={(event) => {
            start.current = at(event);
            event.currentTarget.setPointerCapture?.(event.pointerId);
            setCursor(regionBetween(start.current, start.current));
          }}
          onPointerMove={(event) => {
            if (start.current)
              setCursor(regionBetween(start.current, at(event)));
          }}
          onPointerUp={(event) => {
            if (start.current) finish(regionBetween(start.current, at(event)));
          }}
        />
      )}
      {pins.map((pin) => (
        <span
          key={pin.id}
          className="file-regions-box"
          data-active={pin.id === active ? "" : undefined}
          style={regionStyle(pin.region)}
        >
          {!picking && (
            <span className="file-regions-pin">
              <Button
                type="button"
                variant={pin.id === active ? "default" : "outline"}
                size="icon-control"
                aria-label={`Pin ${pin.number}`}
                aria-pressed={pin.id === active}
                onClick={() => onPin(pin.id)}
              >
                {pin.number}
              </Button>
            </span>
          )}
        </span>
      ))}
      {shown && (
        <span
          className="file-regions-box"
          data-draft=""
          data-testid="draft-region"
          style={regionStyle(shown)}
        />
      )}
    </div>
  );
}
