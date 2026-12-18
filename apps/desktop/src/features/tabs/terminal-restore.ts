import { Channel } from "@tauri-apps/api/core";
import { BridgeFailure, invoke } from "@/lib/api/bridge-failure";
import type { MainObjectOwner } from "@/lib/api/bindings/MainObjectOwner";
import type { TerminalInfo } from "@/lib/api/bindings/TerminalInfo";
import type { TerminalStreamEvent } from "@/lib/api/bindings/TerminalStreamEvent";
import { mainObjectTabsStorageKey } from "@/features/tabs/tabs-storage";

export const TERMINAL_TABS_STORAGE_PREFIX = "ticketd.tabs-panel.terminals.v1:";
export const DEFAULT_TERMINAL_COLS = 80;
export const DEFAULT_TERMINAL_ROWS = 24;

/**
 * Device-local descriptor for one Terminal tab owned by a main object.
 * Stored in `localStorage` on this computer only (never synced).
 */
export type PersistedTerminalTab = {
  owner: MainObjectOwner;
  tabId: string;
  order: number;
  folder: string;
  title: string;
  /** Live backend PTY ID from the last session, used to avoid duplicate spawns before relaunch. */
  lastTerminalId?: string | undefined;
  /** Whether this terminal tab was hidden from agents on this device. */
  hiddenFromAgents?: boolean | undefined;
};

export type RestoredTerminalTab = {
  owner: MainObjectOwner;
  tabId: string;
  order: number;
  folder: string;
  title: string;
  terminal: TerminalInfo;
  /** `true` when a fresh shell was spawned after relaunch; `false` when reattached to a live PTY. */
  restoredFresh: boolean;
  /** `true` when the saved folder was unavailable and spawn fell back to the owner/default/home folder. */
  fellBackFolder: boolean;
};

export type RestoreOwnerTerminalsFailure = {
  tab: PersistedTerminalTab;
  reason: unknown;
};

export type RestoreOwnerTerminalsResult = {
  restored: RestoredTerminalTab[];
  /** Live terminals reported by the backend that had no persisted tab entry yet. */
  untrackedLive: TerminalInfo[];
  /** Persisted tabs purged because the owner was inactive or permanently invalid. */
  dropped: PersistedTerminalTab[];
  /** Persisted tabs that could not be spawned (non-fatal; other tabs still restore). */
  failed: RestoreOwnerTerminalsFailure[];
};

export type TerminalSpawnRequest = {
  owner: MainObjectOwner;
  folderOverride: string | null;
  cols: number;
  rows: number;
  onEvent?: ((event: TerminalStreamEvent) => void) | undefined;
};

export type TerminalRestoreClient = {
  list: (owner: MainObjectOwner) => Promise<TerminalInfo[]>;
  spawn: (request: TerminalSpawnRequest) => Promise<TerminalInfo>;
  setHidden?:
    ((id: string, hidden: boolean) => Promise<TerminalInfo>) | undefined;
};

export type RestoreOwnerTerminalsOptions = {
  client?: TerminalRestoreClient | undefined;
  storage?: Storage | undefined;
  cols?: number | undefined;
  rows?: number | undefined;
  onEventForTab?:
    | ((tabId: string) => ((event: TerminalStreamEvent) => void) | undefined)
    | undefined;
  /**
   * Optional stale-owner guard: return `false` if the owner was archived or
   * trashed externally (for example via CLI) so its persisted tabs are purged
   * instead of restored.
   */
  isOwnerActive?:
    ((owner: MainObjectOwner) => Promise<boolean> | boolean) | undefined;
};

function resolveStorage(storage?: Storage): Storage | null {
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

/** Canonical per-main-object key (`chat:<id>`, `ticket:<ref>`, `plan:<id>`). */
export function ownerStorageKey(owner: MainObjectOwner): string {
  return `${owner.kind}:${owner.id}`;
}

export function isSameOwner(a: MainObjectOwner, b: MainObjectOwner): boolean {
  return a.kind === b.kind && a.id === b.id;
}

export function terminalTabsStorageKey(owner: MainObjectOwner): string {
  return `${TERMINAL_TABS_STORAGE_PREFIX}${ownerStorageKey(owner)}`;
}

function parseOwner(raw: unknown): MainObjectOwner | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const candidate = raw as Record<string, unknown>;
  const kind = candidate.kind;
  const id = candidate.id;
  if (
    (kind === "chat" || kind === "ticket" || kind === "plan") &&
    typeof id === "string" &&
    id.trim().length > 0
  ) {
    return { kind, id };
  }
  return null;
}

