import { cn } from "cn";
import {
  AppWindow,
  CameraOff,
  Download,
  ExternalLink,
  MapPinOff,
  MicOff,
  ScreenShareOff,
  ShieldQuestion,
  X,
} from "@/features/tabs/icons";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { Tooltip } from "@/components/ui/tooltip";
import {
  isWindowsPlatform,
  type BrowserExternalAppAction,
} from "@/lib/api/browser";
import {
  describePermissionRequest,
  extractNoticeHost,
  originHost,
  type BrowserDevicePermission,
  type BrowserNotice,
  type BrowserRequest,
} from "./browser-helpers";

export type { BrowserDevicePermission, BrowserNotice };

const PERMISSION_COPY: Record<
  BrowserDevicePermission,
  { label: string; Icon: typeof CameraOff }
> = {
  camera: { label: "Camera blocked in ticketd", Icon: CameraOff },
  microphone: { label: "Microphone blocked in ticketd", Icon: MicOff },
  geolocation: { label: "Location blocked in ticketd", Icon: MapPinOff },
  "display-capture": {
    label: "Screen sharing isn’t available in ticketd",
    Icon: ScreenShareOff,
  },
};

export interface BrowserRequestBarProps {
  request: BrowserRequest | null;
  onAllow: (requestId: string, allow: boolean) => void;
  onExternalApp: (requestId: string, action: BrowserExternalAppAction) => void;
}

/**
 * A site's question, docked like a notice: camera, microphone, location or
 * clipboard access, or opening a link in another app. The app remembers the
 * answer, so there is nothing to tick.
 */
export function BrowserRequestBar({
  request,
  onAllow,
  onExternalApp,
}: BrowserRequestBarProps) {
  if (!request) return null;
  const host = originHost(request.origin);

  if (request.kind === "permission") {
    const what = describePermissionRequest(request.permissions);
    return (
      <div
        className="bn bn-request"
        data-slot="browser-notice"
        data-notice-kind="permission-request"
        role="group"
        aria-label="Site permission request"
      >
        <span className="bn-icon" aria-hidden="true">
          <ShieldQuestion size={16} />
        </span>
        <Tooltip content={`${host} wants to ${what}`} overflowOnly>
          <span className="bn-text">
            <span className="font-medium">{host}</span> wants to {what}
          </span>
        </Tooltip>
        <Button
          type="button"
          variant="outline"
          size="compact"
          onClick={() => onAllow(request.requestId, false)}
        >
          Don’t allow
        </Button>
        <Button
          type="button"
          size="compact"
          onClick={() => onAllow(request.requestId, true)}
        >
          Allow
        </Button>
      </div>
    );
  }

  const label = `${host} wants to open a ${request.scheme}: link in another app`;
  return (
    <div
      className="bn bn-request bn-external-request"
      data-slot="browser-notice"
      data-notice-kind="external-app-request"
      role="group"
      aria-label="Open in another app request"
    >
      <span className="bn-icon" aria-hidden="true">
        <ExternalLink size={16} />
      </span>
      <Tooltip content={label} overflowOnly>
        <span className="bn-text">
          <span className="font-medium">{host}</span> wants to open a{" "}
          <span className="font-medium">{request.scheme}:</span> link in another
          app
        </span>
      </Tooltip>
      <div className="bn-request-actions">
        <Button
          type="button"
          variant="outline"
          size="compact"
          onClick={() => onExternalApp(request.requestId, "cancel")}
        >
          Cancel
        </Button>
        <Button
          type="button"
          variant="outline"
          size="compact"
          onClick={() => onExternalApp(request.requestId, "always")}
        >
          Always for this site
        </Button>
        <Button
          type="button"
          size="compact"
          onClick={() => onExternalApp(request.requestId, "open")}
        >
          Open
        </Button>
      </div>
    </div>
  );
}

