import {
  createContext,
  createElement,
  Fragment,
  useCallback,
  useContext,
  useMemo,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { lazyView } from "@/app/lazy-view";
import { BridgeFailure, invoke } from "@/lib/api/bridge-failure";
import { describeFailure } from "@/lib/api/describe-failure";
import type { MainObjectOwner } from "@/lib/api/bindings/MainObjectOwner";
import type { TerminalInfo } from "@/lib/api/bindings/TerminalInfo";
import type { OwnerEndingAction } from "@/features/tabs/owner-ending-copy";
import {
  clearPersistedOwnerTabs,
  countPersistedBrowserTabs,
} from "@/features/tabs/owner-tabs";
import { notifyOwnerTerminalsChanged } from "@/features/tabs/terminal/use-owner-terminals";

const LazyOwnerEndingDialog = lazyView(() =>
  import("@/features/tabs/OwnerEndingDialog").then(
    (module) => module.OwnerEndingDialog,
  ),
);

export type { OwnerEndingAction } from "@/features/tabs/owner-ending-copy";
export {
  formatRunningTerminalNames,
  ownerEndingCalloutDescription,
  ownerEndingCalloutTitle,
  ownerEndingDialogTitle,
  ownerEndingPrimaryLabel,
  ownerKindNoun,
} from "@/features/tabs/owner-ending-copy";

export type OwnerEndingRequest = {
  owner: MainObjectOwner;
  /** Optional subtitle shown in the dialog (Chat title, Plan name, or ticket title). */
  name?: string | null | undefined;
  action: OwnerEndingAction;
  /** Optional override for open Browser tab count; defaults to persisted tabs storage. */
  browserTabCount?: number | undefined;
  returnFocus?: RefObject<HTMLElement | null> | undefined;
  resolveReturnFocus?: (() => HTMLElement | null) | undefined;
};

export type OwnerEndingSessionClient = {
  runningTerminalsForOwner: (owner: MainObjectOwner) => Promise<TerminalInfo[]>;
  closeOwnerTerminals: (owner: MainObjectOwner) => Promise<number>;
  closeOwnerBrowserTabs: (owner: MainObjectOwner) => Promise<number>;
  countBrowserTabsForOwner?: ((owner: MainObjectOwner) => number) | undefined;
  clearPersistedTabsForOwner?: ((owner: MainObjectOwner) => void) | undefined;
};

export type OwnerEndingGuard = {
  /**
   * Protects an owner-ending mutation (Chat archive/trash, Plan archive, Ticket
   * move to Trash).
   *
   * - If the owner has running terminals, shows `OwnerEndingDialog`.
   *   - Cancel resolves to `false` and leaves every session, tab, and record untouched.
   *   - Confirm closes the owner's terminals and Browser tabs, clears persisted
   *     device tabs so they never restore, runs `proceed()`, and resolves to `true`.
   * - If the owner has zero running terminals, silently closes any Browser tabs
   *   for the owner, clears persisted device tabs, runs `proceed()`, and resolves
   *   to `true` without showing a modal.
   */
  guard: (
    request: OwnerEndingRequest,
    proceed: () => Promise<void> | void,
  ) => Promise<boolean>;
  /** `true` while checking, prompting, or tearing down an owner's sessions. */
  pending: boolean;
  /** Dialog element to render beside the host component (`null` when delegated to `OwnerEndingProvider`). */
  dialog: ReactNode;
};

export type UseOwnerEndingGuardOptions = {
  client?: OwnerEndingSessionClient | undefined;
  storage?: Storage | undefined;
  /** Force local dialog state instead of delegating to an ancestor `OwnerEndingProvider`. */
  local?: boolean | undefined;
};

function isUnsupportedBrowserError(reason: unknown): boolean {
  if (reason instanceof BridgeFailure) return reason.kind === "unsupported";
  if (reason && typeof reason === "object" && "code" in reason) {
    return (reason as { code?: unknown }).code === "unsupported";
  }
  return false;
}

function isUnavailableRuntimeError(reason: unknown): boolean {
  if (reason instanceof BridgeFailure) {
    // Non-Tauri unit tests (e.g. ChatMenus.test.tsx) call unmocked @tauri-apps/api/core,
    // which throws a TypeError reading `window.__TAURI_INTERNALS__.invoke`.
    return (
      reason.kind === "failed" &&
      (reason.message.includes("__TAURI_INTERNALS__") ||
        reason.message.includes("reading 'invoke'") ||
        reason.message.includes("is not a function"))
    );
  }
  if (reason instanceof TypeError) {
    return (
      reason.message.includes("__TAURI_INTERNALS__") ||
      reason.message.includes("reading 'invoke'")
    );
  }
  return false;
}

/** Default bridge client for inspecting and closing an owner's terminals and Browser tabs. */
export const defaultOwnerEndingClient: OwnerEndingSessionClient = {
  async runningTerminalsForOwner(
    owner: MainObjectOwner,
  ): Promise<TerminalInfo[]> {
    try {
      const result = await invoke<TerminalInfo[]>(
        "terminal_running_for_owner",
        {
          owner,
        },
      );
      return Array.isArray(result) ? result : [];
    } catch (reason) {
      if (isUnavailableRuntimeError(reason)) return [];
      throw reason;
    }
  },
  async closeOwnerTerminals(owner: MainObjectOwner): Promise<number> {
    try {
      const closed = await invoke<number>("terminal_close_owner", { owner });
      return typeof closed === "number" ? closed : 0;
    } catch (reason) {
      if (isUnavailableRuntimeError(reason)) return 0;
      throw reason;
    }
  },
  async closeOwnerBrowserTabs(owner: MainObjectOwner): Promise<number> {
    try {
      const closed = await invoke<number>("browser_close_owner_tabs", {
        owner,
      });
      return typeof closed === "number" ? closed : 0;
    } catch (reason) {
      // On Linux embedded Browser is unsupported; treat cleanly as 0 tabs closed.
      if (
        isUnsupportedBrowserError(reason) ||
        isUnavailableRuntimeError(reason)
      ) {
        return 0;
      }
      throw reason;
    }
  },
};

async function closeBrowserTabsSafely(
  client: OwnerEndingSessionClient,
  owner: MainObjectOwner,
): Promise<number> {
  try {
    return await client.closeOwnerBrowserTabs(owner);
  } catch (reason) {
    if (
      isUnsupportedBrowserError(reason) ||
      isUnavailableRuntimeError(reason)
    ) {
      return 0;
    }
    throw reason;
  }
}

/**
 * Closes all terminals and Browser tabs owned by `owner` and clears persisted
 * device-local tabs so none can restore on relaunch.
 */
export async function endOwnerSessions(
  owner: MainObjectOwner,
  options: {
    client?: OwnerEndingSessionClient | undefined;
    storage?: Storage | undefined;
    closeTerminals?: boolean | undefined;
  } = {},
): Promise<{ closedTerminals: number; closedBrowserTabs: number }> {
  const client = options.client ?? defaultOwnerEndingClient;
  const closeTerminals = options.closeTerminals ?? true;
  const closedTerminals = closeTerminals
    ? await client.closeOwnerTerminals(owner)
    : 0;
  if (closedTerminals > 0) {
    notifyOwnerTerminalsChanged(owner);
  }
  const closedBrowserTabs = await closeBrowserTabsSafely(client, owner);
  if (client.clearPersistedTabsForOwner) {
    client.clearPersistedTabsForOwner(owner);
  } else {
    clearPersistedOwnerTabs(owner, options.storage);
  }
  return { closedTerminals, closedBrowserTabs };
}

type PendingPrompt = {
  owner: MainObjectOwner;
  name: string | null | undefined;
  action: OwnerEndingAction;
  resolveReturnFocus: (() => HTMLElement | null) | undefined;
  runningTerminals: TerminalInfo[];
  browserTabCount: number;
  proceed: () => Promise<void> | void;
  resolve: (confirmed: boolean) => void;
  reject: (reason: unknown) => void;
};

type OwnerEndingHostController = {
  guard: OwnerEndingGuard["guard"];
  pending: boolean;
};

const OwnerEndingContext = createContext<OwnerEndingHostController | null>(
  null,
);

type LocalGuardState = {
  checking: boolean;
  prompt: PendingPrompt | null;
  busy: boolean;
  error: string | null;
};

const IDLE_LOCAL_GUARD: LocalGuardState = {
  checking: false,
  prompt: null,
  busy: false,
  error: null,
};

function useLocalOwnerEndingGuard(
  client: OwnerEndingSessionClient,
  storage?: Storage,
): OwnerEndingGuard {
  const [state, setState] = useState<LocalGuardState>(IDLE_LOCAL_GUARD);
  const { checking, prompt, busy, error } = state;

  const resolveBrowserTabCount = useCallback(
    (request: OwnerEndingRequest): number => {
      if (typeof request.browserTabCount === "number") {
        return Math.max(0, Math.floor(request.browserTabCount));
      }
      if (client.countBrowserTabsForOwner) {
        return Math.max(
          0,
          Math.floor(client.countBrowserTabsForOwner(request.owner)),
        );
      }
      return countPersistedBrowserTabs(request.owner, storage);
    },
    [client, storage],
  );

  const guard = useCallback(
    async (
      request: OwnerEndingRequest,
      proceed: () => Promise<void> | void,
    ): Promise<boolean> => {
      setState((prev) => (prev.checking ? prev : { ...prev, checking: true }));
      let runningTerminals: TerminalInfo[] = [];
      try {
        runningTerminals = await client.runningTerminalsForOwner(request.owner);
      } catch (reason) {
        if (!isUnavailableRuntimeError(reason)) {
          runningTerminals = [];
        }
      } finally {
        setState((prev) =>
          prev.checking ? { ...prev, checking: false } : prev,
        );
      }

      if (runningTerminals.length === 0) {
        await endOwnerSessions(request.owner, {
          client,
          storage,
          closeTerminals: false,
        });
        await proceed();
        return true;
      }

      void LazyOwnerEndingDialog.preload({ speculative: true }).catch(() => {});
      const browserTabCount = resolveBrowserTabCount(request);
      const returnFocusRef = request.returnFocus;
      const resolveReturnFocus =
        request.resolveReturnFocus ??
        (returnFocusRef ? () => returnFocusRef.current : undefined);

      return new Promise<boolean>((resolve, reject) => {
        setState({
          checking: false,
          busy: false,
          error: null,
          prompt: {
            owner: request.owner,
            name: request.name,
            action: request.action,
            resolveReturnFocus,
            runningTerminals,
            browserTabCount,
            proceed,
            resolve,
            reject,
          },
        });
      });
    },
    [client, resolveBrowserTabCount, storage],
  );

  const handleCancel = useCallback(() => {
    if (!prompt || busy) return;
    const active = prompt;
    setState(IDLE_LOCAL_GUARD);
    active.resolve(false);
  }, [busy, prompt]);

  const handleConfirm = useCallback(() => {
    if (!prompt || busy) return;
    const active = prompt;
    setState((prev) => ({ ...prev, busy: true, error: null }));
    void (async () => {
      try {
        await endOwnerSessions(active.owner, {
          client,
          storage,
          closeTerminals: true,
        });
      } catch (reason) {
        const described = describeFailure(
          reason,
          "close running sessions before continuing",
        );
        setState((prev) => ({
          ...prev,
          busy: false,
          error: `${described.title}. ${described.sentence}`,
        }));
        return;
      }

      setState(IDLE_LOCAL_GUARD);
      try {
        await active.proceed();
        active.resolve(true);
      } catch (reason) {
        active.reject(reason);
      }
    })();
  }, [busy, client, prompt, storage]);

  const dialog = prompt
    ? createElement(LazyOwnerEndingDialog, {
        open: true,
        owner: prompt.owner,
        name: prompt.name,
        action: prompt.action,
        runningTerminals: prompt.runningTerminals,
        browserTabCount: prompt.browserTabCount,
        busy,
        error,
        resolveReturnFocus: prompt.resolveReturnFocus,
        onCancel: handleCancel,
        onConfirm: handleConfirm,
      })
    : null;

  return {
    guard,
    pending: checking || prompt !== null || busy,
    dialog,
  };
}

/**
 * Shared application-level host for `OwnerEndingDialog`.
 *
 * When mounted above Chat, Ticket, and Plan views (for example in `ChatProvider`),
 * any descendant calling `useOwnerEndingGuard()` automatically shares this one
 * dialog surface so triggers inside closing menus or headers never unmount their
 * confirmation dialog.
 */
export function OwnerEndingProvider({
  children,
  client = defaultOwnerEndingClient,
  storage,
}: {
  children: ReactNode;
  client?: OwnerEndingSessionClient | undefined;
  storage?: Storage | undefined;
}) {
  const local = useLocalOwnerEndingGuard(client, storage);
  const value = useMemo<OwnerEndingHostController>(
    () => ({ guard: local.guard, pending: local.pending }),
    [local.guard, local.pending],
  );
  return createElement(
    OwnerEndingContext,
    { value },
    createElement(Fragment, null, children, local.dialog),
  );
}

/**
 * Reusable guard for archiving a Chat or Plan, or moving a Ticket or Chat to Trash.
 *
 * Works standalone (render `{guard.dialog}` beside your component) or delegates
 * automatically to an ancestor `OwnerEndingProvider` when no custom `client`,
 * `storage`, or `local: true` option is passed.
 */
export function useOwnerEndingGuard(
  options: UseOwnerEndingGuardOptions = {},
): OwnerEndingGuard {
  const host = useContext(OwnerEndingContext);
  const useSharedHost =
    host !== null &&
    !options.local &&
    options.client === undefined &&
    options.storage === undefined;
  const local = useLocalOwnerEndingGuard(
    options.client ?? defaultOwnerEndingClient,
    options.storage,
  );
  if (useSharedHost) {
    return {
      guard: host.guard,
      pending: host.pending,
      dialog: null,
    };
  }
  return local;
}
