// Naming and finding places in a report, for discussions. Injected with bridge.js.
function previewAnchors(doc) {
  const BLOCKS =
    "h1,h2,h3,h4,h5,h6,p,li,blockquote,pre,tr,dt,dd,figure,figcaption,img";
  const HEADINGS = "h1,h2,h3,h4,h5,h6";
  const UNREAD = "script,style,noscript,template,[hidden]";
  const QUOTE = 300;
  const EXCERPT = 600;
  const PATH = 2000;

  const shorten = (text, limit) => Array.from(text).slice(0, limit).join("");

  function words(node) {
    if (node.nodeType === 3) return node.data;
    if (node.nodeType !== 1 && node.nodeType !== 11) return "";
    if (node.nodeType === 1) {
      if (node.matches(UNREAD)) return "";
      if (node.tagName === "IMG") return node.getAttribute("alt") ?? "";
    }
    return Array.from(node.childNodes, words).join("");
  }
  const clean = (text) => text.replace(/\s+/g, " ").trim();
  const read = (node) => clean(words(node));

  const holdsText = (element) =>
    Array.from(element.childNodes).some(
      (node) => node.nodeType === 3 && node.data.trim(),
    );
  const isBlock = (element) =>
    element.matches(BLOCKS) ||
    (element.tagName === "DIV" && holdsText(element));

  function blocks() {
    return Array.from(doc.body?.querySelectorAll("*") ?? []).filter(
      (element) =>
        isBlock(element) &&
        !element.closest(UNREAD) &&
        (element.checkVisibility?.() ?? true),
    );
  }

  function selectorOf(element) {
    const steps = [];
    for (
      let node = element;
      node && node !== doc.body;
      node = node.parentElement
    ) {
      const id = node.getAttribute("id");
      if (
        id &&
        /^[A-Za-z][\w-]*$/.test(id) &&
        doc.getElementById(id) === node
      ) {
        steps.unshift(`#${id}`);
        return steps.join(" > ");
      }
      const tag = node.localName;
      let index = 1;
      for (
        let before = node.previousElementSibling;
        before;
        before = before.previousElementSibling
      )
        if (before.localName === tag) index++;
      steps.unshift(`${tag}:nth-of-type(${index})`);
    }
    steps.unshift("body");
    return steps.join(" > ");
  }

  function headingAbove(element) {
    let found = "";
    for (const heading of doc.querySelectorAll(HEADINGS)) {
      // 4: the element follows the heading. 8: the heading contains it.
      if (heading === element || heading.compareDocumentPosition(element) & 4)
        found = read(heading);
    }
    return shorten(found, 300);
  }

  function describe(target) {
    let element = target;
    let selected = "";
    if (typeof target.cloneContents === "function") {
      selected = clean(words(target.cloneContents()));
      const inside = target.commonAncestorContainer;
      element = inside.nodeType === 1 ? inside : inside.parentElement;
      while (element && element !== doc.body && !isBlock(element))
        element = element.parentElement;
    }
    if (!element) return null;
    const selector = selectorOf(element);
    if (selector.length > PATH) return null;
    const text = read(element);
    return {
      selector,
      quote: shorten(selected || text, QUOTE),
      heading: headingAbove(element),
      excerpt: shorten(text, EXCERPT),
    };
  }

  /** The named element, or the only block holding its words; otherwise nothing. */
  function find({ selector, quote }) {
    let named = null;
    try {
      named = doc.querySelector(selector);
    } catch {
      // A selector from another version of the report may not parse.
    }
    if (named && (!quote || read(named).includes(quote))) return named;
    if (!quote) return null;
    const holders = blocks().filter((block) => read(block).includes(quote));
    const inner = holders.filter(
      (block) =>
        !holders.some((other) => other !== block && block.contains(other)),
    );
    return inner.length === 1 ? inner[0] : null;
  }

  // The things a comment can be pinned to in a Design: controls, pictures and the
  // smallest elements holding words. The viewer places the pointer itself, so the
  // page hears no click.
  const CONTROLS =
    'a[href],button,input,select,textarea,summary,[role="button"]';
  const NAMED = `${CONTROLS},img,label,h1,h2,h3,h4,h5,h6,p,li,td,th`;
  function targets() {
    const view = doc.defaultView;
    const found = [];
    for (const element of doc.body?.querySelectorAll("*") ?? []) {
      if (found.length === 400) break;
      if (
        !(element.matches(NAMED) || holdsText(element)) ||
        element.closest(UNREAD) ||
        element.parentElement?.closest(CONTROLS) ||
        !(element.checkVisibility?.() ?? true)
      )
        continue;
      const rect = element.getBoundingClientRect();
      if (
        !rect.width ||
        !rect.height ||
        rect.right <= 0 ||
        rect.bottom <= 0 ||
        rect.left >= view.innerWidth ||
        rect.top >= view.innerHeight
      )
        continue;
      const selector = selectorOf(element);
      const control = element.matches(CONTROLS);
      // What the person typed into a field is theirs, not the element's name.
      const words = clean(
        element.getAttribute("aria-label") ??
          (element.matches("input,select,textarea")
            ? (element.getAttribute("placeholder") ?? "")
            : read(element)),
      );
      if (selector.length > PATH || (!words && !control)) continue;
      found.push({
        selector,
        words: shorten(words, QUOTE),
        control,
        x: rect.left,
        y: rect.top,
        width: rect.width,
        height: rect.height,
      });
    }
    return found;
  }

  return { blocks, describe, find, targets };
}

