function startHtmlPreviewBridge({ nonce, parentOrigin, scope }) {
  // A nested document belongs to the report, not to the surrounding viewer.
  if (window.parent === window || window.parent !== window.top) return;

  const send = (type, fields = {}) =>
    window.parent.postMessage({ type, nonce, ...fields }, parentOrigin);

  function pagePath(pathname) {
    if (!pathname.startsWith(scope)) return;
    try {
      return decodeURIComponent(pathname.slice(scope.length));
    } catch {
      return;
    }
  }
  let lastPath;
  function reportLocation() {
    const path = pagePath(location.pathname);
    if (path && path !== lastPath) {
      lastPath = path;
      send("location", { path });
    }
  }

  let animation = 0;
  let observedRoot;
  let observedBody;
  let lastMetrics;
  const resize = new ResizeObserver(scheduleLayout);
  function scheduleLayout() {
    if (!animation) animation = requestAnimationFrame(reportLayout);
  }

  function reportLayout() {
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
    const metrics = { width, height, viewportWidth, clientWidth };
    if (
      width &&
      height &&
      clientWidth &&
      Object.keys(metrics).some((key) => metrics[key] !== lastMetrics?.[key])
    ) {
      lastMetrics = metrics;
      send("metrics", metrics);
    }
    paintFallback();
  }

  const allHighlights = "ticketd-preview-find";
  const currentHighlight = "ticketd-preview-find-current";
  const highlightStyle = document.createElement("style");
  highlightStyle.textContent =
    "::highlight(ticketd-preview-find) { background: #ffdb71; color: #211b10; }" +
    "::highlight(ticketd-preview-find-current) { background: #ffa651; color: #211b10; }";

  // The fallback paints inert markers over text ranges. Splitting text nodes
  // could invalidate the references an interactive report keeps to its own DOM.
  const fallback = document.createElement("div");
  fallback.setAttribute("aria-hidden", "true");
  fallback.style.cssText =
    "position:fixed;inset:0;overflow:hidden;pointer-events:none;z-index:2147483647;";

  let query = "";
  let matches = [];
  let activeMatch = -1;

  function visibleMatches(term) {
    if (!document.body || !term) return [];
    const pattern = new RegExp(
      term.replace(/[.*+?^$|()[\]{}\\]/g, "\\$&"),
      "giu",
    );
    const tree = document.createTreeWalker(
      document.body,
      NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT,
      {
        acceptNode(node) {
          const parent = node.parentElement;
          if (
            parent instanceof HTMLDetailsElement &&
            !parent.open &&
            node !== parent.querySelector(":scope > summary")
          )
            return NodeFilter.FILTER_REJECT;
          if (node.nodeType === Node.TEXT_NODE) return NodeFilter.FILTER_ACCEPT;
          if (
            node === fallback ||
            node.matches("script, style, noscript, template, [hidden]")
          )
            return NodeFilter.FILTER_REJECT;
          const style = getComputedStyle(node);
          return style.display === "none" ||
            style.contentVisibility === "hidden" ||
            style.opacity === "0"
            ? NodeFilter.FILTER_REJECT
            : NodeFilter.FILTER_SKIP;
        },
      },
    );

    const ranges = [];
    for (let node = tree.nextNode(); node; node = tree.nextNode()) {
      if (getComputedStyle(node.parentElement).visibility !== "visible")
        continue;
      for (const match of node.data.matchAll(pattern)) {
        const range = document.createRange();
        range.setStart(node, match.index);
        range.setEnd(node, match.index + match[0].length);
        // Collapsed subtrees can have visible styles without laying out any text.
        if (
          Array.from(range.getClientRects()).some(
            (rect) => rect.width && rect.height,
          )
        )
          ranges.push(range);
      }
    }
    return ranges;
  }

  function paintFallback() {
    if (!fallback.isConnected) return;
    const markers = document.createDocumentFragment();
    for (const [index, range] of matches.entries()) {
      for (const rect of range.getClientRects()) {
        if (
          rect.bottom <= 0 ||
          rect.right <= 0 ||
          rect.top >= innerHeight ||
          rect.left >= innerWidth
        )
          continue;
        const mark = document.createElement("mark");
        mark.style.cssText = [
          "position:absolute",
          "pointer-events:none",
          "top:" + rect.top + "px",
          "left:" + rect.left + "px",
          "width:" + rect.width + "px",
          "height:" + rect.height + "px",
          "background:" + (index === activeMatch ? "#ffa65180" : "#ffdb715e"),
        ].join(";");
        markers.append(mark);
      }
    }
    fallback.replaceChildren(markers);
  }

  function revealMatch(range) {
    range.startContainer.parentElement?.scrollIntoView({
      block: "nearest",
      inline: "nearest",
      behavior: "instant",
    });
    const rect = range.getBoundingClientRect();
    const offset = (start, end, limit) =>
      start < 0 ? start : Math.max(0, end - limit);
    window.scrollBy({
      left: offset(rect.left, rect.right, innerWidth),
      top: offset(rect.top, rect.bottom, innerHeight),
      behavior: "instant",
    });
  }

  function paintMatches() {
    const current = matches[activeMatch];
    if (CSS.highlights && typeof Highlight === "function") {
      const all = new Highlight();
      for (const range of matches) all.add(range);
      if (!highlightStyle.isConnected) document.head?.append(highlightStyle);
      CSS.highlights.set(allHighlights, all);
      CSS.highlights.set(currentHighlight, new Highlight(current));
    } else if (!fallback.isConnected) {
      document.body?.append(fallback);
    }
    revealMatch(current);
    paintFallback();
  }

  function clearHighlights() {
    CSS.highlights?.delete(allHighlights);
    CSS.highlights?.delete(currentHighlight);
    fallback.remove();
    fallback.replaceChildren();
  }

  function find(term, direction, requestId) {
    clearHighlights();
    const stepping = query === term && direction !== 0;
    query = term;
    matches = visibleMatches(term);
    const total = matches.length;
    if (total === 0) {
      activeMatch = -1;
    } else {
      activeMatch = stepping
        ? (activeMatch + direction + total) % total
        : direction === -1
          ? total - 1
          : 0;
      if (activeMatch < 0) activeMatch = total - 1;
      paintMatches();
    }
    const rect = matches[activeMatch]?.getBoundingClientRect();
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

  window.addEventListener("message", (event) => {
    const data = event.data;
    if (
      event.source !== window.parent ||
      event.origin !== parentOrigin ||
      data?.nonce !== nonce ||
      !Number.isSafeInteger(data.requestId) ||
      data.requestId <= 0
    )
      return;
    if (data.type === "check-location") {
      const path = pagePath(location.pathname);
      if (path) send("location-confirmed", { path, requestId: data.requestId });
    } else if (data.type === "find-clear") {
      find("", 0, data.requestId);
    } else if (
      data.type === "find" &&
      typeof data.query === "string" &&
      data.query.length <= 8192 &&
      [-1, 0, 1].includes(data.direction)
    ) {
      find(data.query, data.direction, data.requestId);
    }
  });

  window.addEventListener(
    "click",
    (event) => {
      const link = event
        .composedPath()
        .find(
          (node) =>
            node instanceof Element && node.matches("a[href], area[href]"),
        );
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
          // A failed destination might never have a working bridge of its own.
          send("navigate", { path });
        }
        return;
      }

      event.preventDefault();
      if (
        event.isTrusted &&
        event.button === 0 &&
        !link.hasAttribute("download") &&
        (url.protocol === "https:" || url.protocol === "mailto:")
      )
        send("open-external", { url: url.href });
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
  window.addEventListener("resize", scheduleLayout);
  window.addEventListener("scroll", scheduleLayout, true);
  new MutationObserver((changes) => {
    if (changes.some(({ target }) => !fallback.contains(target)))
      scheduleLayout();
  }).observe(document, {
    attributes: true,
    characterData: true,
    childList: true,
    subtree: true,
  });
  onLoad();
}
