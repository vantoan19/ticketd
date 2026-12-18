import { useEffect, useState } from "react";
import { invoke } from "@/lib/api/bridge-failure";
import { workspaceClient } from "@/lib/api/workspace";

export interface BrowserClient {
  isSupported: () => Promise<boolean>;
  clearBrowsingData: () => Promise<void>;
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

export const browserClient: BrowserClient = {
  async isSupported(): Promise<boolean> {
    try {
      const value = await invoke<unknown>("browser_is_supported");
      return typeof value === "boolean" ? value : isBrowserSupportedPlatform();
    } catch {
      return isBrowserSupportedPlatform();
    }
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
};

/**
 * Whether embedded Browser tabs and Settings › Preferences › Browser are
 * supported on this computer. Resolves against the native `browser_is_supported`
 * command (`true` on macOS and Windows, `false` on Linux).
 */
export function useBrowserSupported(
  client: Pick<BrowserClient, "isSupported"> = browserClient,
  enabled = true,
): boolean {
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
