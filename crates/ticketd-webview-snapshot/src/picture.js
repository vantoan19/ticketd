// Runs before the page's own scripts in the window that takes pictures of Designs.
(() => {
  // A Design reaches no network, and WebRTC does not ask the content policy.
  delete window.RTCPeerConnection;
  delete window.webkitRTCPeerConnection;
  // A window nobody sees must not be heard either, and must not wait for an answer.
  window.alert = () => {};
  window.confirm = () => false;
  window.prompt = () => null;
  window.print = () => {};
  addEventListener(
    "play",
    (event) => {
      event.target.muted = true;
    },
    true,
  );
  HTMLMediaElement.prototype.play = () =>
    Promise.reject(new DOMException("Muted", "NotAllowedError"));
  const Audio = window.AudioContext;
  if (Audio)
    window.AudioContext = class extends Audio {
      constructor(options) {
        super(options);
        this.suspend();
        this.resume = () => Promise.resolve();
      }
    };

  // What goes wrong on the page, noted from before its first script.
  const errors = [];
  const missing = [];
  const note = (list, limit, value) => {
    const text = String(value).slice(0, 500);
    if (list.length < limit && !list.includes(text)) list.push(text);
  };
  // Not the page's: the stubs above refuse media, the engine remarks on its own
  // resizing, and ticketd refuses the calls its own scripts make from this window.
  const ours =
    /^Muted$|^ResizeObserver loop|^[\w-]+\.\w+ not allowed|not allowed by ACL/;
  const failed = (message) => {
    if (!ours.test(message)) note(errors, 3, message);
  };
  addEventListener(
    "error",
    (event) => {
      const target = event.target;
      if (target === window) return failed(String(event.message));
      // Aborted media is not a file that is missing.
      if (target.error?.code === 1) return;
      const address =
        target.currentSrc ||
        target.src?.baseVal ||
        target.src ||
        target.href?.baseVal ||
        target.href ||
        target.data;
      if (address) note(missing, 20, new URL(address, document.baseURI));
    },
    true,
  );
  addEventListener("unhandledrejection", (event) =>
    failed(String(event.reason?.message ?? event.reason)),
  );
  addEventListener("securitypolicyviolation", (event) => {
    if (/^https?:/.test(event.blockedURI)) note(missing, 20, event.blockedURI);
  });

  const styles = window.getComputedStyle.bind(window);
  const shown = (element) =>
    element.checkVisibility?.({
      opacityProperty: true,
      visibilityProperty: true,
    }) ?? styles(element).visibility !== "hidden";
  const faults = () => {
    const root = document.documentElement;
    const body = document.body;
    if (!body) return { blank: true, errors, missing };
    const width = root.clientWidth;
    // The screen scrolls sideways.
    const scrolls =
      root.scrollWidth - width > 2 &&
      ![root, body].some((element) =>
        ["hidden", "clip"].includes(styles(element).overflowX),
      );
    const crosses = (rect, edge) =>
      rect.left < edge - 2 && rect.right > edge + 2;
    const cut = [];
    let words = false;
    const range = document.createRange();
    const walker = document.createTreeWalker(body, NodeFilter.SHOW_TEXT);
    for (let count = 0; count < 5000; count++) {
      const node = walker.nextNode();
      if (!node) break;
      const text = node.data.trim();
      const parent = node.parentElement;
      if (!text || !parent || parent.closest("script, style, noscript"))
        continue;
      if (!shown(parent)) continue;
      range.selectNodeContents(node);
      const rects = [...range.getClientRects()].filter(
        (rect) => rect.width > 1 && rect.height > 1,
      );
      if (!rects.length) continue;
      words = true;
      // The nearest box that keeps what is wider than itself, unless the text
      // says with dots that it goes on. What was moved into place, as on a board
      // that pans or a row of slides, is meant to reach beyond it.
      let box = parent;
      let asked = false;
      let moved = false;
      for (; box && box !== body && box !== root; box = box.parentElement) {
        const style = styles(box);
        if (style.overflowX === "visible") moved ||= style.transform !== "none";
        asked ||=
          style.textOverflow === "ellipsis" ||
          !["none", undefined].includes(style.webkitLineClamp);
        if (style.overflowX !== "visible") break;
      }
      let outside;
      if (box && box !== body && box !== root) {
        const overflow = styles(box).overflowX;
        if (asked || moved || overflow === "auto" || overflow === "scroll")
          continue;
        // A box of a pixel holds text for screen readers only.
        if (box.clientWidth <= 1) continue;
        const edges = box.getBoundingClientRect();
        // A miniature of a page is there to be seen, not read.
        if (edges.width < box.offsetWidth / 2) continue;
        outside = rects.some(
          (rect) => crosses(rect, edges.left) || crosses(rect, edges.right),
        );
      } else {
        outside = rects.some(
          (rect) =>
            crosses(rect, 0) ||
            crosses(rect, width) ||
            (scrolls && rect.left >= width - 2),
        );
      }
      if (outside) note(cut, 20, text.slice(0, 60));
    }
    const page = styles(body).backgroundColor;
    const paints = [...body.querySelectorAll("*")]
      .slice(0, 5000)
      .some((element) => {
        const box = element.getBoundingClientRect();
        if (box.width < 1 || box.height < 1 || !shown(element)) return false;
        if (/^(img|svg|canvas|video|iframe)$/i.test(element.localName))
          return true;
        const style = styles(element);
        return (
          style.backgroundImage !== "none" ||
          !["rgba(0, 0, 0, 0)", "transparent", page].includes(
            style.backgroundColor,
          )
        );
      });
    return {
      blank: !words && !paints && styles(body).backgroundImage === "none",
      errors,
      missing,
      fonts: [...document.fonts]
        .filter((font) => font.status === "error")
        .map((font) => font.family),
      wide: scrolls ? root.scrollWidth : null,
      cut,
    };
  };
  Object.defineProperty(window, "__ticketdFaults", { value: faults });

  // "drawn" only after the engine has rendered frames: a window the system does not
  // draw never gets them, and its picture is refused.
  const frame = window.requestAnimationFrame.bind(window);
  const next = () => new Promise((done) => frame(() => done()));
  const media = window.matchMedia.bind(window);
  let state = "loading";
  const draw = async () => {
    if (document.readyState !== "complete")
      await new Promise((done) =>
        addEventListener("load", done, { once: true }),
      );
    for (const image of document.images) image.loading = "eager";
    // Layout asks for the fonts and pictures that the first frame needs.
    await next();
    await next();
    await document.fonts.ready;
    await Promise.all(
      [...document.images].map((image) => image.decode().catch(() => {})),
    );
    await next();
    await next();
    state = document.visibilityState === "visible" ? "drawn" : "hidden";
  };
  Object.defineProperty(window, "__ticketdDrawn", {
    value: (dark) => {
      // A theme change reaches the page a moment after it is set.
      if (media("(prefers-color-scheme: dark)").matches !== dark)
        return "theme";
      if (state === "loading" && location.protocol !== "about:") {
        state = "drawing";
        draw();
      }
      return state;
    },
  });
})();
