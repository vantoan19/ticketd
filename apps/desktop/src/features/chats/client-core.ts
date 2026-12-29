import { createContext, useContext } from "react";
import { z } from "zod";
import type { ChatFailureCode } from "@/lib/api/bridge-failure";
import type { ChatClient, PreparedWorktree } from "./client";

export type { ChatOverview } from "./chat-overview";

export const retentionSchema = z.enum(["active", "archived", "trashed"]);
export type Retention = z.infer<typeof retentionSchema>;

/** A click on a Chat's system notification: open it under its own list. */
export const openRequestSchema = z.object({
  chat_id: z.string(),
  retention: retentionSchema,
});
export type OpenRequest = z.infer<typeof openRequestSchema>;

export const stoppingSchema = z.object({
  chats: z.number().int().nonnegative(),
  runs: z.number().int().nonnegative(),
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
      method === "onHarnessSnapshot"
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
