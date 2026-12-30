const MAX_CACHE_ENTRIES = 64;

export type InFlightDiagram = {
  promise: Promise<string>;
  actives: Set<() => boolean>;
};

export const diagramSvgCache = new Map<string, string>();
export const diagramInFlight = new Map<string, InFlightDiagram>();

let lastInitializedDark: boolean | null = null;

export function diagramCacheKey(source: string, dark: boolean): string {
  return `${dark ? "1" : "0"}\0${source}`;
}

export function getCachedDiagramSvg(key: string): string | null {
  const hit = diagramSvgCache.get(key);
  if (!hit) return null;
  diagramSvgCache.delete(key);
  diagramSvgCache.set(key, hit);
  return hit;
}

export function setCachedDiagramSvg(key: string, svg: string): void {
  if (!svg) return;
  if (diagramSvgCache.has(key)) diagramSvgCache.delete(key);
  diagramSvgCache.set(key, svg);
  if (diagramSvgCache.size > MAX_CACHE_ENTRIES) {
    const oldest = diagramSvgCache.keys().next().value;
    if (oldest !== undefined) diagramSvgCache.delete(oldest);
  }
}

export function getLastInitializedDark(): boolean | null {
  return lastInitializedDark;
}

export function setLastInitializedDark(dark: boolean): void {
  lastInitializedDark = dark;
}

/** Resets Mermaid render cache and theme initialization state between tests. */
export function clearDiagramCache(): void {
  diagramSvgCache.clear();
  diagramInFlight.clear();
  lastInitializedDark = null;
}
