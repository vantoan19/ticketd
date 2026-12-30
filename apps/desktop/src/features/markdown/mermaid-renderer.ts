import type { MermaidConfig } from "mermaid";
import {
  diagramCacheKey,
  diagramInFlight,
  getCachedDiagramSvg,
  getLastInitializedDark,
  setCachedDiagramSvg,
  setLastInitializedDark,
} from "./mermaid-cache";

/** One stuck render must not leave every later diagram on its skeleton. */
const RENDER_TIMEOUT_MS = 10000;
function withTimeout<T>(work: Promise<T>, ms: number) {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(
      () =>
        reject(
          new Error(
            "Diagram rendering timed out. Check its source in the editor.",
          ),
        ),
      ms,
    );
    work.then(
      (value) => {
        clearTimeout(timer);
        resolve(value);
      },
      (reason: unknown) => {
        clearTimeout(timer);
        reject(
          reason instanceof Error ? reason : new Error("Rendering failed."),
        );
      },
    );
  });
}

export function mermaidConfig(dark: boolean): MermaidConfig {
  return {
    startOnLoad: false,
    look: "classic",
    layout: "dagre",
    securityLevel: "strict",
    theme: dark ? "dark" : "neutral",
    themeVariables: {
      fontFamily: "Geist, ui-sans-serif, system-ui, sans-serif",
      fontSize: "14px",
      // White boxes with a grey outline and a grey line (board F).
      ...(dark
        ? {}
        : {
            primaryColor: "#ffffff",
            mainBkg: "#ffffff",
            nodeBorder: "#cccccc",
            primaryBorderColor: "#cccccc",
            lineColor: "#4d4d4d",
          }),
    },
    htmlLabels: false,
    maxTextSize: 20000,
    maxEdges: 500,
    suppressErrorRendering: true,
    // 40 px boxes on a 76 px pitch (board F).
    flowchart: {
      htmlLabels: false,
      padding: 10.9,
      rankSpacing: 36,
      minNodeWidth: 108,
      nodeSpacing: 50,
      useMaxWidth: false,
    },
    secure: [
      "secure",
      "securityLevel",
      "startOnLoad",
      "look",
      "layout",
      "maxTextSize",
      "maxEdges",
      "suppressErrorRendering",
      "htmlLabels",
      "flowchart",
      "theme",
      "themeCSS",
      "themeVariables",
    ],
  };
}

/** A module fetch that fails while the app is still settling gets two more tries. */
async function loadMermaid() {
  for (let attempt = 0; ; attempt++) {
    try {
      return (await import("mermaid")).default;
    } catch (reason) {
      if (attempt >= 2) throw reason;
      await new Promise((resolve) => setTimeout(resolve, 400 * (attempt + 1)));
    }
  }
}

let queue = Promise.resolve();
let nextId = 0;