function parsePersistedTab(
  raw: unknown,
  expectedOwner: MainObjectOwner,
): PersistedTerminalTab | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const entry = raw as Record<string, unknown>;
  const tabId = typeof entry.tabId === "string" ? entry.tabId.trim() : "";
  const folder = typeof entry.folder === "string" ? entry.folder.trim() : "";
  const title = typeof entry.title === "string" ? entry.title : "";
  const order =
    typeof entry.order === "number" && Number.isFinite(entry.order)
      ? entry.order
      : null;
  if (!tabId || !folder || order === null) return null;
  const parsedOwner = parseOwner(entry.owner);
  if (parsedOwner && !isSameOwner(parsedOwner, expectedOwner)) return null;
  const lastTerminalId =
    typeof entry.lastTerminalId === "string" &&
    entry.lastTerminalId.trim().length > 0
      ? entry.lastTerminalId
      : undefined;
  const hiddenFromAgents =
    typeof entry.hiddenFromAgents === "boolean" && entry.hiddenFromAgents
      ? true
      : undefined;
  return {
    owner: expectedOwner,
    tabId,
    order,
    folder,
    title,
    ...(lastTerminalId !== undefined && { lastTerminalId }),
    ...(hiddenFromAgents !== undefined && { hiddenFromAgents }),
  };
}

function normalizePersistedTabs(
  owner: MainObjectOwner,
  tabs: readonly PersistedTerminalTab[],
): PersistedTerminalTab[] {
  const seen = new Set<string>();
  const valid: PersistedTerminalTab[] = [];
  for (const tab of tabs) {
    const tabId = tab.tabId.trim();
    const folder = tab.folder.trim();
    if (!tabId || !folder || !Number.isFinite(tab.order)) continue;
    if (seen.has(tabId)) continue;
    seen.add(tabId);
    valid.push({
      owner,
      tabId,
      order: tab.order,
      folder,
      title: tab.title,
      ...(tab.lastTerminalId ? { lastTerminalId: tab.lastTerminalId } : {}),
      ...(tab.hiddenFromAgents ? { hiddenFromAgents: true } : {}),
    });
  }
  valid.sort((a, b) => a.order - b.order);
  return valid;
}

/** Reads device-local persisted terminal tabs for `owner`, sorted by `order`. */
export function readPersistedTerminalTabs(
  owner: MainObjectOwner,
  storage?: Storage,
): PersistedTerminalTab[] {
  const store = resolveStorage(storage);
  if (!store) return [];
  let raw: string | null;
  try {
    raw = store.getItem(terminalTabsStorageKey(owner));
  } catch {
    return [];
  }
  if (!raw) return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return [];
    }
    const candidate = parsed as Record<string, unknown>;
    const rawTabs = Array.isArray(candidate.tabs) ? candidate.tabs : [];
    const seen = new Set<string>();
    const tabs: PersistedTerminalTab[] = [];
    for (const item of rawTabs) {
      const tab = parsePersistedTab(item, owner);
      if (!tab || seen.has(tab.tabId)) continue;
      seen.add(tab.tabId);
      tabs.push(tab);
    }
    tabs.sort((a, b) => a.order - b.order);
    return tabs;
  } catch {
    return [];
  }
}

/**
 * Writes the owner's device-local terminal tabs (`localStorage`, never synced).
 * Deletes the storage key when empty so closed tabs stay closed after relaunch.
 */
export function writePersistedTerminalTabs(
  owner: MainObjectOwner,
  tabs: readonly PersistedTerminalTab[],
  storage?: Storage,
): void {
  const store = resolveStorage(storage);
  if (!store) return;
  const key = terminalTabsStorageKey(owner);
  const normalized = normalizePersistedTabs(owner, tabs);
  try {
    if (normalized.length === 0) {
      store.removeItem(key);
      return;
    }
    store.setItem(
      key,
      JSON.stringify({
        v: 1,
        owner,
        tabs: normalized,
      }),
    );
  } catch {
    // Ignore storage quota or private-mode failures cleanly.
  }
}

/** Inserts or updates one terminal tab descriptor for its owner, preserving order. */
export function upsertPersistedTerminalTab(
  tab: PersistedTerminalTab,
  storage?: Storage,
): PersistedTerminalTab[] {
  const existing = readPersistedTerminalTabs(tab.owner, storage);
  const next = existing.filter((entry) => entry.tabId !== tab.tabId);
  next.push(tab);
  const normalized = normalizePersistedTabs(tab.owner, next);
  writePersistedTerminalTabs(tab.owner, normalized, storage);
  return normalized;
}

/** Removes one closed terminal tab so it will not be restored on relaunch. */
export function removePersistedTerminalTab(
  owner: MainObjectOwner,
  tabId: string,
  storage?: Storage,
): PersistedTerminalTab[] {
  const existing = readPersistedTerminalTabs(owner, storage);
  const next = existing.filter((entry) => entry.tabId !== tabId);
  writePersistedTerminalTabs(owner, next, storage);
  return next;
}

