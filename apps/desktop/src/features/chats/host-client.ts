import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { z } from "zod";
import { chatFailureCodes } from "@/lib/api/bridge-failure";
import type { BridgeCommand } from "@/lib/api/bridge-commands";
import { chatOverviewSchema } from "@/features/chats/chat-overview";
import {
  ChatError,
  openRequestSchema,
  stoppingSchema,
} from "@/features/chats/client-core";
import type { ChatClient } from "@/features/chats/client";

/**
 * What the client needs from the desktop shell. Tests supply their own, so the
 * client's validation and feed handling run without a window.
 */
export type HostBridge = {
  invoke(
    command: BridgeCommand,
    args?: Record<string, unknown>,
  ): Promise<unknown>;
  /** Resolves to a function that stops listening. */
  listen(
    event: string,
    handler: (payload: unknown) => void,
  ): Promise<() => void>;
  /** A value to pass as a command argument; the backend sends messages to it. */
  channel(onMessage: (message: unknown) => void): unknown;
  pickFolder(): Promise<string | null>;
  saveFile(name: string): Promise<string | null>;
};

export function tauriBridge(): HostBridge {
  return {
    invoke,
    listen: (event, handler) =>
      listen<unknown>(event, (message) => handler(message.payload)),
    channel(onMessage) {
      const channel = new Channel<unknown>();
      channel.onmessage = onMessage;
      return channel;
    },
    async pickFolder() {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({ directory: true, multiple: false });
      return typeof picked === "string" ? picked : null;
    },
    async saveFile(name) {
      const { save } = await import("@tauri-apps/plugin-dialog");
      return save({ title: "Save Chat attachment", defaultPath: name });
    },
  };
}

const bootFailureSchema = z.object({
  code: z.union([
    z.enum(chatFailureCodes),
    z.string().transform(() => "unrecognized" as const),
  ]),
  message: z.string(),
  prepared_worktree: z.object({ id: z.uuid(), path: z.string() }).optional(),
});

const SYNC_SUBSCRIPTIONS = new Set<string>([
  "subscribe",
  "onHarnessSnapshot",
  "onHarnessReadiness",
  "onDroppedFiles",
]);

/**
 * The Chat screens' client over the desktop backend, which owns all execution.
 * Implements the 6 boot/overview methods directly and dynamically loads the
 * full schema-validated client on first call to any other method.
 */
export function createHostChatClient(
  bridge: HostBridge = tauriBridge(),
): ChatClient {
  async function call(command: BridgeCommand, args?: Record<string, unknown>) {
    try {
      return await bridge.invoke(command, args);
    } catch (reason) {
      const failure = bootFailureSchema.safeParse(reason);
      throw failure.success
        ? new ChatError(
            failure.data.code,
            failure.data.message,
            failure.data.prepared_worktree,
          )
        : new ChatError(
            "failed",
            reason instanceof Error ? reason.message : "The Chat host failed.",
          );
    }
  }
  const run = async (
    command: BridgeCommand,
    args?: Record<string, unknown>,
  ) => {
    await call(command, args);
  };
  function subscribeTo<T>(
    event: string,
    schema: z.ZodType<T>,
    listener: (value: T) => void,
  ) {
    let stopped = false;
    const stop = bridge.listen(event, (payload) => {
      const parsed = schema.safeParse(payload);
      if (!stopped && parsed.success) listener(parsed.data);
    });
    return () => {
      stopped = true;
      void stop.then(
        (unlisten) => unlisten(),
        () => {},
      );
    };
  }

  const boot: Pick<
    ChatClient,
    | "overview"
    | "subscribeOverview"
    | "onOpenRequested"
    | "onQuitRequested"
    | "answerQuit"
    | "setNotify"
  > = {
    overview: async () => chatOverviewSchema.parse(await call("chat_overview")),
    subscribeOverview: (listener) =>
      subscribeTo("chat-overview", chatOverviewSchema, listener),
    onOpenRequested: (listener) =>
      subscribeTo("chat-open-requested", openRequestSchema, listener),
    onQuitRequested: (listener) =>
      subscribeTo("chat-quit-requested", stoppingSchema, listener),
    answerQuit: (quit) => run("chat_answer_quit", { quit }),
    setNotify: (enabled) => run("chat_set_notify", { enabled }),
  };

  let resolvedFull: ChatClient | null = null;
  let loadingFull: Promise<ChatClient> | null = null;
  function loadFull(): Promise<ChatClient> {
    if (resolvedFull) return Promise.resolve(resolvedFull);
    if (!loadingFull) {
      loadingFull = import("./host-client-full")
        .then((module) => {
          resolvedFull = module.createFullHostChatClient(bridge);
          return resolvedFull;
        })
        .catch((error: unknown) => {
          loadingFull = null;
          throw error;
        });
    }
    return loadingFull;
  }

  return new Proxy(boot as ChatClient, {
    get(target, prop, receiver) {
      if (typeof prop !== "string" || prop === "then") {
        return Reflect.get(target, prop, receiver);
      }
      if (Object.prototype.hasOwnProperty.call(target, prop)) {
        return target[prop as keyof typeof boot];
      }
      if (resolvedFull) {
        return resolvedFull[prop as keyof ChatClient];
      }
      if (prop === "subscribe") {
        return (
          _id: string,
          cursor: number,
          listener: (change: { seq: number; kind: "resync" }) => void,
        ) => {
          // No full client has been loaded yet, so no openChat feed exists for this cursor.
          let current = true;
          queueMicrotask(() => {
            if (current) listener({ seq: cursor + 1, kind: "resync" });
          });
          return () => {
            current = false;
          };
        };
      }
      if (SYNC_SUBSCRIPTIONS.has(prop)) {
        return (...args: unknown[]) => {
          if (resolvedFull) {
            const fn = resolvedFull[prop as keyof ChatClient] as (
              ...callArgs: unknown[]
            ) => () => void;
            return fn(...args);
          }
          let cancelled = false;
          let unsubscribe: (() => void) | undefined;
          void loadFull().then(
            (client) => {
              if (cancelled) return;
              const fn = client[prop as keyof ChatClient];
              if (typeof fn === "function") {
                unsubscribe = (fn as (...callArgs: unknown[]) => () => void)(
                  ...args,
                );
              }
            },
            () => {},
          );
          return () => {
            cancelled = true;
            unsubscribe?.();
          };
        };
      }
      return async (...args: unknown[]) => {
        const client = await loadFull();
        const fn = client[prop as keyof ChatClient] as (
          ...callArgs: unknown[]
        ) => unknown;
        return fn(...args);
      };
    },
  });
}
