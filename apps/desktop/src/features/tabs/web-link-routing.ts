import {
  Fragment,
  createContext,
  createElement,
  useCallback,
  useContext,
  useMemo,
  useState,
  type MouseEvent as ReactMouseEvent,
  type ReactNode,
} from "react";
import { lazyView } from "@/app/lazy-view";
import {
  browserSupportClient,
  useBrowserSupportClient,
  useBrowserSupported,
} from "@/lib/api/browser-support";
import {
  loadPreferences,
  setPreference,
  type BrowserOpenLinksPreference,
} from "@/lib/preferences";

const LazyWebLinkChoiceMenu = lazyView(() =>
  import("./WebLinkChoiceMenu").then((module) => module.WebLinkChoiceMenu),
);

export type WebLinkAction = "ignore" | "open-in-app" | "open-external" | "ask";

export const OpenMarkdownWebLink = createContext<
  ((href: string, event: ReactMouseEvent<HTMLAnchorElement>) => boolean) | null
>(null);

export interface WebLinkRoutingInput {
  url: string;
  metaOrCtrlKey: boolean;
  isAgentMessage: boolean;
  browserSupported: boolean;
  preference: BrowserOpenLinksPreference;
  /** True where "in ticketd" has somewhere to open the page. */
  canOpenInApp: boolean;
}

/** True for `http://` and `https://` URLs with a non-empty hostname. */
export function isHttpWebUrl(url: string): boolean {
  try {
    const parsed = new URL(url);
    return (
      (parsed.protocol === "http:" || parsed.protocol === "https:") &&
      parsed.hostname.length > 0
    );
  } catch {
    return false;
  }
}

/**
 * True for local dev-server URLs (`localhost`, `127.0.0.1`, `[::1]`, or
 * `*.localhost`) over `http:` or `https:`.
 */
export function isLocalhostUrl(url: string): boolean {
  try {
    const parsed = new URL(url);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return false;
    }
    const host = parsed.hostname.toLowerCase();
    return (
      host === "localhost" ||
      host === "127.0.0.1" ||
      host === "[::1]" ||
      host === "::1" ||
      (host.endsWith(".localhost") && host.length > ".localhost".length)
    );
  } catch {
    return false;
  }
}

/** Domain label for the link-choice header (`vite.dev`, `localhost:5174`). */
export function formatWebLinkHost(url: string): string {
  try {
    const parsed = new URL(url);
    return parsed.host.replace(/^www\./i, "") || url;
  } catch {
    return url;
  }
}

/**
 * Decides how clicking a web link should behave:
 * - Non-`http:`/`https:` (e.g. `ticketd://`) are untouched (`"ignore"`).
 * - Linux (`!browserSupported`), `⌘-click`/`Ctrl-click`, or places with
 *   nowhere to open the page in ticketd always open externally.
 * - Agent-shared `localhost` links open directly in ticketd on supported systems.
 * - Otherwise follows the per-computer Browser › Open links preference.
 */
export function resolveWebLinkAction(
  input: WebLinkRoutingInput,
): WebLinkAction {
  if (!isHttpWebUrl(input.url)) return "ignore";
  if (!input.browserSupported || input.metaOrCtrlKey || !input.canOpenInApp) {
    return "open-external";
  }
  if (input.isAgentMessage && isLocalhostUrl(input.url)) {
    return "open-in-app";
  }
  if (input.preference === "in-app") return "open-in-app";
  if (input.preference === "external") return "open-external";
  return "ask";
}

export interface OpenWebLinkOptions {
  /** Click event used to detect ⌘-click/Ctrl-click and anchor the choice popover. */
  event?: Pick<
    ReactMouseEvent<HTMLElement>,
    "metaKey" | "ctrlKey" | "currentTarget"
  >;
  /** Explicit anchor element when not passing a click event. */
  anchor?: HTMLElement | null;
  /** Explicit modifier flag when not passing a click event. */
  metaOrCtrlKey?: boolean;
  /** Overrides ambient `WebLinkAgentContext` for this link. */
  isAgentMessage?: boolean;
  /** Called if opening the destination fails. */
  onError?: (reason: unknown) => void;
}

