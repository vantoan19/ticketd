import { createContext, useContext, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@/lib/api/bridge-failure";
import { workspaceClient } from "@/lib/api/workspace";
import type { BrowserBounds } from "@/lib/api/bindings/BrowserBounds";
import type { BrowserEvent } from "@/lib/api/bindings/BrowserEvent";
import type { BrowserPermissionKind } from "@/lib/api/bindings/BrowserPermissionKind";
import type { BrowserScreenshotResult } from "@/lib/api/bindings/BrowserScreenshotResult";
import type { BrowserTabInfo } from "@/lib/api/bindings/BrowserTabInfo";
import type { DownloadNoticeStatus } from "@/lib/api/bindings/DownloadNoticeStatus";
import type { MainObjectOwner } from "@/lib/api/bindings/MainObjectOwner";

export type {
  BrowserBounds,
  BrowserEvent,
  BrowserPermissionKind,
  BrowserScreenshotResult,
  BrowserTabInfo,
  DownloadNoticeStatus,
  MainObjectOwner,
};

export const BROWSER_EVENT = "ticketd://browser-event";

export type BrowserEventUnlisten = () => void;

export interface OpenBrowserTabParams {
  owner: MainObjectOwner;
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
      const value = await invoke<unknown>("browser_is_supported");
      return typeof value === "boolean" ? value : isBrowserSupportedPlatform();
    } catch {
      return isBrowserSupportedPlatform();
    }
  },
  async openTab(params: OpenBrowserTabParams): Promise<BrowserTabInfo> {
    return invoke<BrowserTabInfo>("browser_open_tab", {
      owner: params.owner,
      tabId: params.tabId,
      url: params.url,
      bounds: params.bounds,
      visible: params.visible,
    });
  },
  async navigate(tabId: string, url: string): Promise<BrowserTabInfo> {
    return invoke<BrowserTabInfo>("browser_navigate", { tabId, url });
  },
  async goBack(tabId: string): Promise<void> {
    await invoke<void>("browser_go_back", { tabId });
  },
  async goForward(tabId: string): Promise<void> {
    await invoke<void>("browser_go_forward", { tabId });
  },
  async reload(tabId: string): Promise<void> {
    await invoke<void>("browser_reload", { tabId });
  },
  async stop(tabId: string): Promise<void> {
    await invoke<void>("browser_stop", { tabId });
  },
  async setBounds(tabId: string, bounds: BrowserBounds): Promise<void> {
    await invoke<void>("browser_set_bounds", { tabId, bounds });
  },
  async setVisible(tabId: string, visible: boolean): Promise<void> {
    await invoke<void>("browser_set_visible", { tabId, visible });
  },
  async captureScreenshot(tabId: string): Promise<BrowserScreenshotResult> {
    return invoke<BrowserScreenshotResult>("browser_capture_screenshot", {
      tabId,
    });
  },
  async closeTab(tabId: string): Promise<void> {
    await invoke<void>("browser_close_tab", { tabId });
  },
  async closeOwnerTabs(owner: MainObjectOwner): Promise<number> {
    return invoke<number>("browser_close_owner_tabs", { owner });
  },
  async openUnsolicitedPopup(tabId: string): Promise<string | null> {
    return invoke<string | null>("browser_open_unsolicited_popup", { tabId });
  },
  async clearBrowsingData(): Promise<void> {
    await invoke<void>("browser_clear_browsing_data");
  },
  async openExternalUrl(url: string): Promise<void> {
    try {
      await invoke<void>("browser_open_external_url", { url });
    } catch (reason) {
      if (url.startsWith("https://")) {
        await workspaceClient.openLink(url);
        return;
      }
      throw reason;
    }
  },
  async listenEvents(
    handler: (event: BrowserEvent) => void,
  ): Promise<BrowserEventUnlisten> {
    try {
      return await listen<BrowserEvent>(BROWSER_EVENT, (event) => {
        handler(event.payload);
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
