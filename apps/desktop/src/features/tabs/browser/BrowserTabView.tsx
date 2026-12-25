import { cn } from "cn";
import {
  ArrowLeft,
  ArrowRight,
  ArrowUpRight,
  Globe,
  RotateCw,
  TriangleAlert,
  X,
} from "@/lib/icons";
import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type FormEvent,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { IconButton } from "@/components/ui/icon-button";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  useBrowserClient,
  useBrowserSupported,
  type BrowserBounds,
  type BrowserClient,
  type BrowserEvent,
  type BrowserOwner,
} from "@/lib/api/browser";
import { useLatestRef } from "../use-latest-ref";
import { BrowserNoticeBar, BrowserRequestBar } from "./BrowserNoticeBar";
import {
  extractNoticeHost,
  formatAddressParts,
  permissionEventToNotice,
  type BrowserNotice,
  type BrowserRequest,
} from "./browser-helpers";
import {
  createBrowserOverlayCoordinator,
  type BrowserOverlayCoordinator,
  type BrowserOverlayPlaceholder,
} from "./overlay-coordinator";
import "./browser-tab.css";

export interface BrowserTabMetadataChange {
  url?: string;
  title?: string;
  loading?: boolean;
  canGoBack?: boolean;
  canGoForward?: boolean;
}

export interface BrowserTabViewProps {
  /** Stable identifier for this Browser tab in the native host. */
  tabId: string;
  /** Main object (Chat, Ticket, or Plan) or scratch window that owns this Browser tab. */
  owner: BrowserOwner;
  /** Initial web address to load when creating the native Browser view. */
  initialUrl: string;
  /** Whether this tab is currently the active visible tab inside TabsPanel. */
  active: boolean;
  /**
   * Override whether embedded Browser tabs are supported on this OS
   * (`true` on macOS/Windows, `false` on Linux). Defaults to `useBrowserSupported(client)`.
   */
  browserSupported?: boolean;
  /**
   * When `true`, unmounting closes the native webview via `browser_close_tab`.
   * Defaults to `false` (hides the native view on unmount so tab switching preserves page state).
   */
  closeOnUnmount?: boolean;
  /** Called when a user-initiated pop-up or one-time blocked pop-up opens in a new Browser tab. */
  onOpenNewTab?: (url: string) => void;
  /** Called when URL, title, loading, or navigation history changes. */
  onTabChange?: (change: BrowserTabMetadataChange) => void;
  /** Called when the user navigates via the address bar so a preview Browser tab is kept. */
  onKeepPreview?: () => void;
  /** Called when an isolated sign-in pop-up window opens or all sign-in windows for this tab close. */
  onSignInWindowChange?: (open: boolean) => void;
  /** Told when the page starts or stops waiting for an answer from the person. */
  onAsksChange?: ((asking: boolean) => void) | undefined;
  /** Extra toolbar action after “Open in your browser”; receives the current address. */
  toolbarAction?: (url: string) => ReactNode;
  /** Injectable Browser API client (defaults to `browserClient`). */
  client?: BrowserClient;
  /** Injectable file-reveal callback for downloaded files (defaults to `revealItemInDir`). */
  revealDownload?: (path: string) => void | Promise<void>;
  /** Override Windows platform detection for download reveal label in tests. */
  isWindows?: boolean;
  /** Injectable frame scheduler forwarded to the overlay coordinator for tests. */
  scheduleFrame?: (callback: () => void) => number;
  /** Injectable frame canceller forwarded to the overlay coordinator for tests. */
  cancelFrame?: (handle: number) => void;
}

interface LoadFailure {
  url: string;
  description: string;
  details: string;
}

const DEFAULT_LOAD_FAILURE_DESCRIPTION =
  "The page couldn’t be loaded. Check the address or server, then try again.";

const CONNECTION_REFUSED_RE =
  /ECONNREFUSED|NSURLErrorCannotConnectToHost|Could not connect|ERR_CONNECTION_REFUSED/i;