/** Purges all persisted terminal tabs for `owner` on this device. */
export function clearPersistedTerminalTabs(
  owner: MainObjectOwner,
  storage?: Storage,
): void {
  const store = resolveStorage(storage);
  if (!store) return;
  try {
    store.removeItem(terminalTabsStorageKey(owner));
  } catch {
    // Ignore storage failures cleanly.
  }
}

/**
 * Counts persisted Browser tabs for `owner` from `tabs-storage.ts` (device-local).
 * Recognizes persisted entries whose `target.kind === "browser"`.
 */
export function countPersistedBrowserTabs(
  owner: MainObjectOwner,
  storage?: Storage,
): number {
  const store = resolveStorage(storage);
  if (!store) return 0;
  let raw: string | null;
  try {
    raw = store.getItem(mainObjectTabsStorageKey(ownerStorageKey(owner)));
  } catch {
    return 0;
  }
  if (!raw) return 0;
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return 0;
    }
    const rawTabs = (parsed as Record<string, unknown>).tabs;
    if (!Array.isArray(rawTabs)) return 0;
    let count = 0;
    for (const item of rawTabs) {
      if (!item || typeof item !== "object" || Array.isArray(item)) continue;
      const target = (item as Record<string, unknown>).target;
      if (
        target &&
        typeof target === "object" &&
        !Array.isArray(target) &&
        (target as Record<string, unknown>).kind === "browser"
      ) {
        count += 1;
      }
    }
    return count;
  } catch {
    return 0;
  }
}

/**
 * Clears all device-local persisted terminal tabs AND persisted main-object
 * tabs (`tabs-storage.ts`, including Browser tabs) for `owner`, ensuring a
 * confirmed archive or move to Trash never restores tabs on relaunch.
 */
export function clearPersistedOwnerTabs(
  owner: MainObjectOwner,
  storage?: Storage,
): void {
  clearPersistedTerminalTabs(owner, storage);
  const store = resolveStorage(storage);
  if (!store) return;
  try {
    store.removeItem(mainObjectTabsStorageKey(ownerStorageKey(owner)));
  } catch {
    // Ignore storage failures cleanly.
  }
}

function failureCodeOf(reason: unknown): string | null {
  if (reason instanceof BridgeFailure) return reason.kind;
  if (reason && typeof reason === "object" && "code" in reason) {
    const code = (reason as { code?: unknown }).code;
    return typeof code === "string" ? code : null;
  }
  return null;
}

function isFolderUnavailableError(reason: unknown): boolean {
  return failureCodeOf(reason) === "not_a_folder";
}

function isPermanentStaleError(reason: unknown): boolean {
  const code = failureCodeOf(reason);
  return code === "not_found" || code === "not_a_folder";
}

/** Default Tauri bridge client for terminal listing and fresh-shell spawning. */
export const defaultTerminalRestoreClient: TerminalRestoreClient = {
  async list(owner: MainObjectOwner): Promise<TerminalInfo[]> {
    const result = await invoke<TerminalInfo[]>("terminal_list", { owner });
    return Array.isArray(result) ? result : [];
  },
  async spawn(request: TerminalSpawnRequest): Promise<TerminalInfo> {
    const channel = new Channel<TerminalStreamEvent>();
    if (request.onEvent) {
      channel.onmessage = request.onEvent;
    }
    return invoke<TerminalInfo>("terminal_spawn", {
      owner: request.owner,
      folderOverride: request.folderOverride,
      cols: request.cols,
      rows: request.rows,
      onEvent: channel,
    });
  },
  async setHidden(id: string, hidden: boolean): Promise<TerminalInfo> {
    return invoke<TerminalInfo>("terminal_set_hidden", { id, hidden });
  },
};

const inflightRestores = new Map<
  string,
  Promise<RestoreOwnerTerminalsResult>
>();

