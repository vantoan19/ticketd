function startHtmlPreviewBridge({
  nonce,
  linkNonce,
  parentOrigin,
  scope,
  destinations,
}) {
  // A Design reaches no network, and WebRTC does not ask the content policy (ADR 0066).
  if (destinations) {
    delete window.RTCPeerConnection;
    delete window.webkitRTCPeerConnection;
  }

  // A nested document belongs to the report, not to the surrounding viewer.
  if (window.parent === window || window.parent !== window.top) return;

  const send = (type, fields = {}) =>
    window.parent.postMessage({ type, nonce, ...fields }, parentOrigin);
  // Keep the private proof on the browser's click-to-parent path. Report
  // scripts can replace their own DOM methods after this script runs.
  const postLink = window.parent.postMessage.bind(window.parent);
  const call = Reflect.apply;
  const clickPath = Event.prototype.composedPath;
  const matchesSelector = Element.prototype.matches;
  const documentId = Array.from(
    crypto.getRandomValues(new Uint8Array(16)),
    (byte) => byte.toString(16).padStart(2, "0"),
  ).join("");

  function pagePath(pathname) {
    if (!pathname.startsWith(scope)) return;
    try {
      return decodeURIComponent(pathname.slice(scope.length));
    } catch {
      return;
    }
  }
  // A Design's viewer follows where the prototype is, down to its query and hash.
  let lastDestination;
  function reportDestination() {
    const path = destinations && pagePath(location.pathname);
    if (!path) return;
    const query = location.search.slice(1);
    const hash = location.hash.slice(1);
    const key = JSON.stringify([path, query, hash]);
    if (key === lastDestination) return;
    lastDestination = key;
    send("destination-reached", { path, query, hash, documentId });
  }

  function goTo({ path, query, hash }) {
    if ([path, query, hash].some((part) => typeof part !== "string")) return;
    const here =
      pagePath(location.pathname) === path &&
      location.search.slice(1) === query &&
      location.hash.slice(1) === hash;
    if (here) {
      lastDestination = undefined;
      reportDestination();
      return;
    }
    location.replace(
      scope +
        path.split("/").map(encodeURIComponent).join("/") +
        (query && "?" + query) +
        (hash && "#" + hash),
    );
  }

  let lastPath;
  function reportLocation() {
    reportDestination();
    const path = pagePath(location.pathname);
    if (path && path !== lastPath) {
      // Another page starts its own steps.
      if (lastPath) places.forget();
      lastPath = path;
      send("location", { path, documentId });
    }
  }

  for (const method of ["pushState", "replaceState"]) {
    history[method] = new Proxy(history[method], {
      apply(target, receiver, args) {
        const result = Reflect.apply(target, receiver, args);
        // The native method must succeed before the viewer sees a new path.
        reportLocation();
        return result;
      },
    });
  }

  let animation = 0;
  let observedRoot;
  let observedBody;
  let lastMetrics;
  let shrinkRevision = 0;
  const prefersDark = matchMedia("(prefers-color-scheme: dark)");
  const forcedColors = matchMedia("(forced-colors: active)");
  const canvasProperty = `--ticketd-preview-canvas-${documentId}`;
  const canvasSheet =
    typeof CSSPropertyRule !== "undefined" &&
    typeof CSSStyleSheet.prototype.replaceSync === "function" &&
    "adoptedStyleSheets" in document
      ? new CSSStyleSheet()
      : null;
  canvasSheet?.replaceSync(`
    @property ${canvasProperty} {
      syntax: "<color>";
      inherits: false;
      initial-value: transparent;
    }
    :root { ${canvasProperty}: Canvas; }
  `);
  let lastCanvasInputs;
  let canvasColor;

  function sampleCanvas(root) {
    if (!canvasSheet || !root) return false;
    const { colorScheme, forcedColorAdjust } = getComputedStyle(root);
    const defaultScheme =
      colorScheme === "normal" &&
      Array.from(
        document.head?.querySelectorAll(
          'meta[name="color-scheme" i][content]',
        ) ?? [],
      ).find(({ content }) => CSS.supports("color-scheme", content))?.content;
    const inputs = JSON.stringify([
      colorScheme,
      defaultScheme,
      forcedColorAdjust,
      prefersDark.matches,
      forcedColors.matches,
    ]);
    if (inputs === lastCanvasInputs) return false;
    lastCanvasInputs = inputs;

    // Resolve the system color on the root for this read only. Canvas depends
    // on the root's scheme, so it cannot be the registered initial value.
    const sheets = document.adoptedStyleSheets;
    sheets.push(canvasSheet);
    let color;
    try {
      color = getComputedStyle(root).getPropertyValue(canvasProperty);
    } finally {
      sheets.pop();
    }
    const changed = canvasColor !== color;
    canvasColor = color;
    return changed;
  }

  let drawn = false;
  const resize = new ResizeObserver(scheduleLayout);
  function scheduleLayout() {
    if (!animation)
      animation = requestAnimationFrame(() => {
        drawn = true;
        reportLayout();
      });
  }

  function countRightEdgeBoxes(body, clientWidth) {
    if (!body) return 0;
    const range = document.createRange();
    range.selectNodeContents(body);
    const edge = clientWidth - window.scrollX - 1;
    let boxes = 0;
    for (const rect of range.getClientRects()) {
      if (rect.width && rect.height && rect.right >= edge) boxes++;
    }
    return boxes;
  }

  function fitsConstrainedBody(body, clientWidth) {
    if (
      !body ||
      !("adoptedStyleSheets" in document) ||
      typeof CSSStyleSheet.prototype.replaceSync !== "function"
    )
      return;
    // A fixed panel and a percentage-width panel can look identical at the
    // fitted edge. Test their containing block without resizing the iframe.
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(`:root { width: ${clientWidth}px !important;
      min-width: 0 !important; max-width: none !important; }`);
    const sheets = document.adoptedStyleSheets;
    sheets.push(sheet);
    try {
      return body.scrollWidth <= clientWidth;
    } finally {
      sheets.pop();
    }
  }

  function reportLayout(force = false) {
    animation = 0;
    const root = document.documentElement;
    const body = document.body;
    if (!root) return;

    // Bundled reports can replace their entire document element after startup.
    if (root !== observedRoot || body !== observedBody) {
      resize.disconnect();
      resize.observe(root);
      if (body) resize.observe(body);
      observedRoot = root;
      observedBody = body;
    }
    const width = Math.max(root.scrollWidth, body?.scrollWidth ?? 0);
    const height = Math.max(root.scrollHeight, body?.scrollHeight ?? 0);
    const viewportWidth = window.innerWidth;
    const clientWidth =
      document.scrollingElement?.clientWidth ?? root.clientWidth;
    // scrollWidth stops shrinking at the viewport edge. When the frame widens
    // back to Fit, count the actual boxes that still reach that edge.
    let rightEdgeBoxes;
    let fitsConstrainedWidth;
    if (width === clientWidth && lastMetrics) {
      if (
        viewportWidth === lastMetrics.viewportWidth &&
        clientWidth === lastMetrics.clientWidth
      ) {
        rightEdgeBoxes = lastMetrics.rightEdgeBoxes;
        fitsConstrainedWidth = lastMetrics.fitsConstrainedWidth;
      } else if (
        viewportWidth > lastMetrics.viewportWidth &&
        lastMetrics.width > lastMetrics.clientWidth
      ) {
        rightEdgeBoxes = countRightEdgeBoxes(body, clientWidth);
        fitsConstrainedWidth = fitsConstrainedBody(
          body,
          lastMetrics.clientWidth,
        );
      }
    }
    sampleCanvas(root);
    const metrics = {
      width,
      height,
      viewportWidth,
      clientWidth,
      shrinkRevision,
      rightEdgeBoxes,
      fitsConstrainedWidth,
      canvasColor,
    };
    if (
      width &&
      height &&
      clientWidth &&
      (force ||
        Object.keys(metrics).some((key) => metrics[key] !== lastMetrics?.[key]))
    ) {
      lastMetrics = metrics;
      const { canvasColor, ...dimensions } = metrics;
      send("metrics", {
        ...dimensions,
        ...(canvasColor && { canvas: { documentId, color: canvasColor } }),
      });
    }
  }

  const allHighlights = "ticketd-preview-find";
  const currentHighlight = "ticketd-preview-find-current";
  const highlightCSS =
    "::highlight(ticketd-preview-find) { background: #ffdb71; color: #211b10; }" +
    "::highlight(ticketd-preview-find-current) { background: #ffa651; color: #211b10; }";
  const findElements = new WeakSet();
  // Its pick-mode listeners go first, so a pick never follows a link below.
  const places = previewPicker(document, {
    send,
    ignore: (element) => findElements.add(element),
  });
  let clearPaint = [];
  let query = "";
  let matches = [];
  let activeMatch = -1;

  function visibleMatches(term) {
    if (!term) return [];
    const pattern = new RegExp(
      term.replace(/[.*+?^$|()[\]{}\\]/g, "\\$&"),
      "giu",
    );
    const ranges = [];
    collectMatches(document, pattern, ranges);
    return ranges;
  }

  function collectMatches(doc, pattern, ranges) {
    const view = doc.defaultView;
    if (!doc.body || !view) return;
    const laidOut = (rect) => rect.width && rect.height;
    let text = "";
    let pieces = [];

    function finishRun() {
      let piece = 0;
      for (const match of text.matchAll(pattern)) {
        const start = match.index;
        const end = start + match[0].length;
        while (pieces[piece + 1]?.start <= start) piece++;
        const first = pieces[piece];
        while (pieces[piece + 1]?.start < end) piece++;
        const last = pieces[piece];
        const range = doc.createRange();
        range.setStart(first.node, start - first.start);
        range.setEnd(last.node, end - last.start);
        // Collapsed subtrees can have visible styles without laying out any text.
        if (Array.from(range.getClientRects()).some(laidOut))
          ranges.push(range);
      }
      text = "";
      pieces = [];
    }

    const pending = [doc.body];
    while (pending.length) {
      const node = pending.pop();
      if (!node) {
        finishRun();
        continue;
      }
      if (node.nodeType === Node.TEXT_NODE) {
        if (
          view.getComputedStyle(node.parentElement).visibility !== "visible"
        ) {
          finishRun();
        } else if (node.data) {
          pieces.push({ node, start: text.length });
          text += node.data;
        }
        continue;
      }
      if (node.nodeType !== Node.ELEMENT_NODE) continue;

      const style = view.getComputedStyle(node);
      if (
        findElements.has(node) ||
        node.matches("br, script, style, noscript, template, [hidden]") ||
        style.display === "none" ||
        style.contentVisibility === "hidden" ||
        style.opacity === "0"
      ) {
        finishRun();
        continue;
      }
      if (node.matches("iframe, frame")) {
        finishRun();
        // contentDocument is null for cross-origin and sandbox-opaque frames.
        if (
          style.visibility === "visible" &&
          laidOut(node.getBoundingClientRect())
        ) {
          const child = node.contentDocument;
          if (child) collectMatches(child, pattern, ranges);
        }
        continue;
      }
      const separate =
        style.display !== "inline" && style.display !== "contents";
      if (separate) {
        finishRun();
        pending.push(null);
      }
      if (node.matches("details:not([open])")) {
        const summary = node.querySelector(":scope > summary");
        if (summary) pending.push(summary);
      } else {
        for (let child = node.lastChild; child; child = child.previousSibling)
          pending.push(child);
      }
    }
    finishRun();
  }

  // The fallback paints inert markers over text ranges so references held by
  // authored scripts keep pointing at the same text nodes.
  function paintWithOverlay(doc, view, ranges, current) {
    const overlay = doc.createElement("div");
    overlay.setAttribute("aria-hidden", "true");
    overlay.style.cssText =
      "position:fixed;inset:0;overflow:hidden;pointer-events:none;z-index:2147483647;";
    findElements.add(overlay);
    doc.body?.append(overlay);

    function paint() {
      const markers = doc.createDocumentFragment();
      for (const range of ranges) {
        for (const rect of range.getClientRects()) {
          if (
            rect.bottom <= 0 ||
            rect.right <= 0 ||
            rect.top >= view.innerHeight ||
            rect.left >= view.innerWidth
          )
            continue;
          const mark = doc.createElement("mark");
          mark.style.cssText = [
            "position:absolute",
            "pointer-events:none",
            "top:" + rect.top + "px",
            "left:" + rect.left + "px",
            "width:" + rect.width + "px",
            "height:" + rect.height + "px",
            "background:" + (range === current ? "#ffa65180" : "#ffdb715e"),
          ].join(";");
          markers.append(mark);
        }
      }
      overlay.replaceChildren(markers);
    }
    let animation = 0;
    function schedulePaint() {
      if (!animation)
        animation = view.requestAnimationFrame(() => {
          animation = 0;
          paint();
        });
    }
    const mutations = new MutationObserver((changes) => {
      if (changes.some(({ target }) => !overlay.contains(target)))
        schedulePaint();
    });
    mutations.observe(doc, {
      attributes: true,
      characterData: true,
      childList: true,
      subtree: true,
    });
    view.addEventListener("scroll", schedulePaint, true);
    view.addEventListener("resize", schedulePaint);
    paint();
    return () => {
      mutations.disconnect();
      view.removeEventListener("scroll", schedulePaint, true);
      view.removeEventListener("resize", schedulePaint);
      if (animation) view.cancelAnimationFrame(animation);
      overlay.remove();
    };
  }

  function paintMatches(current) {
    const documents = new Map();
    for (const range of matches) {
      const doc = range.startContainer.ownerDocument;
      if (!documents.has(doc)) documents.set(doc, []);
      documents.get(doc).push(range);
    }
    for (const [doc, ranges] of documents) {
      const view = doc.defaultView;
      if (!view) continue;
      const registry = view.CSS?.highlights;
      if (registry && typeof view.Highlight === "function") {
        const style = doc.createElement("style");
        style.textContent = highlightCSS;
        findElements.add(style);
        doc.head?.append(style);
        const all = new view.Highlight();
        for (const range of ranges) all.add(range);
        registry.set(allHighlights, all);
        if (current.startContainer.ownerDocument === doc)
          registry.set(currentHighlight, new view.Highlight(current));
        clearPaint.push(() => {
          registry.delete(allHighlights);
          registry.delete(currentHighlight);
          style.remove();
        });
      } else {
        clearPaint.push(paintWithOverlay(doc, view, ranges, current));
      }
    }
  }

  function matchRect(range, viewport) {
    let rect = range.getBoundingClientRect();
    let view = range.startContainer.ownerDocument?.defaultView;
    while (view && view !== viewport) {
      const frame = view.frameElement;
      if (!frame) return;
      const bounds = frame.getBoundingClientRect();
      const scaleX = frame.offsetWidth ? bounds.width / frame.offsetWidth : 1;
      const scaleY = frame.offsetHeight
        ? bounds.height / frame.offsetHeight
        : 1;
      rect = {
        left: bounds.left + (frame.clientLeft + rect.left) * scaleX,
        right: bounds.left + (frame.clientLeft + rect.right) * scaleX,
        top: bounds.top + (frame.clientTop + rect.top) * scaleY,
        bottom: bounds.top + (frame.clientTop + rect.bottom) * scaleY,
      };
      view = frame.ownerDocument.defaultView;
    }
    if (view === viewport) return rect;
  }

  function revealMatch(range) {
    range.startContainer.parentElement?.scrollIntoView({
      block: "nearest",
      inline: "nearest",
      behavior: "instant",
    });
    const offset = (start, end, limit) =>
      start < 0 ? start : Math.max(0, end - limit);
    let view = range.startContainer.ownerDocument?.defaultView;
    while (view) {
      const rect = matchRect(range, view);
      if (!rect) break;
      view.scrollBy({
        left: offset(rect.left, rect.right, view.innerWidth),
        top: offset(rect.top, rect.bottom, view.innerHeight),
        behavior: "instant",
      });
      if (view === window) break;
      view = view.frameElement?.ownerDocument.defaultView;
    }
    return matchRect(range, window);
  }

  function sameRange(a, b) {
    return (
      a.startContainer === b.startContainer &&
      a.startOffset === b.startOffset &&
      a.endContainer === b.endContainer &&
      a.endOffset === b.endOffset
    );
  }

  function find(term, direction, requestId, refresh = false) {
    const stepping = query === term && direction !== 0;
    const previous =
      refresh && query === term ? matches[activeMatch] : undefined;
    for (const clear of clearPaint) clear();
    clearPaint = [];
    query = term;
    matches = visibleMatches(term);
    const retained = previous
      ? matches.findIndex((range) => sameRange(previous, range))
      : -1;
    const total = matches.length;
    let rect;
    if (total === 0) {
      activeMatch = -1;
    } else {
      activeMatch =
        retained >= 0
          ? retained
          : stepping
            ? (activeMatch + direction + total) % total
            : direction === -1
              ? total - 1
              : 0;
      if (activeMatch < 0) activeMatch = total - 1;
      const current = matches[activeMatch];
      if (retained < 0) rect = revealMatch(current);
      paintMatches(current);
    }
    send("find-result", {
      total,
      current: activeMatch + 1,
      requestId,
      ...(rect &&
        [rect.left, rect.top, rect.right, rect.bottom].every(
          (value) => Math.abs(value) <= 1000000,
        ) && {
          rect: {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
          },
        }),
    });
  }

  let savedReadingPosition;
  let restoringReadingPosition;
  let restoreTimer;
  let lastScrolledElement;
  function stopReadingRestore() {
    clearTimeout(restoreTimer);
    restoreTimer = undefined;
    restoringReadingPosition = undefined;
  }

  function applyReadingPosition() {
    if (!restoringReadingPosition) return;
    const { left, top, width, height, nested } = restoringReadingPosition;
    window.scrollTo({ left, top, behavior: "instant" });
    const scroller = nested?.target.deref();
    if (nested && scroller?.isConnected) {
      scroller.scrollTo({
        left: nested.left,
        top: nested.top,
        behavior: "instant",
      });
      if (
        scroller.scrollLeft !== nested.left ||
        scroller.scrollTop !== nested.top
      )
        return;
    }
    if (
      window.innerWidth === width &&
      window.innerHeight === height &&
      window.scrollX === left &&
      window.scrollY === top
    )
      stopReadingRestore();
  }

  // Fit may resize the viewport after the pane reopens, but the timer never writes scroll.
  window.addEventListener("resize", applyReadingPosition);
  for (const type of ["wheel", "touchstart", "pointerdown", "keydown"]) {
    window.addEventListener(
      type,
      (event) => {
        if (event.isTrusted) stopReadingRestore();
      },
      { capture: true, passive: true },
    );
  }

  window.addEventListener("message", (event) => {
    const data = event.data;
    if (
      event.source !== window.parent ||
      event.origin !== parentOrigin ||
      data?.nonce !== nonce
    )
      return;
    if (destinations && data.type === "go-to") {
      goTo(data);
      return;
    }
    if (data.type === "sample-canvas") {
      if (sampleCanvas(document.documentElement)) scheduleLayout();
      return;
    }
    if (data.type === "measure-layout") {
      // Before its style sheets are in, a report can look far wider than it is.
      // The first frame or `load` answers instead; a hidden window has only `load`.
      if (!drawn && document.readyState !== "complete") return;
      if (animation) cancelAnimationFrame(animation);
      reportLayout(true);
      return;
    }
    if (data.type === "anchor-pick") {
      places.start();
      return;
    }
    if (data.type === "anchor-stop") {
      places.stop();
      return;
    }
    if (data.type === "restore-reading-position") {
      if (!savedReadingPosition) return;
      stopReadingRestore();
      restoringReadingPosition = savedReadingPosition;
      savedReadingPosition = undefined;
      restoreTimer = setTimeout(stopReadingRestore, 300);
      applyReadingPosition();
      return;
    }
    if (!Number.isSafeInteger(data.requestId) || data.requestId <= 0) return;
    if (data.type === "anchor-show") {
      if (
        typeof data.selector === "string" &&
        data.selector.length <= 8192 &&
        typeof data.quote === "string" &&
        data.quote.length <= 8192
      ) {
        const { requestId, steps } = data;
        if (Array.isArray(steps) && steps.length && steps.length <= 30)
          places
            .restore(data)
            .catch(() => ({ found: false, restored: false }))
            .then((result) => send("anchor-shown", { requestId, ...result }));
        else send("anchor-shown", { requestId, found: places.show(data) });
      }
    } else if (destinations && data.type === "elements-request") {
      send("elements", {
        requestId: data.requestId,
        items: places.targets(),
      });
    } else if (destinations && data.type === "parts-request") {
      send("parts", {
        requestId: data.requestId,
        items: previewParts(document),
      });
    } else if (data.type === "save-reading-position") {
      const scroller = lastScrolledElement?.deref();
      savedReadingPosition = restoringReadingPosition ?? {
        left: window.scrollX,
        top: window.scrollY,
        width: window.innerWidth,
        height: window.innerHeight,
        nested: scroller?.isConnected
          ? {
              target: lastScrolledElement,
              left: scroller.scrollLeft,
              top: scroller.scrollTop,
            }
          : undefined,
      };
      stopReadingRestore();
      send("reading-position-saved", { requestId: data.requestId });
    } else if (data.type === "check-location") {
      const path = pagePath(location.pathname);
      send("location-confirmed", {
        requestId: data.requestId,
        documentId,
        ...(path && path.length <= 8192 && { path }),
      });
    } else if (data.type === "find-clear") {
      find("", 0, data.requestId);
    } else if (
      (data.type === "find" || data.type === "find-refresh") &&
      typeof data.query === "string" &&
      data.query.length <= 8192
    ) {
      if (data.type === "find-refresh")
        find(data.query, 0, data.requestId, true);
      else if ([-1, 0, 1].includes(data.direction))
        find(data.query, data.direction, data.requestId);
    }
  });

  window.addEventListener(
    "click",
    (event) => {
      const path = call(clickPath, event, []);
      let link;
      for (let index = 0; index < path.length; index++) {
        const node = path[index];
        if (
          node instanceof Element &&
          call(matchesSelector, node, ["a[href], area[href]"])
        ) {
          link = node;
          break;
        }
      }
      if (!link || event.defaultPrevented) return;

      let url;
      try {
        url = new URL(link.getAttribute("href"), link.baseURI);
      } catch {
        event.preventDefault();
        return;
      }
      if (url.origin === location.origin && url.pathname.startsWith(scope)) {
        const path = pagePath(url.pathname);
        const target = link.getAttribute("target") ?? "";
        if (
          path &&
          path !== lastPath &&
          event.isTrusted &&
          event.button === 0 &&
          !event.metaKey &&
          !event.ctrlKey &&
          !event.altKey &&
          !event.shiftKey &&
          (!target || target === "_self") &&
          !link.hasAttribute("download")
        ) {
          // Wait for authored click handlers. If navigation happens before the
          // timer, pagehide can still report the hint from this document.
          const report = () => {
            window.clearTimeout(timer);
            window.removeEventListener("pagehide", report);
            if (!event.defaultPrevented) send("navigate", { path });
          };
          const timer = window.setTimeout(report, 0);
          window.addEventListener("pagehide", report, { once: true });
        }
        return;
      }

      event.preventDefault();
      if (
        linkNonce &&
        event.isTrusted &&
        event.button === 0 &&
        !link.hasAttribute("download") &&
        (url.protocol === "https:" || url.protocol === "mailto:")
      ) {
        postLink(
          {
            type: "open-external",
            nonce,
            linkNonce,
            url: url.href,
          },
          parentOrigin,
        );
      }
    },
    true,
  );

  const escapes = new WeakMap();
  window.addEventListener(
    "keydown",
    (event) => {
      if (!event.isTrusted || event.repeat) return;
      if (
        (event.metaKey || event.ctrlKey) &&
        !event.altKey &&
        !event.shiftKey &&
        event.key.toLowerCase() === "f"
      ) {
        event.preventDefault();
        send("open-find");
        return;
      }
      if (event.key !== "Escape") return;

      const path = event.composedPath();
      const dialog =
        document.querySelector("dialog[open]") ||
        path.some(
          (node) => node instanceof Element && node.closest("dialog[open]"),
        );
      if (dialog) return;
      const field = path.find(
        (node) =>
          node instanceof HTMLElement &&
          (node.isContentEditable || node.matches("input, textarea, select")),
      );
      escapes.set(event, { field });
    },
    true,
  );

  window.addEventListener("keydown", (event) => {
    const escape = escapes.get(event);
    if (!escape) return;
    // The report can still consume Escape in a later window listener.
    setTimeout(() => {
      if (event.defaultPrevented) return;
      if (escape.field) {
        if (escape.field.matches(":focus")) escape.field.blur();
      } else {
        send("escape");
      }
    }, 0);
  });

  function onLoad() {
    reportLocation();
    scheduleLayout();
  }

  window.addEventListener("load", () => {
    reportLocation();
    if (animation) cancelAnimationFrame(animation);
    reportLayout();
  });
  window.addEventListener("DOMContentLoaded", onLoad);
  window.addEventListener("hashchange", reportLocation);
  window.addEventListener("popstate", reportLocation);
  prefersDark.addEventListener("change", scheduleLayout);
  forcedColors.addEventListener("change", scheduleLayout);
  window.addEventListener("resize", scheduleLayout);
  window.addEventListener(
    "scroll",
    (event) => {
      if (event.target instanceof Element && !findElements.has(event.target))
        lastScrolledElement = new WeakRef(event.target);
      scheduleLayout();
    },
    true,
  );
  new MutationObserver((changes) => {
    const authored = changes.filter(({ target }) => !findElements.has(target));
    if (
      authored.some((change) => {
        if (change.type === "childList")
          return Array.from(change.removedNodes).some(
            (node) => !findElements.has(node),
          );
        // Authored CSS can hide or resize content through any attribute.
        return change.type === "characterData" || change.type === "attributes";
      })
    )
      shrinkRevision++;
    if (authored.length) scheduleLayout();
  }).observe(document, {
    attributes: true,
    characterData: true,
    childList: true,
    subtree: true,
  });
  onLoad();
}
