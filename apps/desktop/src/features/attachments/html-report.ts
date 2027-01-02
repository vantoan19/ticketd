/**
 * Prepares a stored HTML report for the viewer's isolated frame. The frame is
 * sandboxed without scripts or the app's origin and inherits the app's content
 * security policy; this adds two more layers so a report can never reach the
 * network, another attachment (`attachment-media:`) or a link target:
 *
 * - a leading CSP that admits only inline styles and `data:` images and fonts
 *   (policies intersect, so a report cannot loosen it), and
 * - removal of scripts, event handlers, links, forms, frames and `<base>`, so
 *   nothing in the report navigates or runs (links do nothing in the preview).
 *
 * Working reports are parsed in an inert template that cannot start resource loads.
 */
export const REPORT_CSP =
  "default-src 'none'; base-uri 'none'; form-action 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:";

export type PreparedReport = {
  /** The document to put in the frame. */
  srcdoc: string;
  /** The report had scripts, which stay off. */
  scripts: boolean;
  /** The report points at files or pages that are not part of the attachment. */
  external: boolean;
  /** Nothing visible would show, or it depends on stylesheets that are not here. */
  unusable: boolean;
};

const REMOVED =
  "script, base, link, meta[http-equiv], iframe, frame, frameset, object, embed, animate, animateMotion, animateTransform, set";
