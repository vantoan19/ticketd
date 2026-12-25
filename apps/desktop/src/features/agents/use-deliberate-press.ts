import {
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
  type SyntheticEvent,
} from "react";

/** How long new buttons wait before a press on them counts. */
export const SETTLE_MS = 500;

/**
 * For answer buttons that can appear where others were just pressed. A second
 * click or a repeated key never counts; where the buttons `replaced` answered
 * ones, a press must also begin on the button itself, after it has settled.
 */
export function useDeliberatePress(replaced: boolean) {
  const [shown] = useState(() => performance.now());
  const began = useRef<EventTarget | null>(null);
  const begin = (event: SyntheticEvent) => {
    began.current =
      performance.now() - shown < SETTLE_MS ? null : event.currentTarget;
  };
  return {
    onPointerDown: begin,
    // Some assistive technology presses with mouse events only.
    onMouseDown: begin,
    onKeyDown(event: KeyboardEvent) {
      if (event.key !== "Enter" && event.key !== " ") return;
      // A held key would click again and again.
      if (event.repeat) event.preventDefault();
      else begin(event);
    },
    /** Whether this click answers. */
    takes(event: MouseEvent) {
      const own = began.current === event.currentTarget;
      began.current = null;
      return event.detail <= 1 && (own || !replaced);
    },
  };
}
