export const DEFAULT_TABS_PANEL_WIDTH = 520;
/** Design v4 `PW_NARROW`: the default width once the window is too narrow for the Details column. */
export const NARROW_TABS_PANEL_WIDTH = 480;
export const MIN_TABS_PANEL_WIDTH = 410;
export const MIN_MAIN_WIDTH = 480;
export const DETAILS_COLUMN_WIDTH = 260;
export const RECORD_INSPECTOR_MIN_WIDTH = 920;

export const TABS_PANEL_WIDTH_STORAGE_KEY = "ticketd.tabs-panel.width.v1";
export const TABS_PANEL_OPEN_STORAGE_KEY = "ticketd.tabs-panel.open.v1";
export const TABS_OBJECT_STORAGE_PREFIX = "ticketd.tabs-panel.object.v1:";

export type MainObjectKind = "chat" | "ticket" | "plan" | "board";

/** Stable device-local storage key segment for one main object (`chat:<id>`, `ticket:<ref>`, `plan:<id>`). */
export function mainObjectKey(kind: MainObjectKind, id: string): string {
  return `${kind}:${id}`;
}

export type PersistedTabEntry<T> = {
  key: string;
  preview: boolean;
  target: T;
};

export type PersistedMainObjectTabs<T> = {
  open: boolean;
  active: string | null;
  tabs: readonly PersistedTabEntry<T>[];
};

export function resolveStorage(storage?: Storage): Storage | null {
  if (storage) return storage;
  try {
    if (typeof window !== "undefined" && window.localStorage) {
      return window.localStorage;
    }
  } catch {
    return null;
  }
  return null;
}

/** Maximum width the Tabs panel can take while leaving `MIN_MAIN_WIDTH` for main content. */
export function maxTabsPanelWidth(
  canvasWidth: number,
  minMainWidth = MIN_MAIN_WIDTH,
): number {
  if (!Number.isFinite(canvasWidth) || canvasWidth <= 0) return Infinity;
  return Math.max(MIN_TABS_PANEL_WIDTH, Math.round(canvasWidth) - minMainWidth);
}

/** Clamps a desired panel width to `[410, canvas - 480]` (when canvas is measured). */
export function clampTabsPanelWidth(
  desiredWidth: number,
  canvasWidth: number,
  minMainWidth = MIN_MAIN_WIDTH,
): number {
  const baseline =
    Number.isFinite(desiredWidth) && desiredWidth > 0
      ? Math.round(desiredWidth)
      : DEFAULT_TABS_PANEL_WIDTH;
  if (!Number.isFinite(canvasWidth) || canvasWidth <= 0) {
    return Math.max(MIN_TABS_PANEL_WIDTH, baseline);
  }
  // The untouched default narrows to 480 where Details docks into a popover anyway.
  const preferred =
    baseline === DEFAULT_TABS_PANEL_WIDTH &&
    Math.round(canvasWidth) - DEFAULT_TABS_PANEL_WIDTH - DETAILS_COLUMN_WIDTH <
      MIN_MAIN_WIDTH
      ? NARROW_TABS_PANEL_WIDTH
      : baseline;
  return Math.max(
    MIN_TABS_PANEL_WIDTH,
    Math.min(preferred, maxTabsPanelWidth(canvasWidth, minMainWidth)),
  );
}

/** Remaining main width beside Details (`260px`) and Tabs panel when open. */
export function remainingMainWidth(
  canvasWidth: number,
  panelOpen: boolean,
  panelWidth: number,
  detailsWidth = DETAILS_COLUMN_WIDTH,
  minMainWidth = MIN_MAIN_WIDTH,
): number {
  if (!Number.isFinite(canvasWidth) || canvasWidth <= 0) return Infinity;
  const occupiedPanel = panelOpen
    ? clampTabsPanelWidth(panelWidth, canvasWidth, minMainWidth)
    : 0;
  return Math.round(canvasWidth) - occupiedPanel - detailsWidth;
}

/**
 * Details renders inline between main content and Tabs panel while remaining
 * main width is at least 480px; below 480px it docks into a header popover.
 */
export function isDetailsDockedPopover(
  canvasWidth: number,
  panelOpen: boolean,
  panelWidth: number,
  detailsWidth = DETAILS_COLUMN_WIDTH,
): boolean {
  if (!Number.isFinite(canvasWidth) || canvasWidth <= 0) return false;
  return (
    remainingMainWidth(canvasWidth, panelOpen, panelWidth, detailsWidth) <
    MIN_MAIN_WIDTH
  );
}