function validateDiagramSource(source: string) {
  if (source.length > 20000)
    throw new Error(
      "Diagram exceeds the 20,000 character rendering limit. Edit its source to simplify it.",
    );
  // Source remains untouched. Embedded directives/frontmatter cannot replace
  // application-owned security, styles, resource limits, or renderer settings.
  if (/%%\s*\{|^\s*---(?:\r?\n|\r)/.test(source))
    throw new Error(
      "Diagram configuration directives and frontmatter are unsupported. Edit the diagram source to remove configuration.",
    );
  // Image nodes may fetch during Mermaid's layout, before output sanitation.
  if (/\b(?:img|image)\s*:|!\[[^\]]*\]\s*\(/i.test(source))
    throw new Error(
      "Diagrams with external resources are unsupported. Remove image resources to render locally.",
    );
}

/** Synchronous LRU lookup for an already-sanitized diagram SVG. */
export function cachedDiagram(source: string, dark: boolean): string | null {
  return getCachedDiagramSvg(diagramCacheKey(source, dark));
}

export function renderDiagram(
  source: string,
  dark: boolean,
  active: () => boolean,
): Promise<string> {
  if (!active()) return Promise.resolve("");
  try {
    validateDiagramSource(source);
  } catch (reason) {
    return Promise.reject(
      reason instanceof Error ? reason : new Error("Rendering failed."),
    );
  }
  const key = diagramCacheKey(source, dark);
  const cached = getCachedDiagramSvg(key);
  if (cached) return Promise.resolve(cached);
  const existing = diagramInFlight.get(key);
  if (existing) {
    existing.actives.add(active);
    return existing.promise;
  }

  const actives = new Set<() => boolean>([active]);
  const hasActive = () => {
    for (const check of actives) {
      if (check()) return true;
    }
    return false;
  };

  const result = queue.then(async () => {
    if (!hasActive()) return "";
    const [mermaid, { default: DOMPurify }] = await Promise.all([
      loadMermaid(),
      import("dompurify"),
    ]);
    if (!hasActive()) return "";
    const hitAfterLoad = getCachedDiagramSvg(key);
    if (hitAfterLoad) return hitAfterLoad;
    const id = `ticketd-mermaid-${++nextId}`;
    const scratch = document.createElement("div");
    scratch.setAttribute("aria-hidden", "true");
    scratch.style.cssText =
      "position:absolute;left:-10000px;top:0;width:1200px;visibility:hidden;pointer-events:none;";
    document.body.append(scratch);
    try {
      if (getLastInitializedDark() !== dark) {
        mermaid.initialize(mermaidConfig(dark));
        setLastInitializedDark(dark);
      }
      const { svg } = await withTimeout(
        mermaid.render(id, source, scratch),
        RENDER_TIMEOUT_MS,
      );
      const sanitized = DOMPurify.sanitize(svg, {
        USE_PROFILES: { svg: true, svgFilters: true },
        FORBID_TAGS: [
          "foreignObject",
          "image",
          "a",
          "script",
          "iframe",
          "object",
        ],
        RETURN_DOM_FRAGMENT: true,
      });
      // SVG styles can reference remote paint servers even without HTML or
      // executable handlers. Keep local marker/gradient references only.
      const localStyles = (css: string) =>
        css
          .replace(/@import[^;]*;?/gi, "")
          .replace(/url\(([^)]*)\)/gi, (_match, value: string) =>
            /^\s*(["']?)#[\w:.-]+\1\s*$/.test(value) ? `url(${value})` : "none",
          );
      for (const element of sanitized.querySelectorAll("*")) {
        if (element.tagName.toLowerCase() === "style")
          element.textContent = localStyles(element.textContent ?? "");
        for (const attribute of Array.from(element.attributes)) {
          if (/href$/i.test(attribute.name) && !attribute.value.startsWith("#"))
            element.removeAttribute(attribute.name);
          else if (
            /style|fill|stroke|filter|mask|clip-path|marker/i.test(
              attribute.name,
            )
          )
            element.setAttribute(attribute.name, localStyles(attribute.value));
        }
      }
      const root = sanitized.querySelector("svg");
      if (!root) throw new Error("Renderer returned no SVG");
      root.style.removeProperty("max-width");
      const width = Number(root.getAttribute("viewBox")?.split(/[ ,]+/)[2]);
      if (Number.isFinite(width) && width > 0) root.style.width = `${width}px`;
      const html = root.outerHTML;
      if (html && hasActive()) setCachedDiagramSvg(key, html);
      return html;
    } finally {
      scratch.remove();
    }
  });
  const settled = result.finally(() => {
    if (diagramInFlight.get(key)?.promise === settled)
      diagramInFlight.delete(key);
  });
  diagramInFlight.set(key, { promise: settled, actives });
  // Mermaid configuration is global. Include initialization and rendering in one
  // queue so another document or theme cannot change config during a render.
  queue = settled.then(
    () => {},
    () => {},
  );
  return settled;
}
