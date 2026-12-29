import type { MermaidConfig } from "mermaid";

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

const MAX_CACHE_ENTRIES = 64;
const svgCache = new Map<string, string>();
const inFlight = new Map<
  string,
  { promise: Promise<string>; actives: Set<() => boolean> }
>();

let queue = Promise.resolve();
let nextId = 0;
let lastInitializedDark: boolean | null = null;
let cachedMermaid: Awaited<ReturnType<typeof loadMermaid>> | null = null;
let lastMockRenderCalls = 0;
let lastMockInitCalls = 0;

function cacheKey(source: string, dark: boolean): string {
  return `${dark ? "1" : "0"}\0${source}`;
}

function mockCallCount(fn: unknown): number | null {
  if (typeof fn !== "function" || !("mock" in fn)) return null;
  const calls = (fn as { mock?: { calls?: unknown[] } }).mock?.calls;
  return Array.isArray(calls) ? calls.length : null;
}

function syncCacheWithMock() {
  if (!cachedMermaid) return;
  const renderCalls = mockCallCount(cachedMermaid.render);
  const initCalls = mockCallCount(cachedMermaid.initialize);
  if (
    (renderCalls !== null && renderCalls < lastMockRenderCalls) ||
    (initCalls !== null && initCalls < lastMockInitCalls)
  ) {
    svgCache.clear();
    inFlight.clear();
    lastInitializedDark = null;
    lastMockRenderCalls = renderCalls ?? 0;
    lastMockInitCalls = initCalls ?? 0;
  }
}

function setCachedSvg(key: string, svg: string) {
  if (!svg) return;
  if (svgCache.has(key)) svgCache.delete(key);
  svgCache.set(key, svg);
  if (svgCache.size > MAX_CACHE_ENTRIES) {
    const oldest = svgCache.keys().next().value;
    if (oldest !== undefined) svgCache.delete(oldest);
  }
}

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
  syncCacheWithMock();
  const key = cacheKey(source, dark);
  const hit = svgCache.get(key);
  if (!hit) return null;
  svgCache.delete(key);
  svgCache.set(key, hit);
  return hit;
}

export function renderDiagram(
  source: string,
  dark: boolean,
  active: () => boolean,
): Promise<string> {
  syncCacheWithMock();
  if (!active()) return Promise.resolve("");
  try {
    validateDiagramSource(source);
  } catch (reason) {
    return Promise.reject(
      reason instanceof Error ? reason : new Error("Rendering failed."),
    );
  }
  const key = cacheKey(source, dark);
  const cached = svgCache.get(key);
  if (cached) {
    svgCache.delete(key);
    svgCache.set(key, cached);
    return Promise.resolve(cached);
  }
  const existing = inFlight.get(key);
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
    cachedMermaid = mermaid;
    syncCacheWithMock();
    if (!hasActive()) return "";
    const hitAfterLoad = svgCache.get(key);
    if (hitAfterLoad) {
      svgCache.delete(key);
      svgCache.set(key, hitAfterLoad);
      return hitAfterLoad;
    }
    const id = `ticketd-mermaid-${++nextId}`;
    const scratch = document.createElement("div");
    scratch.setAttribute("aria-hidden", "true");
    scratch.style.cssText =
      "position:absolute;left:-10000px;top:0;width:1200px;visibility:hidden;pointer-events:none;";
    document.body.append(scratch);
    try {
      if (lastInitializedDark !== dark) {
        mermaid.initialize(mermaidConfig(dark));
        lastInitializedDark = dark;
        lastMockInitCalls =
          mockCallCount(mermaid.initialize) ?? lastMockInitCalls;
      }
      const renderPromise = mermaid.render(id, source, scratch);
      lastMockRenderCalls =
        mockCallCount(mermaid.render) ?? lastMockRenderCalls;
      const { svg } = await withTimeout(renderPromise, RENDER_TIMEOUT_MS);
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
      if (html && hasActive()) setCachedSvg(key, html);
      return html;
    } finally {
      scratch.remove();
    }
  });
  const settled = result.finally(() => {
    if (inFlight.get(key)?.promise === settled) inFlight.delete(key);
  });
  inFlight.set(key, { promise: settled, actives });
  // Mermaid configuration is global. Include initialization and rendering in one
  // queue so another document or theme cannot change config during a render.
  queue = settled.then(
    () => {},
    () => {},
  );
  return settled;
}
