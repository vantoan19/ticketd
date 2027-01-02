/**
 * The canvas by keyboard. Arrows go from screen to screen, Enter opens, Escape
 * goes one step back and Tab walks the screens, or the parts of the open one,
 * and leaves at either end. `0`, `+`, `-` and Space move the view. No letter is
 * a command.
 */
import { useState, type FocusEvent, type KeyboardEvent } from "react";
import { closeBackLayer, LAYER } from "@/lib/back-layers";
import type { PlacedScreen } from "./arrange";

const DIRECTIONS: Record<string, [number, number]> = {
  ArrowRight: [1, 0],
  ArrowLeft: [-1, 0],
  ArrowDown: [0, 1],
  ArrowUp: [0, -1],
};

/** The nearest screen in the direction of an arrow key. */
export function toward(
  screens: readonly PlacedScreen[],
  id: string,
  [dx, dy]: [number, number],
) {
  const from = screens.find((each) => each.id === id);
  if (!from) return undefined;
  const ahead = (each: PlacedScreen) =>
    (each.x - from.x) * dx + (each.y - from.y) * dy;
  // Across the direction counts four times, so a row or column is kept.
  const far = (each: PlacedScreen) => {
    const x = Math.abs(each.x - from.x);
    const y = Math.abs(each.y - from.y);
    return dx ? x + y * 4 : y + x * 4;
  };
  return screens
    .filter((each) => each.id !== id && ahead(each) > 100)
    .sort((a, b) => far(a) - far(b))[0]?.id;
}

export type CanvasKeys = {
  root: HTMLElement | null;
  /** Where Tab leaves to, backwards. */
  path: HTMLElement | null;
  screens: PlacedScreen[];
  /** The screens in reading order. */
  reading: string[];
  here: string | null;
  play: boolean;
  /** The arrows of Play: the step after, or the one before. */
  step: (forward: boolean) => void;
  /** Closes what the canvas has open over itself; false when nothing is. */
  dismiss: () => boolean;
  /** Back from the open screen, or from a moved view; false at all screens. */
  back: () => boolean;
  open: (id: string) => void;
  reveal: (id: string) => void;
  fit: () => void;
  zoomBy: (factor: number) => void;
};

export function useCanvasKeys(canvas: CanvasKeys) {
  const [focused, setFocused] = useState<string | null>(null);
  const [space, setSpace] = useState(false);
  const { root, reading, here } = canvas;
  // The one screen Tab reaches from outside.
  const tabStop =
    here ??
    (focused && reading.includes(focused) ? focused : (reading[0] ?? null));

  const focus = (id: string) => {
    const screen = [...(root?.querySelectorAll("[data-screen]") ?? [])].find(
      (each) => each.getAttribute("data-screen") === id,
    );
    screen
      ?.querySelector<HTMLElement>(".design-screen-pick")
      ?.focus({ preventScroll: true });
  };
  const go = (id: string) => {
    canvas.reveal(id);
    focus(id);
  };
  const leave = (backwards: boolean) =>
    (backwards
      ? (canvas.path?.querySelector<HTMLElement>("[data-path-list]") ?? root)
      : root?.querySelector<HTMLElement>(".design-zoom button")
    )?.focus({ preventScroll: true });

  /** Whether the key was used. */
  const tab = (target: Element, backwards: boolean) => {
    const pick = target.matches(".design-screen-pick");
    // The comment surface took Tab unless it is past its last part.
    const point = target.matches(".design-point");
    if (target === root && !backwards && tabStop) go(tabStop);
    else if (point) leave(backwards);
    else if (!pick) return false;
    else if (here) {
      // Into the open screen's parts, which are next; else out.
      if (!backwards && root?.querySelector(".design-point")) return false;
      leave(backwards);
    } else {
      const id = target.closest("[data-screen]")?.getAttribute("data-screen");
      const next = reading[reading.indexOf(id ?? "") + (backwards ? -1 : 1)];
      if (next) go(next);
      else leave(backwards);
    }
    return true;
  };

  const onKeyDown = (event: KeyboardEvent) => {
    const target = event.target as Element;
    if (
      target.closest("input, textarea, [role=menu], [contenteditable]") ||
      (event.defaultPrevented && !DIRECTIONS[event.key])
    )
      return;
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    // Arrows on what stands over the canvas, such as a Tweaks choice or the
    // time line, belong to it. A screen's own buttons move with the screen.
    if (
      DIRECTIONS[event.key] &&
      !canvas.play &&
      target.closest("[data-float]") &&
      !target.closest(".react-flow__node")
    )
      return;
    if (
      (event.key === "ContextMenu" ||
        (event.shiftKey && event.key === "F10")) &&
      here &&
      !canvas.play &&
      target === root
    ) {
      // A clicked screen holds no focus in WebKit: the menu is the open one's.
      const pick = [...root.querySelectorAll<HTMLElement>("[data-screen]")]
        .find((each) => each.dataset.screen === here)
        ?.querySelector<HTMLElement>(".design-screen-pick");
      pick?.focus({ preventScroll: true });
      pick?.dispatchEvent(
        new KeyboardEvent("keydown", { key: "ContextMenu", bubbles: true }),
      );
      event.preventDefault();
      return;
    }
    const direction = DIRECTIONS[event.key];
    if (event.key === "Escape") {
      if (!canvas.dismiss() && !closeBackLayer(LAYER.column)) {
        const left = here;
        if (!canvas.back()) return;
        // The screen you came from keeps the keys.
        if (left) focus(left);
      }
    } else if (canvas.play) {
      const forward = event.key === "ArrowRight";
      if (event.defaultPrevented || (!forward && event.key !== "ArrowLeft"))
        return;
      canvas.step(forward);
    } else if (direction) {
      const from = here ?? focused;
      const to = from ? toward(canvas.screens, from, direction) : reading[0];
      if (to && here) {
        canvas.open(to);
        focus(to);
      } else if (to) go(to);
    } else if (event.key === "Tab") {
      if (!tab(target, event.shiftKey)) return;
    } else if (event.key === "Enter") {
      // A screen's own button opens by itself.
      if (target !== root || here || !tabStop) return;
      canvas.open(tabStop);
      focus(tabStop);
    } else if (event.key === "0") canvas.fit();
    else if (event.key === "+" || event.key === "=") canvas.zoomBy(1.25);
    else if (event.key === "-") canvas.zoomBy(0.8);
    else if (
      event.key === " " &&
      // A screen's own button opens with Enter; Space is for moving.
      (!target.closest("button") || target.closest("[data-screen]"))
    )
      setSpace(true);
    else return;
    event.preventDefault();
    event.stopPropagation();
  };

  return {
    tabStop,
    space,
    handlers: {
      onKeyDown,
      onKeyUp: (event: KeyboardEvent) => {
        if (event.key !== " " || !space) return;
        event.preventDefault();
        setSpace(false);
      },
      onBlur: () => setSpace(false),
      onFocus: (event: FocusEvent) => {
        const target = event.target as Element;
        if (!target.matches(".design-screen-pick")) return;
        const id = target.closest("[data-screen]")?.getAttribute("data-screen");
        if (id) setFocused(id);
      },
    },
  };
}
