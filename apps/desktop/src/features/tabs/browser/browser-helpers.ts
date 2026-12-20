import type {
  BrowserPermissionKind,
  BrowserSitePermission,
  DownloadNoticeStatus,
} from "@/lib/api/browser";

export type BrowserDevicePermission =
  "camera" | "microphone" | "geolocation" | "display-capture";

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
  return (
    kind === "camera" ||
    kind === "microphone" ||
    kind === "geolocation" ||
    kind === "display-capture"
  );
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

/** A site's question the person has not answered yet; one per tab. */
export type BrowserRequest =
  | {
      kind: "permission";
      requestId: string;
      origin: string;
      permissions: BrowserSitePermission[];
    }
  | {
      kind: "external-app";
      requestId: string;
      origin: string;
      scheme: string;
    };

/** The host of an origin such as `https://meet.google.com`. */
export function originHost(origin: string): string {
  try {
    return new URL(origin).host || origin;
  } catch {
    return origin;
  }
}

function joinWords(words: string[]): string {
  if (words.length <= 1) return words.join("");
  return `${words.slice(0, -1).join(", ")} and ${words[words.length - 1]}`;
}

/** What the site asks for, e.g. "use your camera and microphone". */
export function describePermissionRequest(
  permissions: BrowserSitePermission[],
): string {
  const uses: string[] = [];
  if (permissions.includes("camera")) uses.push("camera");
  if (permissions.includes("microphone")) uses.push("microphone");
  if (permissions.includes("location")) uses.push("location");
  const phrases: string[] = [];
  if (uses.length > 0) phrases.push(`use your ${joinWords(uses)}`);
  if (permissions.includes("clipboard-read")) {
    phrases.push("read your clipboard");
  }
  return phrases.join(" and ");
}
