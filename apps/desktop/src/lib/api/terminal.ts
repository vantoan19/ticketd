import { Channel } from "@tauri-apps/api/core";
import { createContext, useContext } from "react";
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { ValidatedWire } from "@/lib/api/validated-wire";
import type { MainObjectOwner as WireMainObjectOwner } from "@/lib/api/bindings/MainObjectOwner";
import type { ResolvedTerminalFolder as WireResolvedTerminalFolder } from "@/lib/api/bindings/ResolvedTerminalFolder";
import type { TerminalFolderSource as WireTerminalFolderSource } from "@/lib/api/bindings/TerminalFolderSource";
import type { TerminalInfo as WireTerminalInfo } from "@/lib/api/bindings/TerminalInfo";
import type { TerminalOutputPage as WireTerminalOutputPage } from "@/lib/api/bindings/TerminalOutputPage";
import type { TerminalSettings as WireTerminalSettings } from "@/lib/api/bindings/TerminalSettings";
import type { TerminalStatus as WireTerminalStatus } from "@/lib/api/bindings/TerminalStatus";
import type { TerminalStreamEvent as WireTerminalStreamEvent } from "@/lib/api/bindings/TerminalStreamEvent";

const mainObjectOwnerSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({ kind: z.literal("chat"), id: z.string() }),
    z.object({ kind: z.literal("ticket"), id: z.string() }),
    z.object({ kind: z.literal("plan"), id: z.string() }),
    z.object({ kind: z.literal("board"), id: z.string() }),
  ]),
);

const terminalFolderSourceSchema = lazySchema(() =>
  z.enum([
    "override",
    "chat",
    "ticket_project",
    "plan_project",
    "default_setting",
    "home",
  ]),
);

const resolvedTerminalFolderSchema = lazySchema(() =>
  z.object({
    folder: z.string(),
    source: terminalFolderSourceSchema,
  }),
);

const terminalStatusSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({ kind: z.literal("running") }),
    z.object({ kind: z.literal("exited"), code: z.number().int() }),
  ]),
);

const terminalInfoSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    owner: mainObjectOwnerSchema,
    folder: z.string(),
    shell_name: z.string(),
    title: z.string(),
    status: terminalStatusSchema,
    hidden_from_agents: z.boolean(),
    order: z.number().int().nonnegative(),
  }),
);

const terminalInfoListSchema = lazySchema(() => z.array(terminalInfoSchema));

const terminalOutputPageSchema = lazySchema(() =>
  z.object({
    terminal_id: z.string(),
    lines: z.array(z.string()),
    offset: z.number().int().nonnegative(),
    next_offset: z.number().int().nonnegative(),
    total_lines: z.number().int().nonnegative(),
    truncated: z.boolean(),
    has_more: z.boolean(),
    status: terminalStatusSchema,
  }),
);

const terminalSettingsSchema = lazySchema(() =>
  z.object({
    default_folder: z.string().nullable(),
  }),
);

const terminalStreamEventSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({
      kind: z.literal("output"),
      id: z.string(),
      data_base64: z.string(),
    }),
    z.object({
      kind: z.literal("title"),
      id: z.string(),
      title: z.string(),
    }),
    z.object({
      kind: z.literal("status"),
      id: z.string(),
      status: terminalStatusSchema,
    }),
    z.object({
      kind: z.literal("exit"),
      id: z.string(),
      code: z.number().int(),
    }),
  ]),
);

const closedCountSchema = lazySchema(() => z.number().int().nonnegative());
const closedFlagSchema = lazySchema(() => z.boolean());

export type MainObjectOwner = ValidatedWire<
  typeof mainObjectOwnerSchema,
  WireMainObjectOwner
>;
export type TerminalFolderSource = ValidatedWire<
  typeof terminalFolderSourceSchema,
  WireTerminalFolderSource
>;
export type ResolvedTerminalFolder = ValidatedWire<
  typeof resolvedTerminalFolderSchema,
  WireResolvedTerminalFolder