export interface WebLinkNavigationValue {
  /** True when "in ticketd" can open the page: a tab in the current main object, or a scratch window. */
  canOpenInApp: boolean;
  /** True when embedded Browser tabs are supported on this platform. */
  browserSupported: boolean;
  /** True when ambient context marks links as coming from an agent message. */
  isAgentContext: boolean;
  /** Routes a web link click according to policy, preference, and platform. */
  openWebLink: (url: string, options?: OpenWebLinkOptions) => WebLinkAction;
  /** Opens a web link directly in ticketd: the current main object's Tabs panel, or a scratch window. */
  openInApp: (url: string, onError?: (reason: unknown) => void) => void;
  /** Opens a web link directly in the system default browser. */
  openExternal: (url: string, onError?: (reason: unknown) => void) => void;
}

function runSafely(
  action: () => void | Promise<void>,
  onError?: (reason: unknown) => void,
) {
  void Promise.resolve()
    .then(action)
    .catch((reason: unknown) => {
      onError?.(reason);
    });
}

function openExternalByDefault(
  url: string,
  onError?: (reason: unknown) => void,
) {
  runSafely(() => browserSupportClient.openExternalUrl(url), onError);
}

/**
 * Ambient marker set around agent-authored content (Chat responses, reasoning,
 * and agent web citation pills) so `localhost` links open directly in ticketd.
 */
export const WebLinkAgentContext = createContext<boolean>(false);

const DEFAULT_WEB_LINK_NAVIGATION: WebLinkNavigationValue = {
  canOpenInApp: false,
  browserSupported: false,
  isAgentContext: false,
  openWebLink(url, options) {
    if (!isHttpWebUrl(url)) return "ignore";
    openExternalByDefault(url, options?.onError);
    return "open-external";
  },
  openInApp(url, onError) {
    if (!isHttpWebUrl(url)) return;
    openExternalByDefault(url, onError);
  },
  openExternal(url, onError) {
    if (!isHttpWebUrl(url)) return;
    openExternalByDefault(url, onError);
  },
};

export const WebLinkNavigation = createContext<WebLinkNavigationValue>(
  DEFAULT_WEB_LINK_NAVIGATION,
);

export interface WebLinkNavigationProviderProps {
  /**
   * Opens a web URL in ticketd: as a Browser tab inside the current main
   * object's Tabs panel, or (the app-wide provider) in a scratch Browser
   * window. Pass `null` or `undefined` when the main object is inactive so the
   * provider stays mounted without resetting child state.
   */
  onOpenInApp?: ((url: string) => void | Promise<void>) | null | undefined;
  /** Optional override for opening external links (defaults to `browserClient.openExternalUrl`). */
  onOpenExternal?: (url: string) => void | Promise<void>;
  /** Optional platform override (defaults to `useBrowserSupported()`). */
  browserSupported?: boolean;
  /** Marks all descendant links as coming from an agent message. */
  isAgentContext?: boolean;
  children: ReactNode;
}

interface PendingChoice {
  url: string;
  anchor: HTMLElement | null;
  onError: ((reason: unknown) => void) | undefined;
}

/**
 * Provided by each main object (Chat, Ticket, Plan) around its content and
 * narrow record tabs so every web link follows the current main object, and
 * once app-wide so ordinary pages (the Documents library, Settings) follow the
 * same rules but open a scratch Browser window instead of a tab.
 */