/** Reads the device-local Tabs panel width (`520px` default, `>= 410px`). */
export function readTabsPanelWidth(storage?: Storage): number {
  const store = resolveStorage(storage);
  if (!store) return DEFAULT_TABS_PANEL_WIDTH;
  try {
    const raw = store.getItem(TABS_PANEL_WIDTH_STORAGE_KEY);
    if (raw === null) return DEFAULT_TABS_PANEL_WIDTH;
    const parsed = Number(raw);
    if (!Number.isFinite(parsed) || parsed <= 0) {
      return DEFAULT_TABS_PANEL_WIDTH;
    }
    return Math.max(MIN_TABS_PANEL_WIDTH, Math.round(parsed));
  } catch {
    return DEFAULT_TABS_PANEL_WIDTH;
  }
}

/** Writes the device-local Tabs panel width without syncing. */
export function writeTabsPanelWidth(width: number, storage?: Storage): void {
  const store = resolveStorage(storage);
  if (!store || !Number.isFinite(width) || width <= 0) return;
  try {
    store.setItem(
      TABS_PANEL_WIDTH_STORAGE_KEY,
      String(Math.max(MIN_TABS_PANEL_WIDTH, Math.round(width))),
    );
  } catch {
    // Ignore storage quota or private-mode failures cleanly.
  }
}

/** Reads the device-local Tabs panel open/closed state (defaults to closed). */
export function readTabsPanelOpen(storage?: Storage): boolean {
  const store = resolveStorage(storage);
  if (!store) return false;
  try {
    return store.getItem(TABS_PANEL_OPEN_STORAGE_KEY) === "true";
  } catch {
    return false;
  }
}

/** Writes the device-local Tabs panel open/closed state without syncing. */
export function writeTabsPanelOpen(open: boolean, storage?: Storage): void {
  const store = resolveStorage(storage);
  if (!store) return;
  try {
    if (!open) {
      store.removeItem(TABS_PANEL_OPEN_STORAGE_KEY);
      return;
    }
    store.setItem(TABS_PANEL_OPEN_STORAGE_KEY, "true");
  } catch {
    // Ignore storage failures cleanly.
  }
}

export function mainObjectTabsStorageKey(objectKey: string): string {
  return `${TABS_OBJECT_STORAGE_PREFIX}${objectKey}`;
}

/**
 * Reads persisted tab state for one main object (`chat:<id>`, `ticket:<ref>`,
 * `plan:<id>`). Corrupt payloads or invalid entries are discarded cleanly.
 */
export function readMainObjectTabs<T>(
  objectKey: string,
  validateTarget: (raw: unknown) => T | null,
  keyOf: (target: T) => string,
  storage?: Storage,
): PersistedMainObjectTabs<T> | null {
  const store = resolveStorage(storage);
  if (!store) return null;
  let raw: string | null;
  try {
    raw = store.getItem(mainObjectTabsStorageKey(objectKey));
  } catch {
    return null;
  }
  if (!raw) return null;
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return null;
    }
    const candidate = parsed as Record<string, unknown>;
    const open = typeof candidate.open === "boolean" ? candidate.open : false;
    const rawTabs = Array.isArray(candidate.tabs) ? candidate.tabs : [];
    const seenKeys = new Set<string>();
    const tabs: PersistedTabEntry<T>[] = [];
    for (const item of rawTabs) {
      if (!item || typeof item !== "object" || Array.isArray(item)) continue;
      const entry = item as Record<string, unknown>;
      const target = validateTarget(entry.target);
      if (!target) continue;
      const key = keyOf(target);
      if (seenKeys.has(key)) continue;
      seenKeys.add(key);
      tabs.push({
        key,
        preview: typeof entry.preview === "boolean" ? entry.preview : true,
        target,
      });
    }
    const rawActive =
      typeof candidate.active === "string" ? candidate.active : null;
    const active =
      rawActive && seenKeys.has(rawActive) ? rawActive : (tabs[0]?.key ?? null);
    if (!open && tabs.length === 0) return null;
    return { open, active, tabs };
  } catch {
    return null;
  }
}

/** Writes per-main-object tab state locally to the device; deletes when idle. */
export function writeMainObjectTabs<T>(
  objectKey: string,
  state: PersistedMainObjectTabs<T>,
  storage?: Storage,
): void {
  const store = resolveStorage(storage);
  if (!store) return;
  const storageKey = mainObjectTabsStorageKey(objectKey);
  try {
    if (!state.open && state.tabs.length === 0) {
      store.removeItem(storageKey);
      return;
    }
    store.setItem(
      storageKey,
      JSON.stringify({
        v: 1,
        open: state.open,
        active: state.active,
        tabs: state.tabs,
      }),
    );
  } catch {
    // Ignore storage failures cleanly.
  }
}
