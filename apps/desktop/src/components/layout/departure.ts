type ScrollOffset = { element: HTMLElement; top: number; left: number };
type VerticalBounds = Pick<DOMRectReadOnly, "top" | "bottom">;

/** Keep the page's structure for CSS, with just the painted part of a Ticket list. */
export function copyPage(page: HTMLElement, pane: DOMRectReadOnly) {
  const scroll: ScrollOffset[] = [];

  function copyNode(node: Node): Node {
    const image = node.cloneNode(false);
    if (!(node instanceof Element) || !(image instanceof Element)) return image;

    if (image instanceof HTMLElement || image instanceof SVGElement) {
      image.style.setProperty("animation", "none");
      image.style.setProperty("transition", "none");
    }
    if (node instanceof HTMLElement && image instanceof HTMLElement) {
      // Text controls can scroll without child elements.
      if (node.hasChildNodes() || node.matches("textarea, input")) {
        const top = node.scrollTop;
        const left = node.scrollLeft;
        if (top || left) scroll.push({ element: image, top, left });
      }
      if (node.matches(".ticket-rows")) {
        copyTicketRows(node, image, pane, copyNode);
        return image;
      }
    }
    for (const child of node.childNodes) image.append(copyNode(child));
    return image;
  }

  const image = copyNode(page) as HTMLElement;
  detachIds(image);
  return { image, scroll };
}

let pictureNumber = 0;

/** Preserve CSS hooks and give local SVG references their own picture targets. */
function detachIds(image: HTMLElement) {
  const svgIds = new Map<string, string>();
  const prefix = `ticketd-view-picture-${++pictureNumber}`;
  let svgIdCount = 0;
  for (const element of [image, ...image.querySelectorAll("[id]")]) {
    if (!element.hasAttribute("id")) continue;
    if (element instanceof SVGElement) {
      const id = `${prefix}-${++svgIdCount}`;
      if (!svgIds.has(element.id)) svgIds.set(element.id, id);
      element.id = id;
    } else {
      // CSS keeps matching the picture's panel layout. Rows already use data-id.
      element.setAttribute("data-view-id", element.id);
      element.removeAttribute("id");
    }
  }
  if (svgIds.size === 0) return;

  const fragment = (id: string) => `#${svgIds.get(id) ?? id}`;
  const urls = (text: string) =>
    text.replace(
      /url\(\s*(['"]?)#([^\s'"()]+)\1\s*\)/gi,
      (_, quote: string, id: string) => `url(${quote}${fragment(id)}${quote})`,
    );
  for (const element of image.querySelectorAll("svg, svg *")) {
    for (const attribute of element.attributes) {
      const { value } = attribute;
      const updated =
        attribute.localName === "href" && value.startsWith("#")
          ? fragment(value.slice(1))
          : urls(value);
      if (updated !== value) attribute.value = updated;
    }
    if (element.localName === "style") {
      // Mermaid scopes its rules to the diagram id, including CSS paint URLs.
      element.textContent = urls(element.textContent ?? "").replace(
        /[^{}]+\{/g,
        (selector) =>
          selector.replace(/#([\w-]+)/g, (_, id: string) => fragment(id)),
      );
    }
  }
}

function scrollBounds(list: HTMLElement, pane: VerticalBounds) {
  let { top, bottom } = pane;
  for (let parent = list.parentElement; parent; parent = parent.parentElement) {
    const { overflowY, overflow } = getComputedStyle(parent);
    if (!/^(auto|scroll|hidden|clip|overlay)$/.test(overflowY || overflow))
      continue;
    const box = parent.getBoundingClientRect();
    const innerTop = box.top + parent.clientTop;
    top = Math.max(top, innerTop);
    bottom = Math.min(bottom, innerTop + parent.clientHeight);
  }
  return { top, bottom };
}

const STICKY_GROUP = ".ticket-group-header";

function copyTicketRows(
  list: HTMLElement,
  image: HTMLElement,
  pane: VerticalBounds,
  copyNode: (node: Node) => Node,
) {
  const { top, bottom } = scrollBounds(list, pane);
  const listBox = list.getBoundingClientRect();
  // Freeze row positions, including sticky headers, while keeping enough
  // scrollable space to replay the original pane's offset.
  Object.assign(image.style, {
    position: "relative",
    boxSizing: "border-box",
    height: `${listBox.height}px`,
  });
  if (bottom <= top) return;

  const copyRow = (row: Element, box: DOMRectReadOnly) => {
    if (box.bottom <= top || box.top >= bottom) return;
    const copy = copyNode(row) as HTMLElement;
    Object.assign(copy.style, {
      position: "absolute",
      boxSizing: "border-box",
      left: `${box.left - listBox.left}px`,
      top: `${box.top - listBox.top}px`,
      width: `${box.width}px`,
      height: `${box.height}px`,
      margin: "0",
      transform: "none",
    });
    image.append(copy);
  };

  const rows = list.children;
  let start = 0;
  let end = rows.length;
  // The list's ordinary rows are in vertical order. Sticky groups can be
  // visually outside that order, so seek using the next ordinary row.
  while (start < end) {
    const mid = (start + end) >>> 1;
    let row = rows.item(mid);
    while (row?.matches(STICKY_GROUP)) row = row.nextElementSibling;
    if (row && row.getBoundingClientRect().bottom <= top) start = mid + 1;
    else end = mid;
  }
  for (let i = start; i < rows.length; i++) {
    const row = rows[i]!;
    if (row.matches(STICKY_GROUP)) continue;
    const box = row.getBoundingClientRect();
    if (box.top >= bottom) break;
    copyRow(row, box);
  }
  // The groups are a bounded set of statuses, independent of the row count.
  for (const row of list.querySelectorAll(`:scope > ${STICKY_GROUP}`))
    copyRow(row, row.getBoundingClientRect());
}
