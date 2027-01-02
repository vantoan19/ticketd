import { createContext, useContext } from "react";
import { g, type Infer } from "@/lib/wire-guard";
import type { ChatFailureCode } from "@/lib/api/bridge-failure";
import type { ChatClient, PreparedWorktree } from "./client";

export type { ChatOverview } from "./chat-overview";

export const retentionSchema = g.enum(["active", "archived", "trashed"]);
export type Retention = Infer<typeof retentionSchema>;

/** A click on a Chat's system notification: open it under its own list. */
export const openRequestSchema = g.object({
  chat_id: g.string(),
  retention: retentionSchema,
});
export type OpenRequest = Infer<typeof openRequestSchema>;

export const stoppingSchema = g.object({
  chats: g.number().int().nonnegative(),
  runs: g.number().int().nonnegative(),
});

/**
 * What quitting would stop: Chats working or waiting, and
 * Automation runs that are going. A run's own Chat counts as its run.
 */
export interface Stopping {
  chats: number;
  runs: number;
}

export type Unsubscribe = () => void;

/**
 * A command the host couldn't complete. `stale` means the request, turn or runtime it
 * named is no longer current; the view shows the current state instead. `gone`
 * means the file it named is no longer there. `contact_lost` leaves the delivery
 * of an answer unknown. `unconfirmed`: a background task's Stop was asked for and did
 * not confirm.
 */
export class ChatError extends Error {
  constructor(
    readonly code: ChatFailureCode,
    message: string,
    readonly preparedWorktree?: PreparedWorktree,
    /** With `restart_scheduled`: ask with it, and send it as `cancel_restart`. */
    readonly restartAt?: string,
  ) {
    super(message);
  }
}

/**
 * Stands in until the host commands are wired.
 */
export const unavailableChatClient: ChatClient = new Proxy({} as ChatClient, {
  get: (_, method: string) => {
    if (
      method === "subscribeOverview" ||
      method === "onQuitRequested" ||
      method === "onOpenRequested" ||
      method === "onHarnessReadiness" ||
      method === "onHarnessSnapshot" ||
      method === "onDroppedFiles"
    )
      return () => () => {};
    return async () => {
      throw new ChatError("failed", "Chat is not available in this build.");
    };
  },
});

export const ChatClientContext = createContext<ChatClient>(
  unavailableChatClient,
);
export const useChatClient = () => useContext(ChatClientContext);
