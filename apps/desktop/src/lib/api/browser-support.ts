import { createContext, useContext, useEffect, useState } from "react";
import { invoke } from "@/lib/api/bridge-failure";
import { workspaceClient } from "@/lib/api/workspace";
import type { BrowserClient } from "@/lib/api/browser";

export interface BrowserSupportClient {
  isSupported: () => Promise<boolean>;
  openExternalUrl: (url: string) => Promise<void>;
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

export const browserSupportClient: BrowserSupportClient = {
  async isSupported(): Promise<boolean> {
    try {
      const value = await invoke("browser_is_supported");
      return typeof value === "boolean" ? value : isBrowserSupportedPlatform();
    } catch {
      return isBrowserSupportedPlatform();
    }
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
};

/**
 * Shared client override context used by both `useBrowserClient` (in `browser.ts`)
 * and lightweight callers (`WebLinkNavigationProvider`, `useBrowserSupported`)
 * without importing the full browser tab schemas at runtime.
 */
export const BrowserClientContext = createContext<BrowserClient | null>(null);

export function useBrowserSupportClient(): BrowserSupportClient {
  return useContext(BrowserClientContext) ?? browserSupportClient;
}

/**
 * Whether embedded Browser tabs and Settings › Preferences › Browser are
 * supported on this computer. Resolves against the native `browser_is_supported`
 * command (`true` on macOS and Windows, `false` on Linux).
 */
export function useBrowserSupported(
  clientOverride?: Pick<BrowserSupportClient, "isSupported">,
  enabled = true,
): boolean {
  const contextClient = useBrowserSupportClient();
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