function describeLoadFailure(rawUrl: string, message: string): string {
  if (CONNECTION_REFUSED_RE.test(message)) {
    try {
      const parsed = new URL(rawUrl);
      const hostname = parsed.hostname.toLowerCase();
      const isLoopback =
        hostname === "localhost" ||
        hostname === "127.0.0.1" ||
        hostname === "[::1]" ||
        hostname === "::1";
      if (isLoopback && parsed.port) {
        return `Nothing is running on port ${parsed.port}. Start the dev server, then try again.`;
      }
    } catch {
      // Fall through to default description.
    }
  }
  return DEFAULT_LOAD_FAILURE_DESCRIPTION;
}

const POPUP_DEDUP_WINDOW_MS = 500;
/** After this long, a page that has not answered says how long you have waited. */
const SLOW_PAGE_SECONDS = 10;

/** Whole seconds the load numbered `load` has taken; 0 when nothing loads. */
function useLoadingSeconds(loading: boolean, load: number): number {
  const [seconds, setSeconds] = useState(0);
  useEffect(() => {
    if (!loading) return;
    const started = Date.now();
    const timer = window.setInterval(
      () => setSeconds(Math.floor((Date.now() - started) / 1000)),
      1000,
    );
    return () => {
      window.clearInterval(timer);
      setSeconds(0);
    };
  }, [loading, load]);
  return seconds;
}

function readViewportBounds(element: HTMLElement | null): BrowserBounds {
  if (!element) {
    return { x: 0, y: 0, width: 1, height: 1 };
  }
  const rect = element.getBoundingClientRect();
  return {
    x: Math.max(0, Math.round(rect.left)),
    y: Math.max(0, Math.round(rect.top)),
    width: Math.max(0, Math.round(rect.width)),
    height: Math.max(0, Math.round(rect.height)),
  };
}

function boundsEqual(a: BrowserBounds | null, b: BrowserBounds): boolean {
  return (
    a !== null &&
    a.x === b.x &&
    a.y === b.y &&
    a.width === b.width &&
    a.height === b.height
  );
}

function isConflictError(reason: unknown): boolean {
  if (typeof reason === "object" && reason !== null && "code" in reason) {
    return (reason as { code?: unknown }).code === "conflict";
  }
  if (reason instanceof Error) {
    return /already exists/i.test(reason.message);
  }
  return false;
}

/**
 * Isolated embedded Browser tab view (`.bt` toolbar, native viewport container with
 * overlay screenshot-swap protection, loading/error states, and docked `.bn` notices).
 * On Linux (`!browserSupported`), renders an external-open fallback card without
 * calling embedded Browser commands.
 */