export interface BrowserNoticeBarProps {
  notice: BrowserNotice | null;
  onDismiss: () => void;
  onOpenExternal: (url: string) => void | Promise<void>;
  onOpenBlockedPopup: () => void | Promise<void>;
  /** Injectable file-reveal handler; defaults to `@tauri-apps/plugin-opener` `revealItemInDir`. */
  revealDownload?: (path: string) => void | Promise<void>;
  /** Override platform label detection (`"Show in Explorer"` vs `"Show in Finder"`). */
  isWindows?: boolean;
}

/**
 * Single-row docked notice bar rendered below the Browser viewport (`.bn`).
 * Shows at most one active notice at a time and never floats over web content.
 */
export function BrowserNoticeBar({
  notice,
  onDismiss,
  onOpenExternal,
  onOpenBlockedPopup,
  revealDownload = revealItemInDir,
  isWindows = isWindowsPlatform(),
}: BrowserNoticeBarProps) {
  if (!notice) return null;

  if (notice.kind === "download") {
    const isError = notice.status === "failed";
    const message =
      notice.status === "completed"
        ? `Downloaded ${notice.filename}`
        : notice.status === "in-progress"
          ? `Downloading ${notice.filename}…`
          : `Couldn’t download ${notice.filename}`;
    const revealLabel = isWindows ? "Show in Explorer" : "Show in Finder";

    return (
      <div
        className={cn("bn", isError && "err")}
        data-slot="browser-notice"
        data-notice-kind="download"
        role={isError ? "alert" : "status"}
        aria-live="polite"
      >
        <span className="bn-icon" aria-hidden="true">
          <Download size={16} />
        </span>
        <Tooltip content={message} overflowOnly>
          <span className="bn-text">{message}</span>
        </Tooltip>
        {notice.status === "completed" && notice.path && (
          <Button
            type="button"
            variant="outline"
            size="compact"
            onClick={() => {
              void Promise.resolve(revealDownload(notice.path)).catch(() => {});
            }}
          >
            {revealLabel}
          </Button>
        )}
        <IconButton
          type="button"
          label="Dismiss notice"
          size="icon-compact"
          tooltipSide="top"
          onClick={onDismiss}
        >
          <X aria-hidden="true" />
        </IconButton>
      </div>
    );
  }

  if (notice.kind === "permission-denied") {
    const { label, Icon } = PERMISSION_COPY[notice.permission];
    return (
      <div
        className="bn"
        data-slot="browser-notice"
        data-notice-kind="permission-denied"
        role="status"
        aria-live="polite"
      >
        <span className="bn-icon" aria-hidden="true">
          <Icon size={16} />
        </span>
        <Tooltip content={label} overflowOnly>
          <span className="bn-text">{label}</span>
        </Tooltip>
        <Button
          type="button"
          variant="outline"
          size="compact"
          onClick={() => {
            void Promise.resolve(onOpenExternal(notice.url)).catch(() => {});
          }}
        >
          Open in your browser
        </Button>
        <IconButton
          type="button"
          label="Dismiss notice"
          size="icon-compact"
          tooltipSide="top"
          onClick={onDismiss}
        >
          <X aria-hidden="true" />
        </IconButton>
      </div>
    );
  }

  const host = extractNoticeHost(notice.url).trim();
  const popupLabel = host ? `Pop-up blocked · ${host}` : "Pop-up blocked";
  return (
    <div
      className="bn"
      data-slot="browser-notice"
      data-notice-kind="popup-blocked"
      role="status"
      aria-live="polite"
    >
      <span className="bn-icon" aria-hidden="true">
        <AppWindow size={16} />
      </span>
      <Tooltip content={popupLabel} overflowOnly>
        <span className="bn-text">
          Pop-up blocked
          {host && <span className="bn-muted"> · {host}</span>}
        </span>
      </Tooltip>
      <Button
        type="button"
        variant="outline"
        size="compact"
        onClick={() => {
          void Promise.resolve(onOpenBlockedPopup()).catch(() => {});
        }}
      >
        Open in a tab
      </Button>
      <IconButton
        type="button"
        label="Dismiss notice"
        size="icon-compact"
        tooltipSide="top"
        onClick={onDismiss}
      >
        <X aria-hidden="true" />
      </IconButton>
    </div>
  );
}
