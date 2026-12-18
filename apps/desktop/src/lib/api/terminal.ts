import { Channel } from "@tauri-apps/api/core";
import { createContext, useContext } from "react";
import { invoke } from "@/lib/api/bridge-failure";
import type { MainObjectOwner } from "@/lib/api/bindings/MainObjectOwner";
import type { ResolvedTerminalFolder } from "@/lib/api/bindings/ResolvedTerminalFolder";
import type { TerminalFolderSource } from "@/lib/api/bindings/TerminalFolderSource";
import type { TerminalInfo } from "@/lib/api/bindings/TerminalInfo";
import type { TerminalOutputPage } from "@/lib/api/bindings/TerminalOutputPage";
import type { TerminalSettings } from "@/lib/api/bindings/TerminalSettings";
import type { TerminalStatus } from "@/lib/api/bindings/TerminalStatus";
import type { TerminalStreamEvent } from "@/lib/api/bindings/TerminalStreamEvent";

export type {
  MainObjectOwner,
  ResolvedTerminalFolder,
  TerminalFolderSource,
  TerminalInfo,
  TerminalOutputPage,
  TerminalSettings,
  TerminalStatus,
  TerminalStreamEvent,
};

export type TerminalEventHandler = (event: TerminalStreamEvent) => void;

export type TerminalSpawnOptions = {
  folderOverride?: string | null | undefined;
  cols: number;
  rows: number;
};

export type TerminalReadOutputOptions = {
  offset?: number | null | undefined;
  limit?: number | null | undefined;
};

export interface TerminalClient {
  resolveFolder(
    owner: MainObjectOwner,
    folderOverride?: string | null,
  ): Promise<ResolvedTerminalFolder>;
  spawn(
    owner: MainObjectOwner,
    options: TerminalSpawnOptions,
    onEvent: TerminalEventHandler,
  ): Promise<TerminalInfo>;
  attach(id: string, onEvent: TerminalEventHandler): Promise<TerminalInfo>;
  write(id: string, data: string, base64?: boolean): Promise<void>;
  resize(id: string, cols: number, rows: number): Promise<void>;
  close(id: string): Promise<boolean>;
  restart(
    id: string,
    cols: number,
    rows: number,
    onEvent: TerminalEventHandler,
  ): Promise<TerminalInfo>;
  list(owner?: MainObjectOwner | null): Promise<TerminalInfo[]>;
  setHidden(id: string, hidden: boolean): Promise<TerminalInfo>;
  runningForOwner(owner: MainObjectOwner): Promise<TerminalInfo[]>;
  closeOwner(owner: MainObjectOwner): Promise<number>;
  runningInFolder(folder: string): Promise<TerminalInfo[]>;
  closeInFolder(folder: string): Promise<number>;
  readOutput(
    id: string,
    options?: TerminalReadOutputOptions,
  ): Promise<TerminalOutputPage>;
  settings(): Promise<TerminalSettings>;
  setSettings(settings: TerminalSettings): Promise<TerminalSettings>;
}

/** Decodes a base64 PTY output chunk into raw bytes for xterm. */
export function decodeTerminalBase64(dataBase64: string): Uint8Array {
  if (!dataBase64) return new Uint8Array(0);
  const binary = atob(dataBase64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

function createEventChannel(
  onEvent: TerminalEventHandler,
): Channel<TerminalStreamEvent> {
  const channel = new Channel<TerminalStreamEvent>();
  channel.onmessage = onEvent;
  return channel;
}

export const terminalClient: TerminalClient = {
  resolveFolder(owner, folderOverride = null) {
    return invoke<ResolvedTerminalFolder>("terminal_resolve_folder", {
      owner,
      folderOverride,
    });
  },
  spawn(owner, options, onEvent) {
    return invoke<TerminalInfo>("terminal_spawn", {
      owner,
      folderOverride: options.folderOverride ?? null,
      cols: options.cols,
      rows: options.rows,
      onEvent: createEventChannel(onEvent),
    });
  },
  attach(id, onEvent) {
    return invoke<TerminalInfo>("terminal_attach", {
      id,
      onEvent: createEventChannel(onEvent),
    });
  },
  write(id, data, base64 = false) {
    return invoke<void>("terminal_write", {
      id,
      data,
      base64,
    });
  },
  resize(id, cols, rows) {
    return invoke<void>("terminal_resize", {
      id,
      cols,
      rows,
    });
  },
  close(id) {
    return invoke<boolean>("terminal_close", { id });
  },
  restart(id, cols, rows, onEvent) {
    return invoke<TerminalInfo>("terminal_restart", {
      id,
      cols,
      rows,
      onEvent: createEventChannel(onEvent),
    });
  },
  async list(owner = null) {
    const items = await invoke<TerminalInfo[] | undefined>("terminal_list", {
      owner,
    });
    return Array.isArray(items) ? items : [];
  },
  setHidden(id, hidden) {
    return invoke<TerminalInfo>("terminal_set_hidden", { id, hidden });
  },
  runningForOwner(owner) {
    return invoke<TerminalInfo[]>("terminal_running_for_owner", { owner });
  },
  closeOwner(owner) {
    return invoke<number>("terminal_close_owner", { owner });
  },
  runningInFolder(folder) {
    return invoke<TerminalInfo[]>("terminal_running_in_folder", { folder });
  },
  closeInFolder(folder) {
    return invoke<number>("terminal_close_in_folder", { folder });
  },
  readOutput(id, options) {
    return invoke<TerminalOutputPage>("terminal_read_output", {
      id,
      offset: options?.offset ?? null,
      limit: options?.limit ?? null,
    });
  },
  settings() {
    return invoke<TerminalSettings>("terminal_settings");
  },
  setSettings(settings) {
    return invoke<TerminalSettings>("set_terminal_settings", { settings });
  },
};

export const TerminalClientContext =
  createContext<TerminalClient>(terminalClient);

export function useTerminalClient(): TerminalClient {
  return useContext(TerminalClientContext);
}
