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
  const settled = () => performance.now() - shown >= SETTLE_MS;
  const began = useRef<{ on: EventTarget; counts: boolean } | null>(null);
  const begin = (event: SyntheticEvent) => {
    began.current = { on: event.currentTarget, counts: settled() };
  };
  return {
    onPointerDown: begin,
    // Some assistive technology presses with mouse events only.
    onMouseDown: begin,
    onKeyDown(event: KeyboardEvent) {
      if (event.key !== "Enter" && event.key !== " ") return;
      begin(event);
      if (!event.repeat) return;
      // A held key would click again and again.
      event.preventDefault();
      began.current = { on: event.currentTarget, counts: false };
    },
    /** Whether this click answers. */
    takes(event: MouseEvent) {
      const press = began.current;
      began.current = null;
      if (event.detail > 1) return false;
      if (!replaced) return true;
      if (press) return press.counts && press.on === event.currentTarget;
      // VoiceOver can press with a bare click, which no pointer or key began.
      return event.detail === 0 && settled();
    },
  };
}
