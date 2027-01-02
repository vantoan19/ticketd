// ticketd dc-runtime
// Shows a `.dc.html` screen: fills the holes of its markup from the page's own component,
// runs its event handlers, repeats and hides what the markup asks for, and draws again
// after `setState`. ticketd's own; it loads nothing and sends nothing.
(function () {
  "use strict";
  if (window.DCLogic) return;

  // What the script does not know leaves its place empty and is counted.
  const unknown = { holes: new Set(), elements: new Set() };
  window.__dcUnknown = unknown;

  const hidden = document.createElement("style");
  hidden.textContent = "x-dc{display:none!important}";
  (document.head || document.documentElement).append(hidden);

  let draw = () => {};
  let pending = false;

  class DCLogic {
    constructor(props) {
      this.props = props || {};
      this.state = {};
    }
    setState(update, done) {
      const next =
        typeof update === "function" ? update(this.state, this.props) : update;
      const before = this.state;
      this.state = Object.assign({}, this.state, next);
      this.__previous = this.__previous || before;
      this.forceUpdate(done);
    }
    forceUpdate(done) {
      if (done) queueMicrotask(done);
      if (pending) return;
      pending = true;
      queueMicrotask(() => {
        pending = false;
        draw();
      });
    }
    renderVals() {
      return {};
    }
    componentDidMount() {}
    componentDidUpdate() {}
    componentWillUnmount() {}
  }
  window.DCLogic = DCLogic;

  function attempt(what) {
    try {
      return what();
    } catch (error) {
      console.error(error);
      return undefined;
    }
  }

  const HOLE = /\{\{([^{}]*)\}\}/g;
  const WHOLE = /^\s*\{\{([^{}]*)\}\}\s*$/;

  function lookup(expression, scope) {
    const path = expression.trim();
    if (path === "true") return true;
    if (path === "false") return false;
    if (path === "null") return null;
    if (/^-?\d+(\.\d+)?$/.test(path)) return Number(path);
    const [first, ...rest] = path.split(".");
    if (!(first in scope)) {
      unknown.holes.add(path);
      return undefined;
    }
    let value = scope[first];
    for (const part of rest) value = value == null ? undefined : value[part];
    return value;
  }

  function words(value) {
    return typeof value === "string" || typeof value === "number"
      ? String(value)
      : "";
  }

  function fill(text, scope) {
    return text.replace(HOLE, (_, expression) =>
      words(lookup(expression, scope)),
    );
  }

  function styleText(value) {
    return Object.entries(value)
      .map(([name, part]) => {
        const property = name.startsWith("--")
          ? name
          : name.replace(/[A-Z]/g, (c) => "-" + c.toLowerCase());
        return property + ":" + part;
      })
      .join(";");
  }

  const BOX =
    "display:inline-flex;align-items:center;justify-content:center;gap:4px;" +
    "box-sizing:border-box;max-width:100%;min-width:16px;min-height:16px;" +
    "padding:0 3px;overflow:hidden;white-space:nowrap;text-overflow:ellipsis;" +
    "vertical-align:middle;border:1px dashed currentColor;border-radius:4px;" +
    "opacity:.6;font:10px/14px system-ui,sans-serif";

  /** A component whose code is not here: a quiet box with its name. */
  function component(node, scope) {
    const name =
      node.getAttribute("component-from-global-scope") ||
      node.getAttribute("component") ||
      node.getAttribute("name") ||
      "Component";
    const inside = build(node.childNodes, scope);
    const said = inside.some((child) => child.tag || child.text.trim());
    return {
      tag: "span",
      attributes: [
        ["data-dc-component", name],
        ["title", name],
        ["style", BOX],
      ],
      events: {},
      children: said ? inside : [{ text: name.split(".").pop() }],
    };
  }

  function element(node, scope) {
    const tag = node.localName;
    if (tag === "helmet") return [];
    if (tag === "x-import") return [component(node, scope)];
    if (tag === "sc-if") {
      const value = WHOLE.exec(node.getAttribute("value") || "");
      return value && lookup(value[1], scope)
        ? build(node.childNodes, scope)
        : [];
    }
    if (tag === "sc-for") {
      const list = WHOLE.exec(node.getAttribute("list") || "");
      const items = list ? lookup(list[1], scope) : undefined;
      const as = node.getAttribute("as") || "item";
      return Array.isArray(items)
        ? items.flatMap((item, index) =>
            build(node.childNodes, { ...scope, [as]: item, $index: index }),
          )
        : [];
    }
    if (/^(sc|dc|x)-/.test(tag)) {
      unknown.elements.add(tag);
      return [];
    }
    const made = {
      tag,
      space: node.namespaceURI,
      attributes: [],
      events: {},
      ref: undefined,
      children: build(node.childNodes, scope),
    };
    for (const { name, value, namespaceURI } of node.attributes) {
      const whole = WHOLE.exec(value);
      const found = whole ? lookup(whole[1], scope) : fill(value, scope);
      if (name.startsWith("on") && whole) {
        if (typeof found === "function") {
          let type = name.slice(2);
          if (type === "doubleclick") type = "dblclick";
          if (type === "change" && (tag === "input" || tag === "textarea"))
            type = "input";
          made.events[type] = found;
        }
      } else if (name === "ref" && whole) {
        made.ref = found;
      } else if (name === "style" && found && typeof found === "object") {
        made.attributes.push([name, styleText(found)]);
      } else if (name.startsWith("aria-") && typeof found === "boolean") {
        made.attributes.push([name, String(found)]);
      } else if (
        found !== false &&
        found !== null &&
        found !== undefined &&
        typeof found !== "function" &&
        typeof found !== "object"
      ) {
        made.attributes.push([
          name,
          found === true ? "" : String(found),
          namespaceURI,
        ]);
      }
    }
    return [made];
  }

  function build(nodes, scope) {
    const made = [];
    for (const node of nodes) {
      if (node.nodeType === 3) {
        made.push({ text: fill(node.data, scope) });
      } else if (node.nodeType === 1) {
        made.push(...element(node, scope));
      }
    }
    return made;
  }

  function same(node, made) {
    if (!node) return false;
    if (made.tag === undefined) return node.nodeType === 3;
    return (
      node.nodeType === 1 &&
      node.localName === made.tag &&
      (!made.space || node.namespaceURI === made.space)
    );
  }

  function create(made) {
    if (made.tag === undefined) return document.createTextNode(made.text);
    return made.space
      ? document.createElementNS(made.space, made.tag)
      : document.createElement(made.tag);
  }

  /** Bring one element in line with what was built, keeping it where it can. */
  function update(node, made, refs) {
    if (made.tag === undefined) {
      if (node.data !== made.text) node.data = made.text;
      return;
    }
    const kept = (node.__dc = node.__dc || {
      names: [],
      events: {},
      heard: new Set(),
      filled: false,
      ref: undefined,
    });
    const names = made.attributes.map(([name]) => name);
    for (const name of kept.names)
      if (!names.includes(name)) node.removeAttribute(name);
    for (const [name, value, space] of made.attributes) {
      if (node.getAttribute(name) === value) continue;
      if (space) node.setAttributeNS(space, name, value);
      else node.setAttribute(name, value);
      if (name === "value" && "value" in node) node.value = value;
    }
    if (names.includes("checked") || kept.names.includes("checked"))
      node.checked = names.includes("checked");
    kept.names = names;
    kept.events = made.events;
    for (const type of Object.keys(made.events)) {
      if (kept.heard.has(type)) continue;
      kept.heard.add(type);
      node.addEventListener(type, (event) =>
        attempt(() => node.__dc.events[type]?.(event)),
      );
    }
    // An element the markup leaves empty may hold what the page's own code put there.
    if (made.children.length || kept.filled) patch(node, made.children, refs);
    kept.filled = made.children.length > 0;
    if (made.ref && made.ref !== kept.ref) refs.push([made.ref, node]);
    kept.ref = made.ref;
  }

  function patch(parent, children, refs) {
    children.forEach((made, index) => {
      let node = parent.childNodes[index];
      if (!same(node, made)) {
        const next = create(made);
        if (node) node.replaceWith(next);
        else parent.append(next);
        node = next;
      }
      update(node, made, refs);
    });
    while (parent.childNodes.length > children.length)
      parent.lastChild.remove();
  }

  function defaults(source) {
    const props = {};
    const declared = attempt(() =>
      JSON.parse(source?.getAttribute("data-props") || "{}"),
    );
    for (const [name, value] of Object.entries(declared || {}))
      if (value && typeof value === "object" && "default" in value)
        props[name] = value.default;
    return props;
  }

  function start() {
    const template = document.querySelector("x-dc");
    if (!template) return;
    const source = document.querySelector("script[data-dc-script]");
    const Component =
      (source &&
        attempt(() =>
          new Function(
            "DCLogic",
            source.textContent +
              "\n;return typeof Component === 'function' ? Component : DCLogic;",
          )(DCLogic),
        )) ||
      DCLogic;
    const props = defaults(source);
    const logic = attempt(() => new Component(props)) || new DCLogic(props);
    const values = () => ({
      ...props,
      ...attempt(() => logic.renderVals()),
    });

    const first = values();
    for (const helmet of template.querySelectorAll("helmet")) {
      for (const child of [...helmet.children]) {
        if (child.localName === "style")
          child.textContent = fill(child.textContent, first);
        document.head.append(child);
      }
      helmet.remove();
    }
    const root = document.createElement("div");
    root.setAttribute("data-dc-root", "");
    root.style.display = "contents";
    template.replaceWith(root);

    const render = (scope) => {
      const refs = [];
      attempt(() => patch(root, build(template.childNodes, scope), refs));
      for (const [ref, node] of refs)
        attempt(() => {
          if (typeof ref === "function") ref(node);
          else ref.current = node;
        });
    };
    render(first);
    attempt(() => logic.componentDidMount());
    draw = () => {
      const before = logic.__previous || logic.state;
      logic.__previous = undefined;
      render(values());
      attempt(() => logic.componentDidUpdate(props, before));
    };
    addEventListener("pagehide", () =>
      attempt(() => logic.componentWillUnmount()),
    );
  }

  if (document.readyState === "loading")
    addEventListener("DOMContentLoaded", start);
  else start();
})();
