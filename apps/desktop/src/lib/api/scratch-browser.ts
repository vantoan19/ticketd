import { createContext, useContext } from "react";
import { emitTo, listen } from "@tauri-apps/api/event";
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";

/** A scratch Browser window asking the main window where its page should go. */
export const SCRATCH_MOVE_EVENT = "ticketd://scratch-browser-move";

const scratchMoveSchema = lazySchema(() =>
  z.object({ url: z.string(), windowLabel: z.string() }),
);

export type ScratchMoveRequest = { url: string; windowLabel: string };

export interface ScratchBrowserClient {
  /** Opens a small standalone window showing one page, owned by no Chat, ticket or Plan. */
  open: (url: string) => Promise<void>;
  /** Closes a scratch window, discarding its page. */
  close: (windowLabel: string) => Promise<void>;
  /** From a scratch window: asks the main window to choose where the page goes. */
  requestMove: (request: ScratchMoveRequest) => Promise<void>;
  /** In the main window: hears scratch windows asking to move their page. */
  onMoveRequested: (
    handler: (request: ScratchMoveRequest) => void,
  ) => Promise<() => void>;
}

export const scratchBrowserClient: ScratchBrowserClient = {
  async open(url) {
    await invoke("browser_open_scratch_window", { url });
  },
  async close(windowLabel) {
    await invoke("browser_close_scratch_window", { windowLabel });
  },
  async requestMove(request) {
    await emitTo("main", SCRATCH_MOVE_EVENT, request);
  },
  async onMoveRequested(handler) {
    try {
      return await listen<unknown>(SCRATCH_MOVE_EVENT, (event) => {
        const parsed = scratchMoveSchema.safeParse(event.payload);
        if (parsed.success) handler(parsed.data);
      });
    } catch {
      return () => {};
    }
  },
};

export const ScratchBrowserClientContext =
  createContext<ScratchBrowserClient>(scratchBrowserClient);

export function useScratchBrowserClient(): ScratchBrowserClient {
  return useContext(ScratchBrowserClientContext);
}
