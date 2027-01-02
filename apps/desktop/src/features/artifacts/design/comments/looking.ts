/** What the person has in front of them on the canvas, read when they send words. */
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import type { DesignLooking } from "@/lib/api/design-requests";
import { destinationsOf } from "../design-model";

const IN_SIGHT = 10;

/** Whether the larger part of a screen is on the canvas's area. */
function inSight(screen: DOMRect, canvas: DOMRect) {
  const across =
    Math.min(screen.right, canvas.right) - Math.max(screen.left, canvas.left);
  const down =
    Math.min(screen.bottom, canvas.bottom) - Math.max(screen.top, canvas.top);
  return (
    across > 0 && down > 0 && across * down > (screen.width * screen.height) / 2
  );
}

export function lookingAt(
  viewer: Element | null,
  design: ArtifactDesign | null,
): DesignLooking {
  const nothing = { spot: null, page: null, screens: [], all: true };
  const canvas = viewer?.querySelector(".design-canvas");
  if (!viewer || !design || !canvas) return nothing;
  const area = canvas.getBoundingClientRect();
  const seen = new Set(
    [...viewer.querySelectorAll<HTMLElement>(".design-canvas [data-screen]")]
      .filter((each) => inSight(each.getBoundingClientRect(), area))
      .map((each) => each.dataset.screen),
  );
  // The screen the person is at, where they are at one.
  const here = viewer.getAttribute("data-here");
  const selected = here ? destinationsOf(design).get(here) : undefined;
  const page = viewer.getAttribute("data-page");
  return {
    spot: selected
      ? {
          member: selected.location.file,
          locator: {
            kind: "design",
            screen: selected.screen.id,
            state: selected.kind === "state" ? selected.id : null,
            flow: null,
            step: null,
            title: selected.title,
            selector: null,
            words: "",
            control: false,
            x: 0,
            y: 0,
            width: 10_000,
            height: 10_000,
          },
        }
      : null,
    page: design.pages.find((each) => each.id === page)?.title ?? null,
    screens: design.screens
      .filter((screen) => seen.has(screen.id))
      .slice(0, IN_SIGHT)
      .map((screen) => screen.title),
    all: design.screens.every((screen) => seen.has(screen.id)),
  };
}
