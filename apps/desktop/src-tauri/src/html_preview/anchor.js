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
    const text = Array.from(node.childNodes, words).join("");
    // A part drawn on its own line reads apart from its neighbours.
    return node.nodeType === 1 && apart(node) ? ` ${text} ` : text;
  }
  function apart(element) {
    if (element.tagName === "BR") return true;
    const display = doc.defaultView?.getComputedStyle(element).display;
    return !!display && display !== "inline" && display !== "contents";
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
    // Spaces are not compared: parts on separate lines were once read together,
    // and a text selection still reads them so.
    const bare = (text) => text.replace(/\s+/g, "");
    const holds = (element) => bare(read(element)).includes(bare(quote));
    if (named && (!quote || holds(named))) return named;
    if (!quote) return null;
    const holders = blocks().filter(holds);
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
  const PICTURES = 'img,svg,canvas,video,[role="img"]';
  const NAMED = `${CONTROLS},${PICTURES},label,h1,h2,h3,h4,h5,h6,p,li,td,th`;
  const FIELDS_OF_A_FORM = "input,select,textarea";
  const brief = (text) => {
    const letters = Array.from(text);
    return letters.length > 40
      ? `${letters.slice(0, 39).join("").trimEnd()}…`
      : text;
  };
  const labelled = (element) =>
    clean(
      element.getAttribute("aria-label") ??
        element.getAttribute("alt") ??
        element.getAttribute("title") ??
        "",
    );
  // A label's own words, without those of the field inside it.
  const labelWords = (label) => {
    const copy = label.cloneNode(true);
    for (const inner of copy.querySelectorAll(`${FIELDS_OF_A_FORM},option`))
      inner.remove();
    return clean(words(copy));
  };
  // What a person would call it, from its own label, role and words.
  function nameOf(element) {
    const field = element.matches("label")
      ? element.querySelector(FIELDS_OF_A_FORM)
      : element.matches(FIELDS_OF_A_FORM)
        ? element
        : null;
    const role = element.getAttribute("role");
    const type = (element.getAttribute("type") ?? "").toLowerCase();
    const button =
      element.matches('button,summary,[role="button"]') ||
      (field && /^(button|submit|reset)$/.test(type));
    if (button) {
      const text = brief(
        labelled(element) ||
          read(element) ||
          (element.getAttribute("value") ?? ""),
      );
      return text ? `${text} button` : "Button";
    }
    if (field) {
      const own = element.matches("label")
        ? labelWords(element)
        : labelled(field) ||
          Array.from(field.labels ?? [], labelWords)
            .join(" ")
            .trim() ||
          clean(field.getAttribute("placeholder") ?? "");
      const kind = /^(checkbox|radio)$/.test(type) ? "option" : "field";
      const text = brief(own);
      return text ? `${text} ${kind}` : kind === "option" ? "Option" : "Field";
    }
    if (element.matches(PICTURES) || role === "img") return "Picture";
    const text = brief(labelled(element) || read(element));
    if (!text) return null;
    if (element.matches("a[href]")) return `${text} link`;
    return /^h[1-6]$/.test(element.localName) ? `Title “${text}”` : `“${text}”`;
  }
  // A card or a panel: something drawn as its own box around other things.
  function isBox(element, rect) {
    const view = doc.defaultView;
    if (
      element.children.length < 2 ||
      rect.width < 48 ||
      rect.height < 32 ||
      rect.width * rect.height > view.innerWidth * view.innerHeight * 0.6
    )
      return false;
    const style = view.getComputedStyle(element);
    return (
      (parseFloat(style.borderTopWidth) > 0 &&
        style.borderTopStyle !== "none") ||
      (style.boxShadow !== "" && style.boxShadow !== "none") ||
      !/^(transparent|rgba\(.*, 0\))?$/.test(style.backgroundColor)
    );
  }
  const boxName = (element) => {
    const title = element.querySelector(`${HEADINGS},strong,b`);
    const text = title ? brief(read(title)) : "";
    return text ? `${text} card` : "Box";
  };
  function targets() {
    const view = doc.defaultView;
    const found = [];
    for (const element of doc.body?.querySelectorAll("*") ?? []) {
      if (found.length === 400) break;
      // A piece of a control, a field or a picture stands for the whole of it.
      const own = element.matches(NAMED) || holdsText(element);
      if (
        element.closest(UNREAD) ||
        element.parentElement?.closest(`${CONTROLS},label,svg`) ||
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
      if (!own && !isBox(element, rect)) continue;
      const selector = selectorOf(element);
      const picture = element.matches(PICTURES);
      const control =
        element.matches(CONTROLS) ||
        (element.matches("label") && !!element.querySelector(FIELDS_OF_A_FORM));
      // What the person typed into a field is theirs, not the element's name.
      const words = clean(
        element.getAttribute("aria-label") ??
          (element.matches("input,select,textarea")
            ? (element.getAttribute("placeholder") ?? "")
            : element.matches("label")
              ? labelWords(element)
              : read(element)),
      );
      if (selector.length > PATH || (own && !words && !control && !picture))
        continue;
      found.push({
        selector,
        words: shorten(words, QUOTE),
        name: (own ? nameOf(element) : boxName(element)) ?? undefined,
        box: !own,
        picture,
        control,
        x: rect.left,
        y: rect.top,
        width: rect.width,
        height: rect.height,
      });
    }
    return found;
  }

  const named = (element) => {
    const selector = selectorOf(element);
    return selector.length > PATH ? null : selector;
  };

  return { blocks, describe, find, targets, selectorOf: named };
}

// What the person did on this page since it loaded, so that a place picked in a state
// the page was put in can be shown in that state again. Nothing that follows a link,
// submits a form or opens anything is kept or repeated; neither is a password,
// a payment card, a one-time code or a file.
function previewSteps(doc, anchors, trusted) {
  const view = doc.defaultView;
  const MOST = 30;
  const VALUE = 2000;
  const CONTROLS =
    'button,summary,input[type="button"],[role="button"],[role="tab"],[role="switch"],' +
    '[role="checkbox"],[role="radio"],[role="option"],[role="menuitem"],' +
    '[role="menuitemradio"],[role="menuitemcheckbox"],[onclick]';
  const FIELDS =
    /^(checkbox|radio|range|text|search|email|tel|url|number|date|time|datetime-local|month|week|color|select-one|textarea)$/;
  const secrets = new WeakSet();
  let steps = [];
  let replaying = false;
  let opened = false;
  // The activation being handled right now, dropped if it turns out to open something.
  let latest = null;

  const drop = () => {
    opened = true;
    if (latest) steps = steps.filter((step) => step !== latest);
    latest = null;
  };
  const leaves = (element) =>
    Boolean(element.closest("a[href],area[href],[formaction]")) ||
    Boolean(element.form && /^(submit|image|reset)$/.test(element.type));

  // Watched while the person works, and held back while their steps are repeated.
  const guard = (owner, name) => {
    const original = owner?.[name];
    if (typeof original !== "function") return;
    owner[name] = function (...args) {
      drop();
      return replaying ? null : Reflect.apply(original, this, args);
    };
  };
  for (const name of ["open", "alert", "confirm", "prompt", "print"])
    guard(view, name);
  for (const name of ["submit", "requestSubmit"])
    guard(view.HTMLFormElement?.prototype, name);
  view.addEventListener(
    "submit",
    (event) => {
      drop();
      if (replaying) event.preventDefault();
    },
    true,
  );

  function keep(step) {
    steps.push(step);
    steps = steps.slice(-MOST);
  }
  view.addEventListener(
    "click",
    (event) => {
      if (replaying || !trusted(event)) return;
      latest = null;
      const control = event.target?.closest?.(CONTROLS);
      if (!control || leaves(control)) return;
      const selector = anchors.selectorOf(control);
      if (!selector) return;
      latest = { selector };
      keep(latest);
      view.setTimeout(() => (latest = null), 0);
    },
    true,
  );
  function changed(event) {
    const field = event.target;
    if (field?.type === "password") secrets.add(field);
    if (replaying || !trusted(event) || !field?.matches) return;
    if (!field.matches("input,select,textarea") || !FIELDS.test(field.type))
      return;
    // Nor is a payment card or a one-time code: values are saved and synced.
    const fills = field.getAttribute("autocomplete") ?? "";
    if (secrets.has(field) || /password|\bcc-|one-time-code/i.test(fills))
      return;
    const selector = anchors.selectorOf(field);
    if (!selector) return;
    steps = steps.filter(
      (step) =>
        step.selector !== selector || !("value" in step || "checked" in step),
    );
    if (field.type === "checkbox" || field.type === "radio")
      keep({ selector, checked: field.checked });
    else if (field.value.length <= VALUE)
      keep({ selector, value: field.value });
  }
  view.addEventListener("input", changed, true);
  view.addEventListener("change", changed, true);
  // A field shown as text later is still the password it was typed as.
  view.addEventListener(
    "focus",
    (event) => {
      if (event.target?.type === "password") secrets.add(event.target);
    },
    true,
  );

  const pause = (ms) => new Promise((done) => view.setTimeout(done, ms));
  async function element(selector) {
    for (let tries = 0; tries < 10; tries++) {
      try {
        const found = doc.querySelector(selector);
        if (found) return found;
      } catch {
        return null;
      }
      await pause(50);
    }
    return null;
  }
  function set(field, value) {
    // The element's own setter, so that a framework watching the value sees the change.
    const own = Object.getOwnPropertyDescriptor(
      Object.getPrototypeOf(field),
      "value",
    );
    if (own?.set) own.set.call(field, value);
    else field.value = value;
    for (const type of ["input", "change"])
      field.dispatchEvent(new view.Event(type, { bubbles: true }));
  }
  /** Repeats `wanted` on a freshly loaded page; false when a step cannot be taken. */
  async function replay(wanted) {
    replaying = true;
    steps = [];
    try {
      for (const step of wanted) {
        const target = await element(step.selector);
        if (!target || leaves(target)) return false;
        opened = false;
        if ("value" in step) set(target, step.value);
        else if (!("checked" in step) || target.checked !== step.checked)
          target.click();
        await pause(0);
        if (opened) return false;
        steps.push({ ...step });
      }
      return true;
    } finally {
      replaying = false;
    }
  }

  return {
    list: () => steps.map((step) => ({ ...step })),
    forget: () => (steps = []),
    replay,
  };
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
    const steps = recorded.list();
    send("anchor-picked", steps.length ? { ...place, steps } : place);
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
  // After the listeners above, so a click that picks is not also kept as a step.
  const recorded = previewSteps(doc, anchors, trusted);

  /** Puts the page back in the state the place was picked in, then outlines it. */
  async function restore(place) {
    stop();
    const replayed = await recorded.replay(place.steps);
    await new Promise((done) => view.setTimeout(done, 0));
    const element = anchors.find(place);
    if (element) mark(element);
    return { found: Boolean(element), restored: replayed && Boolean(element) };
  }

  return {
    start,
    stop,
    show,
    restore,
    forget: recorded.forget,
    targets: anchors.targets,
  };
}
