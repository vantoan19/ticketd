const scrollInput = ["wheel", "touchstart", "pointerdown", "keydown"];

/** Wait until the returning sidebar can reach its saved position. */
export function restoreSidebarOffset(
  body: HTMLElement,
  offset: number,
  settled: (top: number) => void,
): (() => void) | undefined {
  if (!offset || !folding()) {
    body.scrollTop = offset;
    if (Math.abs(body.scrollTop - offset) <= 1) return;
  }

  let frame: number | undefined;
  const resize =
    typeof ResizeObserver === "undefined"
      ? undefined
      : new ResizeObserver(schedule);
  const content = body.querySelector(".sidebar-scroll");
  if (content) resize?.observe(content);
  resize?.observe(body);
  const expand = new MutationObserver(schedule);
  expand.observe(body, {
    childList: true,
    subtree: true,
    attributeFilter: ["data-open"],
  });
  body.addEventListener("transitionend", schedule);
  body.addEventListener("transitioncancel", schedule);
  for (const event of scrollInput)
    body.addEventListener(event, finish, { passive: true });

  schedule();
  return stop;

  function folding() {
    // A returning list can be mounted closed before its transition starts.
    return (
      body.querySelector(
        '.sidebar-group > [data-slot="expand"][data-open="false"] .sidebar-heading',
      ) ||
      body
        .getAnimations?.({ subtree: true })
        .some(
          (animation) =>
            "transitionProperty" in animation &&
            animation.transitionProperty === "grid-template-rows" &&
            animation.playState !== "finished" &&
            animation.playState !== "idle",
        )
    );
  }

  function schedule() {
    frame ??= requestAnimationFrame(() => {
      frame = undefined;
      if (folding()) return;
      // If records were removed while away, the browser clamps to the end.
      body.scrollTop = offset;
      finish();
    });
  }

  function finish() {
    stop();
    settled(body.scrollTop);
  }

  function stop() {
    resize?.disconnect();
    expand.disconnect();
    if (frame !== undefined) cancelAnimationFrame(frame);
    body.removeEventListener("transitionend", schedule);
    body.removeEventListener("transitioncancel", schedule);
    for (const event of scrollInput) body.removeEventListener(event, finish);
  }
}
