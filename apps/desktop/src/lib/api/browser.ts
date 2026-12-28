import { createContext, useContext, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { ValidatedWire } from "@/lib/api/validated-wire";
import { workspaceClient } from "@/lib/api/workspace";
import type { BrowserBounds as WireBrowserBounds } from "@/lib/api/bindings/BrowserBounds";
import type { BrowserEvent as WireBrowserEvent } from "@/lib/api/bindings/BrowserEvent";
import type { BrowserPermissionKind as WireBrowserPermissionKind } from "@/lib/api/bindings/BrowserPermissionKind";
import type { BrowserSiteDecision as WireBrowserSiteDecision } from "@/lib/api/bindings/BrowserSiteDecision";
import type { BrowserSiteDecisionKind as WireBrowserSiteDecisionKind } from "@/lib/api/bindings/BrowserSiteDecisionKind";
import type { BrowserSitePermission as WireBrowserSitePermission } from "@/lib/api/bindings/BrowserSitePermission";
import type { BrowserScreenshotResult as WireBrowserScreenshotResult } from "@/lib/api/bindings/BrowserScreenshotResult";
import type { BrowserTabInfo as WireBrowserTabInfo } from "@/lib/api/bindings/BrowserTabInfo";
import type { DownloadNoticeStatus as WireDownloadNoticeStatus } from "@/lib/api/bindings/DownloadNoticeStatus";
import type { BrowserOwner as WireBrowserOwner } from "@/lib/api/bindings/BrowserOwner";

const browserOwnerSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({ kind: z.literal("chat"), id: z.string() }),
    z.object({ kind: z.literal("ticket"), id: z.string() }),
    z.object({ kind: z.literal("plan"), id: z.string() }),
    z.object({ kind: z.literal("board"), id: z.string() }),
    z.object({ kind: z.literal("scratch"), id: z.string() }),
  ]),
);

const browserBoundsSchema = lazySchema(() =>
  z.object({
    x: z.number(),
    y: z.number(),
    width: z.number(),
    height: z.number(),
  }),
);

const browserTabInfoSchema = lazySchema(() =>
  z.object({
    tabId: z.string(),
    webviewLabel: z.string(),
    owner: browserOwnerSchema,
    url: z.string(),
    title: z.string(),
    loading: z.boolean(),
    visible: z.boolean(),
    canGoBack: z.boolean(),
    canGoForward: z.boolean(),
  }),
);

const browserScreenshotResultSchema = lazySchema(() =>
  z.discriminatedUnion("status", [
    z.object({
      status: z.literal("captured"),
      dataUrl: z.string(),
      width: z.number().int().nonnegative(),
      height: z.number().int().nonnegative(),
    }),
    z.object({ status: z.literal("unsupported") }),
    z.object({ status: z.literal("unavailable"), message: z.string() }),
  ]),
);

const downloadNoticeStatusSchema = lazySchema(() =>
  z.enum(["in-progress", "completed", "failed"]),
);

const browserPermissionKindSchema = lazySchema(() =>
  z.enum([
    "camera",
    "microphone",
    "geolocation",
    "notifications",
    "clipboard-read",
    "display-capture",
    "midi",
    "sensors",
    "media-key-system-access",
    "local-fonts",
    "window-management",
    "pointer-lock",
    "automatic-downloads",
    "file-system-access",
    "autoplay",
    "other",
  ]),
);

const browserSitePermissionSchema = lazySchema(() =>
  z.enum(["camera", "microphone", "location", "clipboard-read"]),
);

const browserSiteDecisionKindSchema = lazySchema(() =>
  z.enum([
    "camera",
    "microphone",
    "location",
    "clipboard-read",
    "external-app",
  ]),
);

const browserSiteDecisionSchema = lazySchema(() =>
  z.object({
    origin: z.string(),
    kind: browserSiteDecisionKindSchema,
    scheme: z.string().nullable(),
    allowed: z.boolean(),
  }),
);

const browserSiteDecisionsSchema = lazySchema(() =>
  z.array(browserSiteDecisionSchema),
);

const browserEventSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({
      kind: z.literal("navigation-state"),
      tabId: z.string(),
      owner: browserOwnerSchema,
      url: z.string(),
      loading: z.boolean(),
      canGoBack: z.boolean(),
      canGoForward: z.boolean(),
    }),
    z.object({
      kind: z.literal("title-changed"),
      tabId: z.string(),
      owner: browserOwnerSchema,
      title: z.string(),
    }),
    z.object({
      kind: z.literal("load-failed"),
      tabId: z.string(),
      owner: browserOwnerSchema,
      url: z.string(),
      message: z.string(),
    }),
    z.object({
      kind: z.literal("popup-tab-requested"),
      sourceTabId: z.string(),
      owner: browserOwnerSchema,
      url: z.string(),
    }),
    z.object({
      kind: z.literal("popup-blocked"),
      tabId: z.string(),
      owner: browserOwnerSchema,
      url: z.string(),
    }),
    z.object({
      kind: z.literal("sign-in-window-opened"),
      windowLabel: z.string(),
      sourceTabId: z.string(),
      owner: browserOwnerSchema,
      url: z.string(),
    }),
    z.object({
      kind: z.literal("sign-in-window-closed"),
      windowLabel: z.string(),
      sourceTabId: z.string(),
      owner: browserOwnerSchema,
    }),
    z.object({
      kind: z.literal("download-notice"),
      tabId: z.string(),
      owner: browserOwnerSchema,
      filename: z.string(),
      path: z.string(),
      status: downloadNoticeStatusSchema,
    }),
    z.object({
      kind: z.literal("permission-denied"),
      tabId: z.string(),
      owner: browserOwnerSchema,
      permission: browserPermissionKindSchema,
      offerExternal: z.boolean(),
      url: z.string(),
    }),
    z.object({
      kind: z.literal("permission-requested"),
      tabId: z.string(),
      owner: browserOwnerSchema,
      requestId: z.string(),
      origin: z.string(),
      permissions: z.array(browserSitePermissionSchema),
    }),
    z.object({
      kind: z.literal("permission-request-ended"),
      tabId: z.string(),
      owner: browserOwnerSchema,
      requestId: z.string(),
    }),
    z.object({
      kind: z.literal("external-app-requested"),
      tabId: z.string(),
      owner: browserOwnerSchema,
      requestId: z.string(),
      origin: z.string(),
      scheme: z.string(),
      url: z.string(),
    }),
    z.object({
      kind: z.literal("external-app-request-ended"),
      tabId: z.string(),
      owner: browserOwnerSchema,
      requestId: z.string(),
    }),
    z.object({
      kind: z.literal("notices-cleared"),
      tabId: z.string(),
      owner: browserOwnerSchema,
    }),
    z.object({ kind: z.literal("browsing-data-cleared") }),
  ]),
);

const supportedSchema = lazySchema(() => z.boolean());
const closedTabsCountSchema = lazySchema(() => z.number().int().nonnegative());
const unsolicitedPopupUrlSchema = lazySchema(() => z.string().nullable());

/** A Chat, ticket or Plan, or one scratch Browser window (its label). */
export type BrowserOwner = ValidatedWire<
  typeof browserOwnerSchema,
  WireBrowserOwner
>;
/** A Chat, ticket or Plan: the owners Terminals and Browser tabs share. */
export type MainObjectOwner = Exclude<BrowserOwner, { kind: "scratch" }>;
export type BrowserBounds = ValidatedWire<
  typeof browserBoundsSchema,
  WireBrowserBounds
>;
export type BrowserTabInfo = ValidatedWire<
  typeof browserTabInfoSchema,
  WireBrowserTabInfo
>;
export type BrowserScreenshotResult = ValidatedWire<
  typeof browserScreenshotResultSchema,
  WireBrowserScreenshotResult
>;
export type DownloadNoticeStatus = ValidatedWire<
  typeof downloadNoticeStatusSchema,
  WireDownloadNoticeStatus
>;
export type BrowserPermissionKind = ValidatedWire<
  typeof browserPermissionKindSchema,
  WireBrowserPermissionKind
>;
export type BrowserSitePermission = ValidatedWire<
  typeof browserSitePermissionSchema,
  WireBrowserSitePermission
