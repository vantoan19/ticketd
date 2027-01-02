// The values a person turns on a Design's screen. Each is one CSS custom property of the
// page: setting it on the root element shows it at once, and taking it away again puts
// the page's own style back.
function previewValues({ nonce, parentOrigin }, doc = document) {
  const view = doc.defaultView;
  if (view.parent === view || view.parent !== view.top) return;
  const NAME = /^--[A-Za-z0-9_-]+$/;

  // What the root's own style said before, for each property set here.
  const before = new Map();
  function apply(values) {
    const style = doc.documentElement.style;
    for (const [name, value] of before)
      value ? style.setProperty(name, value) : style.removeProperty(name);
    before.clear();
    for (const { name, value } of values) {
      if (!NAME.test(name) || typeof value !== "string") continue;
      before.set(name, style.getPropertyValue(name));
      style.setProperty(name, value);
    }
  }

  /** The elements whose style rules read the property. */
  function readers(name) {
    const uses = new RegExp(`var\\(\\s*${name}\\s*[,)]`);
    const found = new Set();
    const walk = (rules) => {
      for (const rule of rules) {
        if (rule.selectorText && uses.test(rule.style.cssText)) {
          try {
            for (const element of doc.querySelectorAll(rule.selectorText))
              found.add(element);
          } catch {
            // A selector of a state that cannot be asked about.
          }
        }
        if (rule.cssRules) walk(rule.cssRules);
      }
    };
    for (const sheet of doc.styleSheets) {
      try {
        walk(sheet.cssRules);
      } catch {
        // A sheet that cannot be read marks nothing.
      }
    }
    for (const element of doc.querySelectorAll("[style]"))
      if (uses.test(element.getAttribute("style"))) found.add(element);
    return found;
  }

  let marked = [];
  function mark(name) {
    for (const { element, outline, offset } of marked) {
      element.style.outline = outline;
      element.style.outlineOffset = offset;
    }
    marked = [];
    if (typeof name !== "string" || !NAME.test(name)) return;
    for (const element of readers(name)) {
      const { outline, outlineOffset: offset } = element.style;
      marked.push({ element, outline, offset });
      element.style.outline = "2px solid #2563eb";
      element.style.outlineOffset = "2px";
    }
  }

  view.addEventListener("message", (event) => {
    const data = event.data;
    if (
      event.source !== view.parent ||
      event.origin !== parentOrigin ||
      data?.nonce !== nonce
    )
      return;
    if (data.type === "values-apply" && Array.isArray(data.values))
      apply(data.values);
    else if (data.type === "values-mark") mark(data.name);
  });
}
