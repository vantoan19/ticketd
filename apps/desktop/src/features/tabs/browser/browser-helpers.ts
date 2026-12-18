import type {
  BrowserPermissionKind,
  DownloadNoticeStatus,
} from "@/lib/api/browser";

export type BrowserDevicePermission = "camera" | "microphone" | "geolocation";

export type BrowserNotice =
  | {
      kind: "download";
      filename: string;
      path: string;
      status: DownloadNoticeStatus;
    }
  | {
      kind: "permission-denied";
      permission: BrowserDevicePermission;
      url: string;
    }
  | {
      kind: "popup-blocked";
      url: string;
    };

export function isDevicePermissionKind(
  kind: BrowserPermissionKind,
): kind is BrowserDevicePermission {
  return kind === "camera" || kind === "microphone" || kind === "geolocation";
}

/**
 * Converts a `permission-denied` backend event into a docked notice.
 * Notifications and other silent denials (`offerExternal: false`) return `null`
 * so they never surface a notice row.
 */
export function permissionEventToNotice(event: {
  permission: BrowserPermissionKind;
  offerExternal: boolean;
  url: string;
}): BrowserNotice | null {
  if (!event.offerExternal || !isDevicePermissionKind(event.permission)) {
    return null;
  }
  return {
    kind: "permission-denied",
    permission: event.permission,
    url: event.url,
  };
}

export function extractNoticeHost(rawUrl: string): string {
  try {
    return new URL(rawUrl).host || rawUrl;
  } catch {
    return rawUrl;
  }
}

export function formatAddressParts(rawUrl: string): {
  host: string;
  path: string;
} {
  try {
    const parsed = new URL(rawUrl);
    const host = parsed.host || rawUrl;
    const rawPath = `${parsed.pathname}${parsed.search}${parsed.hash}`;
    const path = rawPath === "/" ? "" : rawPath;
    return { host, path };
  } catch {
    return { host: rawUrl, path: "" };
  }
}
