// Changing a few words of a Design's screen by hand. Injected before bridge.js, so that
// while words are being written the keys and clicks do not reach the page.
function previewWords({ nonce, parentOrigin }, doc = document) {
  const view = doc.defaultView;
  if (view.parent === view || view.parent !== view.top) return;
  const anchors = previewAnchors(doc);
  const send = (type, fields) =>
    view.parent.postMessage({ type, nonce, ...fields }, parentOrigin);
  // The space HTML collapses; a no-break space is a letter.
  const SPACE = /[ \t\n\r\f]+/g;
  const collapsed = (text) => text.replace(SPACE, " ").replace(/^ | $/g, "");
  const around = (text) => [
    /^[ \t\n\r\f]*/.exec(text)[0],
    /[ \t\n\r\f]*$/.exec(text)[0],
  ];

  const textsOf = (element) =>
    Array.from(element.childNodes).filter(
      (node) => node.nodeType === 3 && collapsed(node.data),
    );

  /** The text under a point of the screen, and the element that holds it. */
  function at(x, y) {
    let element = doc.elementFromPoint(x, y);
    if (!element || element.closest("svg,script,style,textarea,select")) return;
    const range = doc.createRange();
    for (const node of textsOf(element)) {
      range.selectNodeContents(node);
      for (const box of range.getClientRects())
        if (
          x >= box.left &&
          x <= box.right &&
          y >= box.top &&
          y <= box.bottom
        ) {
          const selector = anchors.selectorOf(element);
          return selector && { selector, words: collapsed(node.data) };
        }
    }
  }

  const find = (selector, words) => {
    let element = null;
    try {
      element = doc.querySelector(selector);
    } catch {
      return;
    }
    return element && textsOf(element).find((n) => collapsed(n.data) === words);
  };
  const write = (node, words) => {
    const [before, after] = around(node.data);
    node.data = before + words + after;
  };

  // What the page said before the draft's edits, so that Undo needs no reload.
  let changed = [];
  function apply(edits) {
    for (const { node, data } of changed.reverse()) node.data = data;
    changed = [];
    for (const { selector, from, to } of edits) {
      const node = find(selector, from);
      if (!node) continue;
      changed.push({ node, data: node.data });
      write(node, to);
    }
  }

  let editing = null;
  function edit(requestId, selector, words) {
    const node = find(selector, words);
    if (!node || editing) return send("words-done", { requestId, words });
    const original = node.data;
    const [before, after] = around(original);
    const span = doc.createElement("span");
    span.setAttribute("contenteditable", "plaintext-only");
    span.setAttribute("role", "textbox");
    span.setAttribute("aria-label", "Text");
    // pre-wrap: else the engine writes a typed space as a no-break one, which is kept.
    span.style.cssText =
      "white-space:pre-wrap;-webkit-user-select:text;user-select:text;cursor:text;outline:2px solid #2563eb;outline-offset:2px;border-radius:2px";
    span.textContent = words;
    const lead = doc.createTextNode(before);
    const trail = doc.createTextNode(after);
    node.replaceWith(lead, span, trail);
    const end = (keep) => {
      if (!editing) return;
      editing = null;
      const written = collapsed(
        (keep ? span.textContent : words).replace(/[\r\n]+/g, " "),
      );
      lead.remove();
      trail.remove();
      node.data = before + (written || words) + after;
      span.replaceWith(node);
      // The draft keeps it from here on, so Undo can put the page's own words back.
      changed.push({ node, data: original });
      send("words-done", { requestId, words: written || words });
    };
    editing = { span, end };
    span.addEventListener("blur", () => end(true));
    span.focus({ preventScroll: true });
    const all = doc.createRange();
    all.selectNodeContents(span);
    view.getSelection()?.removeAllRanges();
    view.getSelection()?.addRange(all);
  }

  const keys = (event) => {
    if (!editing) return;
    event.stopImmediatePropagation();
    if (event.type !== "keydown") {
      // Space would press the button the words are in.
      if (event.key === " ") event.preventDefault();
      return;
    }
    if (event.key === "Enter" || event.key === "Escape") {
      event.preventDefault();
      editing.end(event.key === "Enter");
    } else if (event.key === " ") {
      event.preventDefault();
      doc.execCommand("insertText", false, " ");
    }
  };
  for (const type of ["keydown", "keypress", "keyup"])
    view.addEventListener(type, keys, true);
  view.addEventListener(
    "click",
    (event) => {
      if (!editing) return;
      event.preventDefault();
      event.stopImmediatePropagation();
    },
    true,
  );

  view.addEventListener("message", (event) => {
    const data = event.data;
    if (
      event.source !== view.parent ||
      event.origin !== parentOrigin ||
      data?.nonce !== nonce
    )
      return;
    const { type, requestId } = data;
    if (type === "words-apply" && Array.isArray(data.edits)) apply(data.edits);
    else if (type === "words-at")
      send("words-found", { requestId, ...at(data.x, data.y) });
    else if (type === "words-edit") edit(requestId, data.selector, data.words);
  });
}
