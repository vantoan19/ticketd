import { Channel } from "@tauri-apps/api/core";
import { BridgeFailure, invoke } from "@/lib/api/bridge-failure";
import type { MainObjectOwner } from "@/lib/api/bindings/MainObjectOwner";
import type { TerminalInfo } from "@/lib/api/bindings/TerminalInfo";
import type { TerminalStreamEvent } from "@/lib/api/bindings/TerminalStreamEvent";
import type { SavedTerminal } from "./owner-tabs";

export const DEFAULT_TERMINAL_COLS = 80;
export const DEFAULT_TERMINAL_ROWS = 24;

export type RestoredTerminalTab = {
  tabId: string;
  folder: string;
  title: string;
  terminal: TerminalInfo;
  /** `true` when a fresh shell was spawned after relaunch; `false` when reattached to a live PTY. */
  restoredFresh: boolean;
  /** `true` when the saved folder was unavailable and spawn fell back to the owner/default/home folder. */
  fellBackFolder: boolean;
};

export type RestoreOwnerTerminalsFailure = {
  tab: SavedTerminal;
  reason: unknown;
};

export type RestoreOwnerTerminalsResult = {
  restored: RestoredTerminalTab[];
  /** Saved tabs to forget because their folder or owner no longer exists. */
  dropped: SavedTerminal[];
  /** Saved tabs that could not be spawned (non-fatal; other tabs still restore). */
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
  /** The Terminal tabs saved by an earlier session (from `OwnerTabs.claimRestore`). */
  saved: readonly SavedTerminal[];
  client?: TerminalRestoreClient | undefined;
  cols?: number | undefined;
  rows?: number | undefined;
};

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

/**
 * Gives every saved Terminal tab of `owner` a shell again on this computer.
 *
 * - A tab whose last shell is still alive (the window reloaded) reattaches to
 *   it, so no duplicate is spawned.
 * - Otherwise it spawns a **fresh shell** in the saved folder, without
 *   replaying commands or reviving a previous process.
 * - If the saved folder was deleted, falls back to `folderOverride: null`
 *   (owner folder -> default terminal folder -> home folder).
 */
export async function restoreOwnerTerminals(
  owner: MainObjectOwner,
  options: RestoreOwnerTerminalsOptions,
): Promise<RestoreOwnerTerminalsResult> {
  const client = options.client ?? defaultTerminalRestoreClient;
  const cols = options.cols ?? DEFAULT_TERMINAL_COLS;
  const rows = options.rows ?? DEFAULT_TERMINAL_ROWS;

  const liveById = new Map<string, TerminalInfo>();
  for (const terminal of await client.list(owner)) {
    liveById.set(terminal.id, terminal);
  }

  const restored: RestoredTerminalTab[] = [];
  const dropped: SavedTerminal[] = [];
  const failed: RestoreOwnerTerminalsFailure[] = [];

  for (const saved of options.saved) {
    const existingLive =
      (saved.lastTerminalId ? liveById.get(saved.lastTerminalId) : undefined) ??
      liveById.get(saved.tabId);

    if (existingLive) {
      restored.push({
        tabId: saved.tabId,
        folder: existingLive.folder,
        title: existingLive.title || existingLive.shell_name || saved.title,
        terminal: existingLive,
        restoredFresh: false,
        fellBackFolder: false,
      });
      continue;
    }

    let spawned: TerminalInfo | null = null;
    let fellBackFolder = false;
    let spawnError: unknown = null;

    try {
      spawned = await client.spawn({
        owner,
        folderOverride: saved.folder,
        cols,
        rows,
      });
    } catch (reason) {
      if (isFolderUnavailableError(reason)) {
        try {
          spawned = await client.spawn({
            owner,
            folderOverride: null,
            cols,
            rows,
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
      if (isPermanentStaleError(spawnError)) dropped.push(saved);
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
    restored.push({
      tabId: saved.tabId,
      folder: finalInfo.folder,
      title: finalInfo.title || finalInfo.shell_name || saved.title,
      terminal: finalInfo,
      restoredFresh: true,
      fellBackFolder,
    });
  }

  return { restored, dropped, failed };
}
