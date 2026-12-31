// The parts of a Design's page, listed so that the viewer can tell what a new version
// changed: each one's tag, words, look and box, and the part it sits in. Injected with
// bridge.js. All of it is the page's own word, so the viewer checks what it receives.
function previewParts(doc) {
  const MOST = 1500;
  const UNREAD = "script,style,noscript,template,[hidden]";
  const LOOK = [
    "color",
    "background-color",
    "background-image",
    "font-size",
    "font-weight",
    "border-top-width",
    "border-top-color",
    "border-top-left-radius",
    "text-decoration-line",
    "opacity",
  ];
  const brief = (text) =>
    Array.from(text.replace(/\s+/g, " ").trim()).slice(0, 200).join("");
  const view = doc.defaultView;
  const found = [];
  const at = new Map();

  function words(element) {
    const own = element.matches("input,textarea")
      ? `${element.getAttribute("value") ?? ""} ${element.getAttribute("placeholder") ?? ""}`
      : element.matches("img")
        ? (element.getAttribute("alt") ?? "")
        : "";
    let text = own;
    for (const node of element.childNodes) {
      if (node.nodeType === 3) text += node.data;
      else if (node.nodeType === 1 && !node.matches(UNREAD))
        text += ` ${words(node)}`;
    }
    return text;
  }

  for (const element of doc.body?.querySelectorAll("*") ?? []) {
    if (found.length === MOST) break;
    // A picture drawn in the page is one part, whatever it is made of.
    if (
      element.closest(UNREAD) ||
      element.parentElement?.closest("svg") ||
      !(element.checkVisibility?.() ?? true)
    )
      continue;
    const rect = element.getBoundingClientRect();
    if (!rect.width || !rect.height) continue;
    const style = view.getComputedStyle(element);
    const source = element.matches("img,video")
      ? (element.getAttribute("src") ?? "")
      : element.localName === "svg"
        ? element.innerHTML
        : "";
    let parent = element.parentElement;
    while (parent && !at.has(parent)) parent = parent.parentElement;
    at.set(element, found.length);
    found.push({
      tag: element.localName,
      words: brief(words(element)),
      look: [
        ...LOOK.map((name) => style.getPropertyValue(name)),
        Math.round(rect.width),
        Math.round(rect.height),
        source.slice(-120),
      ]
        .join("|")
        .slice(0, 600),
      x: rect.left,
      y: rect.top,
      width: rect.width,
      height: rect.height,
      parent: parent ? at.get(parent) : -1,
    });
  }
  return found;
}