async function restoreOwnerTerminalsInternal(
  owner: MainObjectOwner,
  options: RestoreOwnerTerminalsOptions,
): Promise<RestoreOwnerTerminalsResult> {
  const client = options.client ?? defaultTerminalRestoreClient;
  const storage = options.storage;
  const cols = options.cols ?? DEFAULT_TERMINAL_COLS;
  const rows = options.rows ?? DEFAULT_TERMINAL_ROWS;
  const persisted = readPersistedTerminalTabs(owner, storage);

  if (options.isOwnerActive) {
    const active = await options.isOwnerActive(owner);
    if (!active) {
      clearPersistedOwnerTabs(owner, storage);
      return {
        restored: [],
        untrackedLive: [],
        dropped: persisted,
        failed: [],
      };
    }
  }

  const liveList = await client.list(owner);
  const liveById = new Map<string, TerminalInfo>();
  for (const terminal of liveList) {
    liveById.set(terminal.id, terminal);
  }
  const matchedLiveIds = new Set<string>();

  const restored: RestoredTerminalTab[] = [];
  const dropped: PersistedTerminalTab[] = [];
  const failed: RestoreOwnerTerminalsFailure[] = [];
  const nextPersisted: PersistedTerminalTab[] = [];

  for (const saved of persisted) {
    const existingLive =
      (saved.lastTerminalId ? liveById.get(saved.lastTerminalId) : undefined) ??
      liveById.get(saved.tabId);

    if (existingLive) {
      matchedLiveIds.add(existingLive.id);
      restored.push({
        owner,
        tabId: saved.tabId,
        order: saved.order,
        folder: existingLive.folder,
        title: existingLive.title || existingLive.shell_name || saved.title,
        terminal: existingLive,
        restoredFresh: false,
        fellBackFolder: false,
      });
      nextPersisted.push({
        owner,
        tabId: saved.tabId,
        order: saved.order,
        folder: existingLive.folder,
        title: existingLive.title || existingLive.shell_name || saved.title,
        lastTerminalId: existingLive.id,
        ...(existingLive.hidden_from_agents ? { hiddenFromAgents: true } : {}),
      });
      continue;
    }

    const onEvent = options.onEventForTab?.(saved.tabId);
    let spawned: TerminalInfo | null = null;
    let fellBackFolder = false;
    let spawnError: unknown = null;

    try {
      spawned = await client.spawn({
        owner,
        folderOverride: saved.folder,
        cols,
        rows,
        onEvent,
      });
    } catch (reason) {
      if (isFolderUnavailableError(reason)) {
        try {
          spawned = await client.spawn({
            owner,
            folderOverride: null,
            cols,
            rows,
            onEvent,
          });
          fellBackFolder = true;
        } catch (fallbackReason) {
          spawnError = fallbackReason;
        }
      } else {
        spawnError = reason;
      }
    }

    if (!spawned) {
      failed.push({ tab: saved, reason: spawnError });
      if (isPermanentStaleError(spawnError)) {
        dropped.push(saved);
      } else {
        nextPersisted.push(saved);
      }
      continue;
    }

    let finalInfo = spawned;
    if (saved.hiddenFromAgents && client.setHidden) {
      try {
        finalInfo = await client.setHidden(spawned.id, true);
      } catch {
        // Keep the restored shell usable even if hidden toggle could not be applied.
      }
    }

    // Fresh shell title comes from the newly spawned shell (never a stale dead command).
    const freshTitle = finalInfo.title || finalInfo.shell_name || saved.title;
    restored.push({
      owner,
      tabId: saved.tabId,
      order: saved.order,
      folder: finalInfo.folder,
      title: freshTitle,
      terminal: finalInfo,
      restoredFresh: true,
      fellBackFolder,
    });
    nextPersisted.push({
      owner,
      tabId: saved.tabId,
      order: saved.order,
      folder: finalInfo.folder,
      title: freshTitle,
      lastTerminalId: finalInfo.id,
      ...(finalInfo.hidden_from_agents || saved.hiddenFromAgents
        ? { hiddenFromAgents: true }
        : {}),
    });
  }

  if (persisted.length > 0) {
    writePersistedTerminalTabs(owner, nextPersisted, storage);
  }

  const untrackedLive = liveList.filter(
    (terminal) => !matchedLiveIds.has(terminal.id),
  );

  return {
    restored,
    untrackedLive,
    dropped,
    failed,
  };
}

/**
 * Restores persisted terminal tabs for `owner` on this computer.
 *
 * - On app relaunch (no live PTY for a persisted tab), spawns a **fresh shell**
 *   in the saved `folder` preserving `tabId` and `order`, without replaying
 *   commands or reviving a previous process.
 * - If a saved folder was deleted, falls back gracefully to `folderOverride: null`
 *   (owner folder -> default terminal folder -> home folder).
 * - Deduplicates concurrent calls for the same owner (React StrictMode safe).
 */
export function restoreOwnerTerminals(
  owner: MainObjectOwner,
  options: RestoreOwnerTerminalsOptions = {},
): Promise<RestoreOwnerTerminalsResult> {
  const key = ownerStorageKey(owner);
  const existing = inflightRestores.get(key);
  if (existing && !options.storage && !options.client) {
    return existing;
  }
  const run = restoreOwnerTerminalsInternal(owner, options).finally(() => {
    if (inflightRestores.get(key) === run) {
      inflightRestores.delete(key);
    }
  });
  if (!options.storage && !options.client) {
    inflightRestores.set(key, run);
  }
  return run;
}