>;
export type BrowserSiteDecisionKind = ValidatedWire<
  typeof browserSiteDecisionKindSchema,
  WireBrowserSiteDecisionKind
>;
export type BrowserSiteDecision = ValidatedWire<
  typeof browserSiteDecisionSchema,
  WireBrowserSiteDecision
>;
/** What a person chose when a tab asked to open another app. */
export type BrowserExternalAppAction = "open" | "always" | "cancel";
export type BrowserEvent = ValidatedWire<
  typeof browserEventSchema,
  WireBrowserEvent
>;

export const BROWSER_EVENT = "ticketd://browser-event";

export type BrowserEventUnlisten = () => void;

export interface OpenBrowserTabParams {
  owner: BrowserOwner;
  tabId: string;
  url: string;
  bounds: BrowserBounds;
  visible: boolean;
}

export interface BrowserClient {
  isSupported: () => Promise<boolean>;
  openTab: (params: OpenBrowserTabParams) => Promise<BrowserTabInfo>;
  navigate: (tabId: string, url: string) => Promise<BrowserTabInfo>;
  goBack: (tabId: string) => Promise<void>;
  goForward: (tabId: string) => Promise<void>;
  reload: (tabId: string) => Promise<void>;
  stop: (tabId: string) => Promise<void>;
  setBounds: (tabId: string, bounds: BrowserBounds) => Promise<void>;
  setVisible: (tabId: string, visible: boolean) => Promise<void>;
  captureScreenshot: (tabId: string) => Promise<BrowserScreenshotResult>;
  closeTab: (tabId: string) => Promise<void>;
  closeOwnerTabs: (owner: MainObjectOwner) => Promise<number>;
  openUnsolicitedPopup: (tabId: string) => Promise<string | null>;
  clearBrowsingData: () => Promise<void>;
  openExternalUrl: (url: string) => Promise<void>;
  /** Answers a `permission-requested` event; the answer is remembered per site. */
  answerPermission: (requestId: string, allow: boolean) => Promise<void>;
  /** Answers an `external-app-requested` event. */
  answerExternalApp: (
    requestId: string,
    action: BrowserExternalAppAction,
  ) => Promise<void>;
  /** The remembered site answers: permissions and apps a site may open. */
  listSiteDecisions: () => Promise<BrowserSiteDecision[]>;
  removeSiteDecision: (
    origin: string,
    kind: BrowserSiteDecisionKind,
    scheme: string | null,
  ) => Promise<void>;
  listenEvents: (
    handler: (event: BrowserEvent) => void,
  ) => Promise<BrowserEventUnlisten>;
}

/**
 * Synchronous platform fallback used before the native `browser_is_supported`
 * answer arrives (or in non-Tauri browser previews). Returns `false` on Linux
 * so the Browser setting never flashes before hiding there.
 */
export function isBrowserSupportedPlatform(): boolean {
  const platform =
    typeof navigator === "undefined" ? "" : navigator.platform || "";
  return !/linux/i.test(platform);
}

/**
 * Returns whether the current desktop OS is Windows (for "Show in Explorer"
 * vs "Show in Finder" labels).
 */
export function isWindowsPlatform(): boolean {
  const platform =
    typeof navigator === "undefined" ? "" : navigator.platform || "";
  return /win/i.test(platform);
}

