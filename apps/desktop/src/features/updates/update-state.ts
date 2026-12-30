import {
  createContext,
  createElement,
  useContext,
  type ReactNode,
} from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { FloatingPromptTone } from "@/components/ui/floating-prompt-card";
import type { UpdateInfo, UpdateSnapshot } from "./client";
import { workspaceClient } from "@/lib/api/workspace";

export const initialUpdateState: UpdateSnapshot = {
  revision: -1,
  automatic: true,
  dismissed: false,
  install_on_quit: false,
  status: "idle",
};

export const UpdatesContext = createContext<{
  snapshot: UpdateSnapshot;
  setAutomatic: (enabled: boolean) => Promise<void>;
  openRestart: (update: UpdateInfo) => void;
  dismiss: (version: string) => Promise<void>;
} | null>(null);

export function useUpdates() {
  return useContext(UpdatesContext);
}

export type UpdatePromptAction = {
  label: string;
  what: string;
  icon?: ReactNode;
  run: () => unknown;
};

export type UpdatePromptModel = {
  tone: FloatingPromptTone;
  title: string;
  reference: string;
  description: string;
  /** Whole percent (0..100), or null when total size is unknown. */
  progress?: number | null | undefined;
  details?: string;
  linkAction?: UpdatePromptAction;
  primaryAction?: UpdatePromptAction;
  onDismiss: () => void;
};

export function useUpdateNotice(): UpdatePromptModel | undefined {
  const updates = useUpdates();
  if (!updates || updates.snapshot.dismissed) return;
  const { snapshot } = updates;
  const dismiss = (version: string) => () =>
    void updates.dismiss(version).catch(() => {});
  switch (snapshot.status) {
    case "downloading":
      if (!snapshot.manual) return;
      return {
        tone: "neutral",
        title: "Downloading update",
        reference: `v${snapshot.update.version}`,
        description: "Downloading and checking…",
        progress: snapshot.percent,
        onDismiss: dismiss(snapshot.update.version),
      };
    case "ready":
      return {
        tone: "unread",
        title: "Update ready",
        reference: `v${snapshot.update.version}`,
        description: snapshot.update.upgrades_workspace
          ? "Upgrades your workspace on restart. Your drafts and settings stay as they are."
          : "Downloaded and checked. Your workspace, drafts, and settings stay as they are.",
        linkAction: {
          label: "What’s new",
          what: "open the release notes",
          run: () => workspaceClient.openLink(snapshot.update.release_url),
        },
        primaryAction: {
          label: "Restart",
          what: "open the restart dialog",
          icon: createElement(DesktopIcon, {
            name: "RotateCw",
            size: "inherit",
          }),
          run: () => updates.openRestart(snapshot.update),
        },
        onDismiss: dismiss(snapshot.update.version),
      };
    case "manual_install":
      return {
        tone: "unread",
        title: "Update available",
        reference: `v${snapshot.update.version}`,
        description: "Download the .deb package to update ticketd.",
        primaryAction: {
          label: "Download .deb",
          what: "open the download",
          icon: createElement(DesktopIcon, {
            name: "Download",
            size: "inherit",
          }),
          run: () => workspaceClient.openLink(snapshot.update.release_url),
        },
        onDismiss: dismiss(snapshot.update.version),
      };
    case "download_failed":
      return {
        tone: "attention",
        title: snapshot.verification_failed
          ? "Couldn’t verify update"
          : "Couldn’t download update",
        reference: `v${snapshot.update.version}`,
        description: snapshot.verification_failed
          ? "The update wasn’t installed. You can download it from GitHub."
          : "Automatic download didn’t finish. You can download it from GitHub.",
        details: snapshot.error,
        primaryAction: {
          label: "Download",
          what: "open the download",
          icon: createElement(DesktopIcon, {
            name: "Download",
            size: "inherit",
          }),
          run: () => workspaceClient.openLink(snapshot.update.release_url),
        },
        onDismiss: dismiss(snapshot.update.version),
      };
    default:
      return;
  }
}