export function WebLinkNavigationProvider({
  onOpenInApp,
  onOpenExternal,
  browserSupported: browserSupportedOverride,
  isAgentContext = false,
  children,
}: WebLinkNavigationProviderProps) {
  const canOpenInApp = Boolean(onOpenInApp);
  const client = useBrowserSupportClient();
  const detectedSupported = useBrowserSupported(
    client,
    canOpenInApp && browserSupportedOverride === undefined,
  );
  const browserSupported = canOpenInApp
    ? (browserSupportedOverride ?? detectedSupported)
    : false;
  const [pending, setPending] = useState<PendingChoice | null>(null);

  const openExternal = useCallback(
    (url: string, onError?: (reason: unknown) => void) => {
      if (!isHttpWebUrl(url)) return;
      if (onOpenExternal) {
        runSafely(() => onOpenExternal(url), onError);
      } else {
        runSafely(() => client.openExternalUrl(url), onError);
      }
    },
    [client, onOpenExternal],
  );

  const openInApp = useCallback(
    (url: string, onError?: (reason: unknown) => void) => {
      if (!isHttpWebUrl(url)) return;
      if (!browserSupported || !onOpenInApp) {
        openExternal(url, onError);
        return;
      }
      runSafely(() => onOpenInApp(url), onError);
    },
    [browserSupported, onOpenInApp, openExternal],
  );

  const openWebLink = useCallback(
    (url: string, options?: OpenWebLinkOptions): WebLinkAction => {
      const metaOrCtrlKey =
        options?.metaOrCtrlKey ??
        Boolean(options?.event?.metaKey || options?.event?.ctrlKey);
      const isAgentMessage = options?.isAgentMessage ?? isAgentContext;
      const action = resolveWebLinkAction({
        url,
        metaOrCtrlKey,
        isAgentMessage,
        browserSupported,
        preference: loadPreferences().browserOpenLinks,
        canOpenInApp,
      });

      if (action === "ignore") return action;
      if (action === "open-in-app") {
        setPending(null);
        openInApp(url, options?.onError);
        return action;
      }
      if (action === "open-external") {
        setPending(null);
        openExternal(url, options?.onError);
        return action;
      }

      const anchor = options?.anchor ?? options?.event?.currentTarget ?? null;
      if (!anchor) {
        openExternal(url, options?.onError);
        return "open-external";
      }
      setPending({ url, anchor, onError: options?.onError });
      return "ask";
    },
    [browserSupported, canOpenInApp, isAgentContext, openExternal, openInApp],
  );

  const handleChoose = useCallback(
    (destination: "in-app" | "external", remember: boolean) => {
      if (!pending) return;
      const chosen = pending;
      setPending(null);
      if (remember) {
        setPreference("browserOpenLinks", destination);
      }
      if (destination === "in-app") {
        openInApp(chosen.url, chosen.onError);
      } else {
        openExternal(chosen.url, chosen.onError);
      }
    },
    [openExternal, openInApp, pending],
  );

  const value = useMemo<WebLinkNavigationValue>(
    () => ({
      canOpenInApp,
      browserSupported,
      isAgentContext,
      openWebLink,
      openInApp,
      openExternal,
    }),
    [
      browserSupported,
      canOpenInApp,
      isAgentContext,
      openExternal,
      openInApp,
      openWebLink,
    ],
  );

  const menu =
    canOpenInApp && pending
      ? createElement(LazyWebLinkChoiceMenu, {
          open: true,
          url: pending.url,
          host: formatWebLinkHost(pending.url),
          anchor: pending.anchor,
          onOpenChange: (nextOpen: boolean) => {
            if (!nextOpen) setPending(null);
          },
          onChoose: handleChoose,
        })
      : null;

  return createElement(
    WebLinkNavigation.Provider,
    { value },
    createElement(Fragment, null, children, menu),
  );
}

/**
 * Reads the current main object's web link router (combining ambient
 * `WebLinkAgentContext` so links inside agent responses pass `isAgentMessage`).
 */
export function useWebLinkNavigation(): WebLinkNavigationValue {
  const nav = useContext(WebLinkNavigation);
  const ambientAgent = useContext(WebLinkAgentContext);
  const isAgentContext = nav.isAgentContext || ambientAgent;

  return useMemo<WebLinkNavigationValue>(() => {
    if (isAgentContext === nav.isAgentContext) return nav;
    return {
      ...nav,
      isAgentContext,
      openWebLink: (url, options) =>
        nav.openWebLink(url, {
          ...options,
          isAgentMessage: options?.isAgentMessage ?? isAgentContext,
        }),
    };
  }, [nav, isAgentContext]);
}