export const browserClient: BrowserClient = {
  async isSupported(): Promise<boolean> {
    try {
      const value = await invoke("browser_is_supported");
      const parsed = supportedSchema.safeParse(value);
      return parsed.success ? parsed.data : isBrowserSupportedPlatform();
    } catch {
      return isBrowserSupportedPlatform();
    }
  },
  async openTab(params: OpenBrowserTabParams): Promise<BrowserTabInfo> {
    return browserTabInfoSchema.parse(
      await invoke("browser_open_tab", {
        owner: params.owner,
        tabId: params.tabId,
        url: params.url,
        bounds: browserBoundsSchema.parse(params.bounds),
        visible: params.visible,
      }),
    );
  },
  async navigate(tabId: string, url: string): Promise<BrowserTabInfo> {
    return browserTabInfoSchema.parse(
      await invoke("browser_navigate", { tabId, url }),
    );
  },
  async goBack(tabId: string): Promise<void> {
    await invoke("browser_go_back", { tabId });
  },
  async goForward(tabId: string): Promise<void> {
    await invoke("browser_go_forward", { tabId });
  },
  async reload(tabId: string): Promise<void> {
    await invoke("browser_reload", { tabId });
  },
  async stop(tabId: string): Promise<void> {
    await invoke("browser_stop", { tabId });
  },
  async setBounds(tabId: string, bounds: BrowserBounds): Promise<void> {
    await invoke("browser_set_bounds", {
      tabId,
      bounds: browserBoundsSchema.parse(bounds),
    });
  },
  async setVisible(tabId: string, visible: boolean): Promise<void> {
    await invoke("browser_set_visible", { tabId, visible });
  },
  async captureScreenshot(tabId: string): Promise<BrowserScreenshotResult> {
    return browserScreenshotResultSchema.parse(
      await invoke("browser_capture_screenshot", {
        tabId,
      }),
    );
  },
  async closeTab(tabId: string): Promise<void> {
    await invoke("browser_close_tab", { tabId });
  },
  async closeOwnerTabs(owner: MainObjectOwner): Promise<number> {
    return closedTabsCountSchema.parse(
      await invoke("browser_close_owner_tabs", { owner }),
    );
  },
  async openUnsolicitedPopup(tabId: string): Promise<string | null> {
    return unsolicitedPopupUrlSchema.parse(
      await invoke("browser_open_unsolicited_popup", { tabId }),
    );
  },
  async clearBrowsingData(): Promise<void> {
    await invoke("browser_clear_browsing_data");
  },
  async openExternalUrl(url: string): Promise<void> {
    try {
      await invoke("browser_open_external_url", { url });
    } catch (reason) {
      if (url.startsWith("https://")) {
        await workspaceClient.openLink(url);
        return;
      }
      throw reason;
    }
  },
  async answerPermission(requestId: string, allow: boolean): Promise<void> {
    await invoke("browser_answer_permission", { requestId, allow });
  },
  async answerExternalApp(
    requestId: string,
    action: BrowserExternalAppAction,
  ): Promise<void> {
    await invoke("browser_answer_external_app", { requestId, action });
  },
  async listSiteDecisions(): Promise<BrowserSiteDecision[]> {
    return browserSiteDecisionsSchema.parse(
      await invoke("browser_site_decisions_list"),
    );
  },
  async removeSiteDecision(
    origin: string,
    kind: BrowserSiteDecisionKind,
    scheme: string | null,
  ): Promise<void> {
    await invoke("browser_site_decision_remove", { origin, kind, scheme });
  },
  async listenEvents(
    handler: (event: BrowserEvent) => void,
  ): Promise<BrowserEventUnlisten> {
    try {
      return await listen<unknown>(BROWSER_EVENT, (event) => {
        const parsed = browserEventSchema.safeParse(event.payload);
        if (parsed.success) {
          handler(parsed.data);
        }
      });
    } catch {
      return () => {};
    }
  },
};

export const BrowserClientContext = createContext<BrowserClient>(browserClient);

export function useBrowserClient(): BrowserClient {
  return useContext(BrowserClientContext);
}

/**
 * Whether embedded Browser tabs and Settings › Preferences › Browser are
 * supported on this computer. Resolves against the native `browser_is_supported`
 * command (`true` on macOS and Windows, `false` on Linux).
 */
export function useBrowserSupported(
  clientOverride?: Pick<BrowserClient, "isSupported">,
  enabled = true,
): boolean {
  const contextClient = useBrowserClient();
  const client = clientOverride ?? contextClient;
  const [supported, setSupported] = useState<boolean>(() =>
    isBrowserSupportedPlatform(),
  );
  useEffect(() => {
    if (!enabled) return;
    let live = true;
    void client.isSupported().then(
      (value) => {
        if (live) setSupported(value);
      },
      () => {
        if (live) setSupported(isBrowserSupportedPlatform());
      },
    );
    return () => {
      live = false;
    };
  }, [client, enabled]);
  return supported;
}
