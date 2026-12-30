// Width breakpoints for the large panes, in place of CSS container queries.
//
// WebKit restyles a query container's whole subtree whenever the container's
// size changes, whether or not any query flips. The panes resize on every frame
// the sidebar folds or a split is dragged, and the ticket workspace holds every
// row and the open document, so each frame restyled all of it: 13ms of forced
// layout per sidebar frame with 50 rows, against 2.5ms without the containers.
//
// So these panes are measured here instead. A ResizeObserver writes the
// breakpoints a pane's content box is within to its `data-width`, and only a
// change of that attribute restyles, a few times per sweep. A stylesheet writes
// `[data-width~="max-999"]` where it would write `@container (max-width: 999px)`
// and `[data-width~="min-760"]` for `(min-width: 760px)`. The panes keep the
// containment a query container has (`contain: inline-size layout style`), so
// their layout is unchanged. Small containers (the sidebar, pane headers, the
// chat tray) keep real container queries: restyling them is cheap.
//
// An unnamed container query resolves to the nearest container. Inner panes are
// never wider than the panes around them, so "some measured pane around it is
// within N" is the same test: `:where([data-width~="max-N"]) .part`.

/** Every element measured here. Keep in step with the stylesheets' `data-width` rules. */
export const WIDTH_PANES = [
  ".plan-workspace",
  ".plan-workspace .main-object-main",
  ".plan-map",
  ".ui-management-page",
  ".plan-overview",
  ".plan-overview-rail",
  ".plan-record-column",
  ".ticket-list",
  ".ticket-detail",
  ".chat-pane",
  ".context-view-wrapper",
  ".cgraph-page",
  ".cgraph-scroll",
].join(", ");

const MEASURED_CLASSES = new Set([
  "plan-workspace",
  "plan-map",
  "ui-management-page",
  "plan-overview",
  "plan-overview-rail",
  "plan-record-column",
  "ticket-list",
  "ticket-detail",
  "chat-pane",
  "context-view-wrapper",
  "cgraph-page",
  "cgraph-scroll",
  "chat-scroll",
  "chat-new",
]);

function matchesMeasured(element: Element): boolean {
  const classes = element.classList;
  if (classes.length === 0) return false;
  let mainObjectMain = false;
  for (let i = 0; i < classes.length; i++) {
    const name = classes[i]!;
    if (MEASURED_CLASSES.has(name)) return true;
    if (name === "main-object-main") mainObjectMain = true;
  }
  return (
    mainObjectMain && Boolean(element.parentElement?.closest(".plan-workspace"))
  );
}

/** The `max-width` breakpoints the stylesheets use, in px (inclusive). */
const CHAT_SCROLLERS = ".chat-scroll, .chat-new";
const MEASURED = `${WIDTH_PANES}, ${CHAT_SCROLLERS}`;

const MAX = [
  300, 365, 400, 419, 420, 430, 450, 459, 460, 470, 479, 480, 509, 510, 519,
  529, 580, 599, 600, 619, 640, 700, 719, 728, 740, 760, 773, 799, 850, 860,
  879, 999,
];
/** The `min-width` breakpoints the stylesheets use, in px (inclusive). */
const MIN = [530, 760];

/** The `data-width` tokens for a content-box width; none while it has no size. */
export function widthTokens(width: number): string {
  if (width <= 0) return "";
  return [
    ...MAX.filter((max) => width <= max).map((max) => `max-${max}`),
    ...MIN.filter((min) => width >= min).map((min) => `min-${min}`),
  ].join(" ");
}

/** A hidden pane keeps its breakpoints: without them, showing it again would style and
    lay out its whole subtree twice. */
function write(element: Element, width: number) {
  if (element instanceof HTMLElement && element.matches(CHAT_SCROLLERS)) {
    // The quiet scrollbar uses classic space on some platforms and overlays
    // content on others. Keep it within the reading gutter either way.
    const track = `${element.offsetWidth - element.clientWidth}px`;
    if (element.style.getPropertyValue("--chat-scroll-track") !== track)
      element.style.setProperty("--chat-scroll-track", track);
    return;
  }
  const tokens = widthTokens(width);
  if (tokens && element.getAttribute("data-width") !== tokens)
    element.setAttribute("data-width", tokens);
}

/** The content-box width, as the observer reports it. */
function contentWidth(pane: Element): number {
  const { paddingLeft, paddingRight } = getComputedStyle(pane);
  return (
    pane.clientWidth -
    (parseFloat(paddingLeft) || 0) -
    (parseFloat(paddingRight) || 0)
  );
}

/**
 * Measure every pane under `root`, now and as panes mount; returns the function
 * that stops. A browser without ResizeObserver (the test DOM) gets no tokens,
 * as it would get no container query matches.
 */
export function installWidthQueries(root: ParentNode = document): () => void {
  if (
    typeof ResizeObserver === "undefined" ||
    typeof MutationObserver === "undefined"
  )
    return () => {};
  const observed = new Set<Element>();
  const sizes = new ResizeObserver((entries) => {
    for (const entry of entries) write(entry.target, entry.contentRect.width);
  });
  const mounted = new Set<Element>();
  const add = (element: Element) => {
    if (!observed.has(element)) mounted.add(element);
  };
  const scan = (node: ParentNode) => {
    if (node instanceof Element) {
      if (matchesMeasured(node)) add(node);
      if (node.childElementCount === 0) return;
    }
    for (const pane of node.querySelectorAll(MEASURED)) add(pane);
  };
  // Measured here too, before the first paint styles what the panes hold: the
  // observer reports after it, and new breakpoints would style it all again.
  const start = () => {
    const widths = [...mounted].map(
      (pane) => [pane, contentWidth(pane)] as const,
    );
    mounted.clear();
    for (const [pane, width] of widths) {
      observed.add(pane);
      write(pane, width);
      sizes.observe(pane);
    }
  };
  scan(root);
  if (mounted.size > 0) start();
  const mounts = new MutationObserver((records) => {
    let removed = false;
    for (const record of records) {
      for (const node of record.addedNodes)
        if (node instanceof Element) scan(node);
      removed ||= record.removedNodes.length > 0;
      // A class added later (an element that becomes a pane) is a pane too.
      if (
        record.type === "attributes" &&
        record.target instanceof Element &&
        matchesMeasured(record.target)
      )
        add(record.target);
    }
    if (mounted.size > 0) start();
    if (!removed) return;
    for (const element of observed)
      if (!element.isConnected) {
        observed.delete(element);
        sizes.unobserve(element);
      }
  });
  mounts.observe(root, {
    childList: true,
    subtree: true,
    attributes: true,
    attributeFilter: ["class"],
  });
  return () => {
    mounts.disconnect();
    sizes.disconnect();
    observed.clear();
  };
}