const MEDIA = "svg, canvas, video, audio, table, hr, input, button, textarea";
const SVG_FETCHING = new Set(["image", "use", "feImage"]);
const NOT_TEXT = new Set(["STYLE", "SCRIPT", "NOSCRIPT", "TEMPLATE", "TITLE"]);
// A stylesheet that imports another, or draws from anything but an embedded `data:` URL.
// One lookahead past the quote and spaces, so `url("data:…")` is not read as remote.
const CSS_REMOTE = /@import|url\(\s*(?!["']?\s*(?:data:|#))/i;
const LOCAL_URL = /^\s*(?:data:|#|about:blank\s*$)/i;

export function reportWords(source: string) {
  const { root } = parseMarkup(source, true);
  for (const node of root.querySelectorAll(
    "head, script, style, noscript, template, title, [hidden], [aria-hidden='true']",
  ))
    node.remove();
  for (const node of root.querySelectorAll(
    "br, p, h1, h2, h3, h4, h5, h6, li, tr, div",
  ))
    node.after("\n");
  for (const node of root.querySelectorAll("td, th")) node.after(" ");
  return root.textContent ?? "";
}

function external(value: string | null): boolean {
  return value !== null && value.trim() !== "" && !LOCAL_URL.test(value);
}

/**
 * Serialising and parsing a document again does not always give the same document: text
 * inside a `<style>` or `<noscript>` can become elements (a mutation XSS payload hides a
 * `<meta http-equiv=refresh>` this way). The frame parses the markup a second time, so it is
 * stripped again until it comes out the same, leaving only the policy meta that was added.
 * Markup still changing after the last pass was never checked, so it returns `null`.
 */
export function settle(markup: string, inert = false): string | null {
  let current = markup;
  for (let pass = 0; pass < 4; pass += 1) {
    const { root, serialize } = parseMarkup(current, inert);
    let changed = false;
    for (const element of root.querySelectorAll(
      inert ? `${REMOVED}, template, noscript` : REMOVED,
    )) {
      if (
        !inert &&
        element.localName === "meta" &&
        element.getAttribute("content") === REPORT_CSP
      )
        continue;
      element.remove();
      changed = true;
    }
    for (const element of root.querySelectorAll("*")) {
      for (const attribute of [...element.attributes]) {
        const name = attribute.name.toLowerCase();
        const link = element.localName === "a" || element.localName === "area";
        if (
          name.startsWith("on") ||
          (link && ["href", "xlink:href", "target", "ping"].includes(name))
        ) {
          element.removeAttribute(attribute.name);
          changed = true;
        }
      }
      if (element.localName === "form" && element.hasAttribute("action")) {
        element.removeAttribute("action");
        changed = true;
      }
      if (element.hasAttribute("formaction")) {
        element.removeAttribute("formaction");
        changed = true;
      }
    }
    if (!changed) return current;
    current = serialize();
  }
  return null;
}

function parseMarkup(source: string, inert: boolean) {
  if (inert) {
    const template = document.createElement("template");
    // Template content has no browsing context while the parser creates resource elements.
    template.innerHTML = source;
    return {
      root: template.content,
      body: template.content,
      doc: null,
      serialize: () => template.innerHTML,
    };
  }
  const doc = new DOMParser().parseFromString(source, "text/html");
  return {
    root: doc,
    body: doc.body,
    doc,
    serialize: () => `<!doctype html>${doc.documentElement.outerHTML}`,
  };
}

const LIGHT_SCHEME = ":root{color-scheme:light !important}";

export function prepareReport(source: string, inert = false): PreparedReport {
  const { root, body, doc, serialize } = parseMarkup(source, inert);
  let scripts = root.querySelector("script") !== null;
  let outside = false;
  let stylesheets = false;
  for (const link of root.querySelectorAll("link[rel~='stylesheet' i]")) {
    stylesheets = true;
    if (external(link.getAttribute("href"))) outside = true;
  }
  const styled =
    root.querySelector("style") !== null ||
    root.querySelector("[style]") !== null;
  for (const element of root.querySelectorAll("*")) {
    for (const attribute of [...element.attributes]) {
      const name = attribute.name.toLowerCase();
      if (name.startsWith("on")) {
        scripts = true;
        element.removeAttribute(attribute.name);
      } else if (name === "href" && /^\s*javascript:/i.test(attribute.value)) {
        scripts = true;
      } else if (
        (name === "src" ||
          name === "srcset" ||
          name === "poster" ||
          name === "data") &&
        external(attribute.value)
      ) {
        outside = true;
      } else if (name === "style" && CSS_REMOTE.test(attribute.value)) {
        outside = true;
      } else if (
        // Older markup draws from the network too: a `background` or `lowsrc` picture, and
        // an SVG `<image>`, `<use>` or filter image that points at another file.
        (name === "background" ||
          name === "lowsrc" ||
          ((name === "href" || name === "xlink:href") &&
            SVG_FETCHING.has(element.localName))) &&
        external(attribute.value)
      ) {
        outside = true;
      }
    }
    if (element.localName === "style" && CSS_REMOTE.test(element.textContent)) {
      outside = true;
    }
    // Links do nothing here; Open covers anything interactive.
    if (element.localName === "a" || element.localName === "area") {
      element.removeAttribute("href");
      element.removeAttribute("target");
    }
    if (element.localName === "form") element.removeAttribute("action");
    if (element.hasAttribute("formaction"))
      element.removeAttribute("formaction");
  }
  for (const element of root.querySelectorAll(REMOVED)) element.remove();

  if (doc) {
    const csp = doc.createElement("meta");
    csp.setAttribute("http-equiv", "Content-Security-Policy");
    csp.setAttribute("content", REPORT_CSP);
    doc.head.prepend(csp);
    // The page sits on white paper in either theme.
    const scheme = doc.createElement("style");
    scheme.textContent = LIGHT_SCHEME;
    doc.head.append(scheme);
  }

  let text = false;
  const walker = document.createTreeWalker(body, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node && !text; node = walker.nextNode())
    text =
      (node.textContent ?? "").trim() !== "" &&
      !NOT_TEXT.has(node.parentElement?.tagName ?? "");
  const picture = [...body.querySelectorAll("img")].some(
    (image) =>
      !external(image.getAttribute("src")) && image.hasAttribute("src"),
  );
  const visible = text || picture || body.querySelector(MEDIA) !== null;
  const safe = settle(serialize(), inert);
  const srcdoc =
    doc || safe === null
      ? safe
      : `<!doctype html><html><head><meta http-equiv="Content-Security-Policy" content="${REPORT_CSP}"></head><body>${safe}<style>${LIGHT_SCHEME}</style></body></html>`;
  return {
    srcdoc: srcdoc ?? "",
    scripts,
    external: outside,
    // Empty, only stylesheets that are not part of the attachment, or markup that never settled.
    unusable:
      srcdoc === null || !visible || (stylesheets && !styled && outside),
  };
}