>;
export type TerminalStatus = ValidatedWire<
  typeof terminalStatusSchema,
  WireTerminalStatus
>;
export type TerminalInfo = ValidatedWire<
  typeof terminalInfoSchema,
  WireTerminalInfo
>;
export type TerminalOutputPage = ValidatedWire<
  typeof terminalOutputPageSchema,
  WireTerminalOutputPage
>;
export type TerminalSettings = ValidatedWire<
  typeof terminalSettingsSchema,
  WireTerminalSettings
>;
export type TerminalStreamEvent = ValidatedWire<
  typeof terminalStreamEventSchema,
  WireTerminalStreamEvent
>;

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

function createEventChannel(onEvent: TerminalEventHandler): Channel<unknown> {
  const channel = new Channel<unknown>();
  channel.onmessage = (payload) => {
    const parsed = terminalStreamEventSchema.safeParse(payload);
    if (parsed.success) {
      onEvent(parsed.data);
    }
  };
  return channel;
}

export const terminalClient: TerminalClient = {
  async resolveFolder(owner, folderOverride = null) {
    return resolvedTerminalFolderSchema.parse(
      await invoke("terminal_resolve_folder", {
        owner,
        folderOverride,
      }),
    );
  },
  async spawn(owner, options, onEvent) {
    return terminalInfoSchema.parse(
      await invoke("terminal_spawn", {
        owner,
        folderOverride: options.folderOverride ?? null,
        cols: options.cols,
        rows: options.rows,
        onEvent: createEventChannel(onEvent),
      }),
    );
  },
  async attach(id, onEvent) {
    return terminalInfoSchema.parse(
      await invoke("terminal_attach", {
        id,
        onEvent: createEventChannel(onEvent),
      }),
    );
  },
  async write(id, data, base64 = false) {
    await invoke("terminal_write", {
      id,
      data,
      base64,
    });
  },
  async resize(id, cols, rows) {
    await invoke("terminal_resize", {
      id,
      cols,
      rows,
    });
  },
  async close(id) {
    return closedFlagSchema.parse(await invoke("terminal_close", { id }));
  },
  async restart(id, cols, rows, onEvent) {
    return terminalInfoSchema.parse(
      await invoke("terminal_restart", {
        id,
        cols,
        rows,
        onEvent: createEventChannel(onEvent),
      }),
    );
  },
  async list(owner = null) {
    const raw = await invoke("terminal_list", {
      owner,
    });
    if (raw === undefined) return [];
    return terminalInfoListSchema.parse(raw);
  },
  async setHidden(id, hidden) {
    return terminalInfoSchema.parse(
      await invoke("terminal_set_hidden", { id, hidden }),
    );
  },
  async runningForOwner(owner) {
    return terminalInfoListSchema.parse(
      await invoke("terminal_running_for_owner", { owner }),
    );
  },
  async closeOwner(owner) {
    return closedCountSchema.parse(
      await invoke("terminal_close_owner", { owner }),
    );
  },
  async runningInFolder(folder) {
    return terminalInfoListSchema.parse(
      await invoke("terminal_running_in_folder", { folder }),
    );
  },
  async closeInFolder(folder) {
    return closedCountSchema.parse(
      await invoke("terminal_close_in_folder", { folder }),
    );
  },
  async readOutput(id, options) {
    return terminalOutputPageSchema.parse(
      await invoke("terminal_read_output", {
        id,
        offset: options?.offset ?? null,
        limit: options?.limit ?? null,
      }),
    );
  },
  async settings() {
    return terminalSettingsSchema.parse(await invoke("terminal_settings"));
  },
  async setSettings(settings) {
    return terminalSettingsSchema.parse(
      await invoke("set_terminal_settings", { settings }),
    );
  },
};

export const TerminalClientContext =
  createContext<TerminalClient>(terminalClient);

export function useTerminalClient(): TerminalClient {
  return useContext(TerminalClientContext);
}
