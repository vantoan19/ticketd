import { useRef, useState, type KeyboardEvent, type PointerEvent } from "react";

export type EffortStop = { value: string; label: string };

const TRACK_PAD_PX = 8;

function clamp(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, value));
}

/**
 * Variant D minimal notched-track effort slider: fixed-width word readout on
 * the left (via overlapping CSS Grid sizer so the track never shifts) plus a
 * 6px capsule rail with stop ticks and a 16px raised paper disc thumb.
 */
export function EffortSlider({
  stops,
  value,
  onValueChange,
  disabled = false,
  loading = false,
}: {
  stops: readonly EffortStop[];
  value: string;
  onValueChange: (value: string) => void;
  disabled?: boolean;
  loading?: boolean;
}) {
  const trackRef = useRef<HTMLDivElement>(null);
  const [dragging, setDragging] = useState(false);

  if (loading) {
    return (
      <div className="chat-picker-effort">
        <span
          className="chat-skeleton chat-picker-skeleton-effort"
          aria-hidden
        />
      </div>
    );
  }

  const count = stops.length;
  const interactive = !disabled && count > 1;
  const foundIndex = stops.findIndex((stop) => stop.value === value);
  const activeIndex = foundIndex >= 0 ? foundIndex : 0;
  const activeStop = count > 0 ? stops[activeIndex] : undefined;
  const fraction = count <= 1 ? 0 : activeIndex / (count - 1);

  const indexFromClientX = (clientX: number): number => {
    const rect = trackRef.current?.getBoundingClientRect();
    if (!rect || count <= 1) return activeIndex;
    const raw =
      (clientX - rect.left - TRACK_PAD_PX) /
      Math.max(1, rect.width - TRACK_PAD_PX * 2);
    return Math.round(clamp(raw, 0, 1) * (count - 1));
  };

  const commitIndex = (nextIndex: number) => {
    const target = stops[nextIndex];
    if (!target || target.value === activeStop?.value) return;
    onValueChange(target.value);
  };

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (!interactive || event.button !== 0) return;
    event.preventDefault();
    event.currentTarget.focus({ preventScroll: true });
    setDragging(true);
    try {
      event.currentTarget.setPointerCapture(event.pointerId);
    } catch {
      // Synthetic pointer events in tests may not support capture.
    }
    commitIndex(indexFromClientX(event.clientX));
  };

  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    if (!dragging || !interactive) return;
    commitIndex(indexFromClientX(event.clientX));
  };

  const stopDragging = () => {
    if (dragging) setDragging(false);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!interactive) return;
    let next: number | null = null;
    if (
      event.key === "ArrowRight" ||
      event.key === "ArrowUp" ||
      event.key === "PageUp"
    ) {
      next = Math.min(count - 1, activeIndex + 1);
    } else if (
      event.key === "ArrowLeft" ||
      event.key === "ArrowDown" ||
      event.key === "PageDown"
    ) {
      next = Math.max(0, activeIndex - 1);
    } else if (event.key === "Home") {
      next = 0;
    } else if (event.key === "End") {
      next = count - 1;
    }
    if (next === null) return;
    event.preventDefault();
    event.stopPropagation();
    commitIndex(next);
  };

  return (
    <div className="chat-picker-effort">
      <span
        className="chat-picker-effort-word"
        data-disabled={count === 0 || disabled ? "" : undefined}
      >
        {count === 0 ? (
          <span>—</span>
        ) : (
          <>
            {stops.map((stop) => (
              <span
                key={stop.value}
                className="chat-picker-effort-sizer"
                aria-hidden="true"
              >
                {stop.label}
              </span>
            ))}
            <span>{activeStop?.label}</span>
          </>
        )}
      </span>
      <div
        ref={trackRef}
        className="chat-picker-effort-track"
        role="slider"
        aria-label="Effort"
        tabIndex={interactive ? 0 : -1}
        aria-disabled={interactive ? undefined : "true"}
        aria-valuemin={count > 0 ? 0 : undefined}
        aria-valuemax={count > 0 ? count - 1 : undefined}
        aria-valuenow={count > 0 ? activeIndex : undefined}
        aria-valuetext={
          count > 0 ? (activeStop?.label ?? "") : "No effort levels"
        }
        data-dragging={dragging ? "true" : undefined}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={stopDragging}
        onPointerCancel={stopDragging}
        onLostPointerCapture={stopDragging}
        onKeyDown={onKeyDown}
      >
        <div className="chat-picker-effort-capsule">
          {count > 0 && (
            <div
              className="chat-picker-effort-fill"
              style={{
                width: `calc(${TRACK_PAD_PX}px + ${fraction} * (100% - ${TRACK_PAD_PX * 2}px))`,
              }}
            />
          )}
        </div>
        {count > 0 &&
          stops.map((stop, index) => {
            if (index === activeIndex) return null;
            const stopFraction = count <= 1 ? 0 : index / (count - 1);
            return (
              <span
                key={stop.value}
                className="chat-picker-effort-tick"
                data-on={index < activeIndex ? "" : undefined}
                aria-hidden="true"
                style={{
                  left: `calc(${TRACK_PAD_PX}px + ${stopFraction} * (100% - ${TRACK_PAD_PX * 2}px))`,
                }}
              />
            );
          })}
        {count > 0 && (
          <div
            className="chat-picker-effort-thumb"
            aria-hidden="true"
            style={{
              left: `calc(${TRACK_PAD_PX}px + ${fraction} * (100% - ${TRACK_PAD_PX * 2}px))`,
            }}
          />
        )}
      </div>
    </div>
  );
}
