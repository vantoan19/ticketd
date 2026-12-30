import { spring } from "@/lib/motion-tokens";

const scrollInput = ["wheel", "touchstart", "pointerdown", "keydown"];

/** Wait until the returning sidebar can reach its saved position. */
export function restoreSidebarOffset(
  body: HTMLElement,
  offset: number,
  settled: (top: number) => void,
): (() => void) | undefined {
  body.scrollTop = offset;
  if (Math.abs(body.scrollTop - offset) <= 1) return;

  const wait =
    typeof ResizeObserver === "undefined"
      ? undefined
      : new ResizeObserver(measure);
  const content = body.querySelector(".sidebar-scroll");
  if (content) wait?.observe(content);
  wait?.observe(body);
  for (const event of scrollInput)
    body.addEventListener(event, finish, { passive: true });

  // FoldingGroup starts its grid transition on the next frame. If rows were
  // removed during the visit, use the nearest reachable offset when it ends.
  let deadline: number | undefined;
  const frame = requestAnimationFrame(() => {
    deadline = window.setTimeout(restore, spring("smooth").duration * 1000);
    measure();
  });
  return stop;

  function measure() {
    const expanding = body
      .getAnimations?.({ subtree: true })
      .some(
        (animation) =>
          "transitionProperty" in animation &&
          animation.transitionProperty === "grid-template-rows",
      );
    if (!expanding && body.scrollHeight - body.clientHeight + 1 >= offset)
      restore();
  }

  function restore() {
    body.scrollTop = offset;
    finish();
  }

  function finish() {
    stop();
    settled(body.scrollTop);
  }

  function stop() {
    wait?.disconnect();
    cancelAnimationFrame(frame);
    window.clearTimeout(deadline);
    for (const event of scrollInput) body.removeEventListener(event, finish);
  }
}