// Picking a place by pointer or keyboard, and showing one. Nothing in the report is
// edited: the outline is a box of our own over it.
function previewPicker(
  doc,
  { send, ignore, trusted = (event) => event.isTrusted },
) {
  const view = doc.defaultView;
  const anchors = previewAnchors(doc);
  let box;
  let marked;
  let picking = false;
  let index = -1;

  function paint() {
    if (!marked?.isConnected) return;
    const rect = marked.getBoundingClientRect();
    Object.assign(box.style, {
      top: `${rect.top}px`,
      left: `${rect.left}px`,
      width: `${rect.width}px`,
      height: `${rect.height}px`,
    });
  }
  function mark(element) {
    if (!box?.isConnected) {
      box = doc.createElement("div");
      box.setAttribute("aria-hidden", "true");
      box.style.cssText =
        "position:fixed;pointer-events:none;z-index:2147483647;outline:3px solid #e8730c;outline-offset:2px;";
      ignore?.(box);
      doc.body.append(box);
    }
    marked = element;
    element.scrollIntoView?.({ block: "nearest", behavior: "instant" });
    paint();
  }
  function stop() {
    picking = false;
    marked = undefined;
    box?.remove();
  }
  function pick(target) {
    const place = target && anchors.describe(target);
    if (!place) return;
    stop();
    send("anchor-picked", place);
  }
  function selection() {
    const current = view.getSelection();
    return current?.rangeCount && current.toString().trim()
      ? current.getRangeAt(0)
      : null;
  }

  function start() {
    stop();
    const selected = selection();
    if (selected) return pick(selected);
    picking = true;
    index = -1;
    if (!anchors.blocks().length) {
      stop();
      send("anchor-unavailable");
    }
  }
  function show(place) {
    stop();
    const element = anchors.find(place);
    if (element) mark(element);
    return Boolean(element);
  }

  view.addEventListener(
    "keydown",
    (event) => {
      if (!picking || !trusted(event)) return;
      const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[
        event.key
      ];
      if (step) {
        const blocks = anchors.blocks();
        index = Math.min(Math.max(index + step, 0), blocks.length - 1);
        mark(blocks[index]);
      } else if (event.key === "Enter") pick(marked);
      else if (event.key === "Escape") {
        stop();
        send("anchor-cancelled");
      } else return;
      event.preventDefault();
      event.stopImmediatePropagation();
    },
    true,
  );
  view.addEventListener(
    "click",
    (event) => {
      if (!picking || !trusted(event)) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      let target = event.target;
      while (
        target &&
        target !== doc.body &&
        !anchors.blocks().includes(target)
      )
        target = target.parentElement;
      pick(selection() ?? (target === doc.body ? null : target));
    },
    true,
  );
  view.addEventListener("scroll", paint, true);
  view.addEventListener("resize", paint);

  return { start, stop, show, targets: anchors.targets };
}