export function BrowserTabView({
  tabId,
  owner,
  initialUrl,
  active,
  browserSupported,
  closeOnUnmount = false,
  onOpenNewTab,
  onTabChange,
  onKeepPreview,
  onSignInWindowChange,
  onAsksChange,
  toolbarAction,
  client: clientOverride,
  revealDownload,
  isWindows,
  scheduleFrame,
  cancelFrame,
}: BrowserTabViewProps) {
  const contextClient = useBrowserClient();
  const client = clientOverride ?? contextClient;
  const detectedSupported = useBrowserSupported(
    client,
    browserSupported === undefined,
  );
  const supported = browserSupported ?? detectedSupported;
  const hasInitialUrl = initialUrl.trim().length > 0;

  const hostRef = useRef<HTMLDivElement>(null);
  const viewportRef = useRef<HTMLDivElement>(null);
  const addressInputRef = useRef<HTMLInputElement>(null);
  const addressDisplayRef = useRef<HTMLButtonElement>(null);
  const restoreAddressFocus = useRef(false);
  const coordinatorRef = useRef<BrowserOverlayCoordinator | null>(null);
  const lastBoundsRef = useRef<BrowserBounds | null>(null);
  const pendingUnsolicitedRef = useRef<{ handledUrls: Set<string> } | null>(
    null,
  );
  const recentPopupRef = useRef<{ url: string; at: number } | null>(null);

  const [opened, setOpened] = useState(false);
  const [url, setUrl] = useState(initialUrl);
  const [draftUrl, setDraftUrl] = useState(initialUrl);
  const [editingUrl, setEditingUrl] = useState(!hasInitialUrl);
  const [loading, setLoading] = useState(hasInitialUrl);
  // Each new address, reload or history step starts the waiting count again.
  const [load, setLoad] = useState(0);
  /** The load whose page has begun to arrive: it draws itself from here on. */
  const [answered, setAnswered] = useState<number | null>(null);
  const waited = useLoadingSeconds(loading, load);
  const [canGoBack, setCanGoBack] = useState(false);
  const [canGoForward, setCanGoForward] = useState(false);
  const [loadError, setLoadError] = useState<LoadFailure | null>(null);
  const [detailsOpen, setDetailsOpen] = useState(false);
  const [notice, setNotice] = useState<BrowserNotice | null>(null);
  // Site requests wait in order; Rust holds each one until it is answered.
  const [requests, setRequestsState] = useState<BrowserRequest[]>([]);
  const requestsRef = useRef<BrowserRequest[]>([]);
  const setRequests = useCallback(
    (update: (current: BrowserRequest[]) => BrowserRequest[]) => {
      requestsRef.current = update(requestsRef.current);
      setRequestsState(requestsRef.current);
    },
    [],
  );
  const request = requests[0] ?? null;
  const asking = request !== null;
  useEffect(() => onAsksChange?.(asking), [asking, onAsksChange]);
  const loadDetailsId = useId();
  const [placeholder, setPlaceholder] =
    useState<BrowserOverlayPlaceholder | null>(null);
  const [signInWindowLabels, setSignInWindowLabels] = useState<string[]>([]);

  const activeRef = useLatestRef(active);
  const clientRef = useLatestRef(client);
  // Leaving the page must not leave a site waiting: deny what is still queued.
  useEffect(() => {
    const latestClient = clientRef;
    return () => {
      const pending = requestsRef.current;
      requestsRef.current = [];
      for (const item of pending) {
        const answer =
          item.kind === "permission"
            ? latestClient.current.answerPermission(item.requestId, false)
            : latestClient.current.answerExternalApp(item.requestId, "cancel");
        void answer.catch(() => {});
      }
    };
  }, [clientRef]);
  const initialUrlRef = useLatestRef(initialUrl);
  const openedRef = useLatestRef(opened);
  const loadErrorRef = useLatestRef(loadError);
  const loadRef = useLatestRef(load);
  // The native page covers HTML, so it steps aside for the waiting line, but only
  // until the site answers: a page still fetching its pictures stays in view.
  const waiting =
    loading &&
    loadError === null &&
    answered !== load &&
    waited >= SLOW_PAGE_SECONDS;
  const coveredRef = useLatestRef(waiting || loadError !== null);
  const editingUrlRef = useLatestRef(editingUrl);
  const onOpenNewTabRef = useLatestRef(onOpenNewTab);
  const onTabChangeRef = useLatestRef(onTabChange);
  const onKeepPreviewRef = useLatestRef(onKeepPreview);
  const onSignInWindowChangeRef = useLatestRef(onSignInWindowChange);

  const ownerKind = owner.kind;
  const ownerId = owner.id;

  const syncBounds = useCallback(() => {
    if (!supported || !openedRef.current) return;
    const next = readViewportBounds(viewportRef.current);
    if (boundsEqual(lastBoundsRef.current, next)) return;
    lastBoundsRef.current = next;
    void client.setBounds(tabId, next).catch(() => {});
  }, [supported, client, tabId, openedRef]);

  // Open the native child webview once per tabId when supported and an initial URL is present.
  // Subsequent navigations update parent `tab.url` without re-opening or hiding the live view.
  useEffect(() => {
    if (!supported) return;
    const startUrl = initialUrlRef.current;
    if (!startUrl.trim()) {
      return () => {
        const wasOpened = openedRef.current;
        openedRef.current = false;
        setOpened(false);
        if (!wasOpened) return;
        if (closeOnUnmount) {
          void client.closeTab(tabId).catch(() => {});
        } else {
          void client.setVisible(tabId, false).catch(() => {});
        }
      };
    }
    let cancelled = false;
    lastBoundsRef.current = null;

    const initialBounds = readViewportBounds(viewportRef.current);
    lastBoundsRef.current = initialBounds;
    const initialOwner: BrowserOwner = { kind: ownerKind, id: ownerId };
    const startVisible = activeRef.current && loadErrorRef.current === null;

    void client
      .openTab({
        owner: initialOwner,
        tabId,
        url: startUrl,
        bounds: initialBounds,
        visible: startVisible,
      })
      .then(
        (info) => {
          if (cancelled) return;
          openedRef.current = true;
          setOpened(true);
          setUrl(info.url);
          if (!editingUrlRef.current) setDraftUrl(info.url);
          setLoading(info.loading);
          setCanGoBack(info.canGoBack);
          setCanGoForward(info.canGoForward);
          setLoadError(null);
          setDetailsOpen(false);
          onTabChangeRef.current?.({
            url: info.url,
            ...(info.title ? { title: info.title } : {}),
            loading: info.loading,
            canGoBack: info.canGoBack,
            canGoForward: info.canGoForward,
          });
        },
        (reason: unknown) => {
          if (cancelled) return;
          if (isConflictError(reason)) {
            openedRef.current = true;
            setOpened(true);
            const bounds = readViewportBounds(viewportRef.current);
            lastBoundsRef.current = bounds;
            void client.setBounds(tabId, bounds).catch(() => {});
            return;
          }
          const described = describeFailure(reason, "open this page");
          setLoading(false);
          setDetailsOpen(false);
          setLoadError({
            url: startUrl,
            description: described.sentence,
            details: described.details,
          });
        },
      );

    return () => {
      cancelled = true;
      openedRef.current = false;
      setOpened(false);
      if (closeOnUnmount) {
        void client.closeTab(tabId).catch(() => {});
      } else {
        void client.setVisible(tabId, false).catch(() => {});
      }
    };
  }, [
    supported,
    client,
    tabId,
    ownerKind,
    ownerId,
    closeOnUnmount,
    activeRef,
    editingUrlRef,
    initialUrlRef,
    loadErrorRef,
    onTabChangeRef,
    openedRef,
  ]);

  // Sync native visibility for tab switching and failed-load overlay without
  // fighting the overlay screenshot-swap coordinator.
  useEffect(() => {
    if (!supported || !opened) return;
    const baseVisible = active && loadError === null && !waiting;
    if (!baseVisible) {
      void client.setVisible(tabId, false).catch(() => {});
      return;
    }
    if (!coordinatorRef.current?.isOverlapped()) {
      void client.setVisible(tabId, true).catch(() => {});
    }
  }, [supported, opened, active, loadError, waiting, tabId, client]);

  // Keep native bounds synchronized with viewport resize, scroll, and notice changes.
  useLayoutEffect(() => {
    if (!supported || !opened) return;
    syncBounds();
  }, [supported, opened, active, notice, request, loadError, syncBounds]);

  useEffect(() => {
    if (!supported || !opened) return;
    const viewport = viewportRef.current;
    const observer =
      viewport && typeof ResizeObserver !== "undefined"
        ? new ResizeObserver(() => syncBounds())
        : null;
    if (viewport && observer) {
      observer.observe(viewport);
    }
    window.addEventListener("resize", syncBounds);
    window.addEventListener("scroll", syncBounds, true);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", syncBounds);
      window.removeEventListener("scroll", syncBounds, true);
    };
  }, [supported, opened, syncBounds]);

  // Coordinate overlay screenshot-swaps whenever ticketd overlays intersect the live view.
  useEffect(() => {
    if (!supported || !opened) {
      return;
    }

    const coordinator = createBrowserOverlayCoordinator({
      getTargetRect: () => {
        if (!activeRef.current || coveredRef.current) return null;
        return viewportRef.current?.getBoundingClientRect() ?? null;
      },
      captureScreenshot: () => client.captureScreenshot(tabId),
      setVisible: (visible) => {
        if (!openedRef.current) return;
        if (visible && (!activeRef.current || coveredRef.current)) {
          return;
        }
        return client.setVisible(tabId, visible);
      },
      onPlaceholderChange: setPlaceholder,
      ignoreContainer: () => hostRef.current,
      ...(scheduleFrame ? { scheduleFrame } : {}),
      ...(cancelFrame ? { cancelFrame } : {}),
    });

    coordinatorRef.current = coordinator;
    return () => {
      coordinator.dispose();
      if (coordinatorRef.current === coordinator) {
        coordinatorRef.current = null;
      }
    };
  }, [
    supported,
    opened,
    client,
    tabId,
    scheduleFrame,
    cancelFrame,
    activeRef,
    coveredRef,
    openedRef,
  ]);

  // Re-evaluate overlay state when active, loadError or waiting flips.
  useEffect(() => {
    coordinatorRef.current?.checkNow();
  }, [active, loadError, waiting]);

  // Subscribe to backend browser events for this tab.
  useEffect(() => {
    if (!supported) return;
    let live = true;
    let unlisten: (() => void) | null = null;

    const dispatchPopupTab = (popupUrl: string) => {
      const recent = recentPopupRef.current;
      if (
        recent &&
        recent.url === popupUrl &&
        Date.now() - recent.at < POPUP_DEDUP_WINDOW_MS
      ) {
        recentPopupRef.current = null;
        return;
      }
      pendingUnsolicitedRef.current?.handledUrls.add(popupUrl);
      onOpenNewTabRef.current?.(popupUrl);
    };

    const handleEvent = (event: BrowserEvent) => {
      if (!live) return;
      switch (event.kind) {
        case "navigation-state": {
          if (event.tabId !== tabId) return;
          setUrl(event.url);
          setAnswered(loadRef.current);
          if (!editingUrlRef.current) {
            setDraftUrl(event.url);
          }
          setLoading(event.loading);
          setCanGoBack(event.canGoBack);
          setCanGoForward(event.canGoForward);
          if (event.loading) {
            setLoadError(null);
            setDetailsOpen(false);
          }
          onTabChangeRef.current?.({
            url: event.url,
            loading: event.loading,
            canGoBack: event.canGoBack,
            canGoForward: event.canGoForward,
          });
          return;
        }
        case "title-changed": {
          if (event.tabId !== tabId) return;
          onTabChangeRef.current?.({ title: event.title });
          return;
        }
        case "load-failed": {
          if (event.tabId !== tabId) return;
          setLoading(false);
          setDetailsOpen(false);
          setLoadError({
            url: event.url,
            description: describeLoadFailure(event.url, event.message),
            details: event.message,
          });
          onTabChangeRef.current?.({ loading: false });
          return;
        }
        case "popup-tab-requested": {
          if (event.sourceTabId !== tabId) return;
          dispatchPopupTab(event.url);
          return;
        }
        case "popup-blocked": {
          if (event.tabId !== tabId) return;
          setNotice({ kind: "popup-blocked", url: event.url });
          return;
        }
        case "download-notice": {
          if (event.tabId !== tabId) return;
          setNotice({
            kind: "download",
            filename: event.filename,
            path: event.path,
            status: event.status,
          });
          return;
        }
        case "permission-denied": {
          if (event.tabId !== tabId) return;
          const next = permissionEventToNotice(event);
          if (next) setNotice(next);
          return;
        }
        case "permission-requested": {
          if (event.tabId !== tabId) return;
          setRequests((current) => [
            ...current,
            {
              kind: "permission",
              requestId: event.requestId,
              origin: event.origin,
              permissions: event.permissions,
            },
          ]);
          return;
        }
        case "external-app-requested": {
          if (event.tabId !== tabId) return;
          // A newer link replaces the older one, which Rust has already ended.
          setRequests((current) => [
            ...current.filter((item) => item.kind !== "external-app"),
            {
              kind: "external-app",
              requestId: event.requestId,
              origin: event.origin,
              scheme: event.scheme,
            },
          ]);
          return;
        }
        case "permission-request-ended":
        case "external-app-request-ended": {
          if (event.tabId !== tabId) return;
          setRequests((current) =>
            current.filter((item) => item.requestId !== event.requestId),
          );
          return;
        }
        case "notices-cleared": {
          if (event.tabId !== tabId) return;
          setNotice(null);
          return;
        }
        case "sign-in-window-opened": {
          if (event.sourceTabId !== tabId) return;
          setSignInWindowLabels((prev) => {
            const next = prev.includes(event.windowLabel)
              ? prev
              : [...prev, event.windowLabel];
            if (prev.length === 0 && next.length > 0) {
              onSignInWindowChangeRef.current?.(true);
            }
            return next;
          });
          return;
        }
        case "sign-in-window-closed": {
          if (event.sourceTabId !== tabId) return;
          setSignInWindowLabels((prev) => {
            const next = prev.filter((label) => label !== event.windowLabel);
            if (prev.length > 0 && next.length === 0) {
              onSignInWindowChangeRef.current?.(false);
            }
            return next;
          });
          return;
        }
        case "browsing-data-cleared": {
          setNotice(null);
          return;
        }
      }
    };

    void client.listenEvents(handleEvent).then((fn) => {
      if (!live) {
        fn();
        return;
      }
      unlisten = fn;
    });

    return () => {
      live = false;
      unlisten?.();
    };
  }, [
    supported,
    client,
    loadRef,
    setRequests,
    tabId,
    editingUrlRef,
    onOpenNewTabRef,
    onSignInWindowChangeRef,
    onTabChangeRef,
  ]);

  // Select the address bar contents when entering edit mode.
  useEffect(() => {
    if (!editingUrl) return;
    const input = addressInputRef.current;
    if (input) {
      input.focus();
      input.select();
    }
  }, [editingUrl]);

  useLayoutEffect(() => {
    if (editingUrl || !restoreAddressFocus.current) return;
    addressDisplayRef.current?.focus();
    restoreAddressFocus.current = false;
  }, [editingUrl]);

  const navigateTo = useCallback(
    async (rawInput: string) => {
      const trimmed = rawInput.trim();
      if (!trimmed) {
        setDraftUrl(url);
        return;
      }
      setNotice(null);
      setLoadError(null);
      setDetailsOpen(false);
      setLoading(true);
      setLoad((count) => count + 1);
      try {
        let info;
        if (!openedRef.current) {
          const bounds = readViewportBounds(viewportRef.current);
          lastBoundsRef.current = bounds;
          info = await client.openTab({
            owner: { kind: ownerKind, id: ownerId },
            tabId,
            url: trimmed,
            bounds,
            visible: activeRef.current,
          });
          openedRef.current = true;
          setOpened(true);
        } else {
          info = await client.navigate(tabId, trimmed);
        }
        setUrl(info.url);
        setDraftUrl(info.url);
        setLoading(info.loading);
        setCanGoBack(info.canGoBack);
        setCanGoForward(info.canGoForward);
        onTabChangeRef.current?.({
          url: info.url,
          ...(info.title ? { title: info.title } : {}),
          loading: info.loading,
          canGoBack: info.canGoBack,
          canGoForward: info.canGoForward,
        });
      } catch (reason: unknown) {
        const described = describeFailure(reason, "open this address");
        setLoading(false);
        setDetailsOpen(false);
        setLoadError({
          url: trimmed,
          description: described.sentence,
          details: described.details,
        });
      }
    },
    [
      client,
      ownerId,
      ownerKind,
      tabId,
      url,
      activeRef,
      onTabChangeRef,
      openedRef,
    ],
  );

  const handleAddressSubmit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const target = draftUrl;
    restoreAddressFocus.current = true;
    setEditingUrl(false);
    if (target.trim()) {
      onKeepPreviewRef.current?.();
    }
    void navigateTo(target);
  };

  const handleAddressKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      setDraftUrl(url);
      restoreAddressFocus.current = true;
      setEditingUrl(false);
    }
  };

  const handleReloadOrStop = () => {
    if (loading) {
      setLoading(false);
      void client.stop(tabId).catch(() => {});
      return;
    }
    if (loadError) {
      void navigateTo(loadError.url);
      return;
    }
    setNotice(null);
    setLoading(true);
    setLoad((count) => count + 1);
    void client.reload(tabId).catch((reason: unknown) => {
      const described = describeFailure(reason, "reload this page");
      setLoading(false);
      setDetailsOpen(false);
      setLoadError({
        url,
        description: described.sentence,
        details: described.details,
      });
    });
  };

  const handleOpenExternal = useCallback(
    (targetUrl: string) => {
      void client.openExternalUrl(targetUrl).catch(() => {});
    },
    [client],
  );

  const handleOpenBlockedPopup = useCallback(async () => {
    setNotice(null);
    const tracker = { handledUrls: new Set<string>() };
    pendingUnsolicitedRef.current = tracker;
    try {
      const popupUrl = await client.openUnsolicitedPopup(tabId);
      if (pendingUnsolicitedRef.current === tracker) {
        pendingUnsolicitedRef.current = null;
      }
      if (popupUrl && !tracker.handledUrls.has(popupUrl)) {
        recentPopupRef.current = { url: popupUrl, at: Date.now() };
        onOpenNewTabRef.current?.(popupUrl);
      }
    } catch {
      if (pendingUnsolicitedRef.current === tracker) {
        pendingUnsolicitedRef.current = null;
      }
      // Blocked pop-up already consumed or tab closed.
    }
  }, [client, tabId, onOpenNewTabRef]);

  if (!supported) {
    const hasFallbackUrl = Boolean(url.trim());
    return (
      <div
        ref={hostRef}
        className="browser-tab"
        data-slot="browser-tab"
        data-browser-fallback=""
      >
        <div className="browser-fallback">
          <EmptyState
            icon={<Globe aria-hidden="true" />}
            title="Browser tabs aren’t available on Linux yet"
            description="Web links open in your default browser on Linux."
            {...(hasFallbackUrl
              ? {
                  action: (
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={() => handleOpenExternal(url)}
                    >
                      <ArrowUpRight aria-hidden="true" />
                      Open in your browser
                    </Button>
                  ),
                  footnote: <span className="browser-fallback-url">{url}</span>,
                }
              : {})}
          />
        </div>
      </div>
    );
  }

  const { host, path } = formatAddressParts(url);
  const failedHost = loadError ? extractNoticeHost(loadError.url) : "";
  const activePlaceholder =
    supported && opened && loadError === null ? placeholder : null;

  return (
    <div
      ref={hostRef}
      className="browser-tab"
      data-slot="browser-tab"
      data-tab-id={tabId}
      data-loading={loading ? "" : undefined}
      data-signin-open={signInWindowLabels.length > 0 ? "" : undefined}
    >
      <div
        className="bt"
        role="toolbar"
        aria-label="Browser navigation"
        data-density="nav"
      >
        <IconButton
          type="button"
          label="Back"
          size="icon-compact"
          disabled={!canGoBack}
          onClick={() => {
            setNotice(null);
            setLoad((count) => count + 1);
            void client.goBack(tabId).catch(() => {});
          }}
        >
          <ArrowLeft aria-hidden="true" />
        </IconButton>
        <IconButton
          type="button"
          label="Forward"
          size="icon-compact"
          disabled={!canGoForward}
          onClick={() => {
            setNotice(null);
            setLoad((count) => count + 1);
            void client.goForward(tabId).catch(() => {});
          }}
        >
          <ArrowRight aria-hidden="true" />
        </IconButton>
        <IconButton
          type="button"
          label={loading ? "Stop" : "Reload"}
          size="icon-compact"
          disabled={!url && !loading && !loadError}
          onClick={handleReloadOrStop}
        >
          {loading ? <X aria-hidden="true" /> : <RotateCw aria-hidden="true" />}
        </IconButton>

        <form className="browser-url" onSubmit={handleAddressSubmit}>
          {editingUrl ? (
            <input
              ref={addressInputRef}
              type="text"
              className="browser-url-input"
              aria-label="Address"
              placeholder="Enter a web address…"
              value={draftUrl}
              spellCheck={false}
              autoComplete="off"
              autoCorrect="off"
              autoCapitalize="off"
              onChange={(event) => setDraftUrl(event.target.value)}
              onKeyDown={handleAddressKeyDown}
              onBlur={() => {
                setDraftUrl(url);
                if (url.trim()) {
                  setEditingUrl(false);
                }
              }}
            />
          ) : (
            <button
              ref={addressDisplayRef}
              type="button"
              className="browser-url-display"
              aria-label="Address"
              onClick={() => {
                setDraftUrl(url);
                setEditingUrl(true);
              }}
              onFocus={() => {
                if (restoreAddressFocus.current) return;
                setDraftUrl(url);
                setEditingUrl(true);
              }}
            >
              {host ? (
                <>
                  <b className="browser-url-host">{host}</b>
                  {path && <span className="browser-url-path">{path}</span>}
                </>
              ) : (
                <span className="browser-url-placeholder">
                  Enter a web address…
                </span>
              )}
            </button>
          )}
        </form>

        <IconButton
          type="button"
          label="Open in your browser"
          size="icon-compact"
          disabled={!url}
          onClick={() => handleOpenExternal(url)}
        >
          <ArrowUpRight aria-hidden="true" />
        </IconButton>
        {toolbarAction?.(url)}
      </div>

      <div
        ref={viewportRef}
        className={cn("browser-page", loadError !== null && "blank")}
        data-slot="browser-viewport"
      >
        {/* Said once: the counting time stays outside the live region. */}
        <span className="sr-only" aria-live="polite" aria-atomic="true">
          {waiting ? `Waiting for ${extractNoticeHost(url)}` : ""}
        </span>
        {loadError ? (
          <EmptyState
            role="alert"
            icon={<TriangleAlert aria-hidden="true" />}
            title={`Couldn’t open ${failedHost}`}
            description={loadError.description}
            action={
              <>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => {
                    void navigateTo(loadError.url);
                  }}
                >
                  <RotateCw aria-hidden="true" />
                  Try again
                </Button>
                {loadError.details && (
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    aria-expanded={detailsOpen}
                    aria-controls={loadDetailsId}
                    onClick={() => setDetailsOpen((open) => !open)}
                  >
                    Details
                  </Button>
                )}
              </>
            }
            {...(detailsOpen && loadError.details
              ? {
                  footnote: (
                    <span id={loadDetailsId} className="browser-load-details">
                      {loadError.details}
                    </span>
                  ),
                }
              : {})}
          />
        ) : waiting ? (
          <p className="browser-wait">
            Waiting for {extractNoticeHost(url)} ·{" "}
            <span className="browser-wait-time">{waited}s</span>
          </p>
        ) : (
          activePlaceholder && (
            <div
              className="browser-placeholder"
              data-slot="browser-placeholder"
              aria-hidden="true"
            >
              {activePlaceholder.dataUrl && (
                <img
                  src={activePlaceholder.dataUrl}
                  alt=""
                  className="browser-placeholder-img"
                  draggable={false}
                />
              )}
            </div>
          )
        )}
      </div>

      <BrowserRequestBar
        request={request}
        onAllow={(requestId, allow) => {
          setRequests((current) =>
            current.filter((item) => item.requestId !== requestId),
          );
          void client.answerPermission(requestId, allow).catch(() => {});
        }}
        onExternalApp={(requestId, action) => {
          setRequests((current) =>
            current.filter((item) => item.requestId !== requestId),
          );
          void client.answerExternalApp(requestId, action).catch(() => {});
        }}
      />
      <BrowserNoticeBar
        notice={request ? null : notice}
        onDismiss={() => setNotice(null)}
        onOpenExternal={handleOpenExternal}
        onOpenBlockedPopup={handleOpenBlockedPopup}
        {...(revealDownload ? { revealDownload } : {})}
        {...(isWindows !== undefined ? { isWindows } : {})}
      />
    </div>
  );
}
