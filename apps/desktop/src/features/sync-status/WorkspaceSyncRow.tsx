import { useEffect, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { formatSize } from "@/features/attachments/format-size";
import { syncRecordTitle } from "@/features/sync-review/labels";
import { storageName } from "@/features/sync/storage-name";
import {
  recoveryCopy,
  statusRow,
  workspaceSyncNeedsReview,
} from "@/features/sync/sync-recovery";
import {
  changes,
  pendingCount,
  useSyncStatus,
} from "@/features/sync/sync-status";
import {
  useOpenSyncFolder,
  workspaceSyncBinding,
} from "@/features/sync/use-open-sync-folder";
import { useCommand } from "@/features/sync/use-sync-command";
import { ago } from "@/features/tickets/ticket-source";
import { s3Api } from "@/lib/s3-api";
import {
  syncApi,
  type SyncDevice,
  type SyncPendingItem,
  type SyncSettings,
} from "@/lib/sync-api";
import { useNow } from "@/lib/use-now";
import { SyncStatusIndicator, SyncStatusProgress } from "./SyncStatusParts";
import type {
  SyncStatusCard,
  SyncStatusLink,
  SyncStatusRow,
} from "./sync-status-model";

const driveIcon = (
  <svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
    <path d="M12.01 1.485c-2.082 0-3.754.02-3.743.047.01.02 1.708 3.001 3.774 6.62l3.76 6.574h3.76c2.081 0 3.753-.02 3.742-.047-.005-.02-1.708-3.001-3.775-6.62l-3.76-6.574zm-4.76 1.73a789.828 789.861 0 0 0-3.63 6.319L0 15.868l1.89 3.298 1.885 3.297 3.62-6.335 3.618-6.33-1.88-3.287C8.1 4.704 7.255 3.22 7.25 3.214zm2.259 12.653-.203.348c-.114.198-.96 1.672-1.88 3.287a423.93 423.948 0 0 1-1.698 2.97c-.01.026 3.24.042 7.222.042h7.244l1.796-3.157c.992-1.734 1.85-3.23 1.906-3.323l.104-.167h-7.249z" />
  </svg>
);

const KINDS: Record<SyncPendingItem["kind"], string> = {
  ticket: "Ticket",
  document: "Document",
  board: "Board",
  note: "Note",
  workspace_instructions: "Agent guide",
  plan: "Plan",
  plan_review: "Plan review",
  project: "Project",
  project_status: "Status",
  workflow: "Workflow",
  ticket_type: "Ticket type",
  automation_agent: "Agent",
  agent_memory: "Agent memory",
  ticket_field: "Field",
  ticket_field_option: "Field option",
  project_field: "Project field",
  automation: "Automation",
  ticket_tag_layout: "Tag layout",
  ticket_tag_appearance: "Tag appearance",
  attachment: "Attachment",
  attachment_tags: "File tags",
  record_origin: "Record origin",
  artifact: "Artifact",
  discussion: "Discussion",
  today_todo: "To-do",
  today_tick: "To-do tick",
  review_decision: "Review decision",
};

type WorkspaceDetails = {
  binding: string;
  settings: SyncSettings | null;
  devices: SyncDevice[];
  console: boolean;
};

function useWorkspaceDetails(visible: boolean) {
  const { status } = useSyncStatus();
  const [details, setDetails] = useState<WorkspaceDetails | null>(null);
  const s3 = status?.provider === "s3";
  const binding = workspaceSyncBinding(status);
  const syncedAt = status?.last_synced_at;
  useEffect(() => {
    if (!visible || binding === null) return;
    let current = true;
    void Promise.allSettled([
      syncApi.settings(),
      syncApi.devices(),
      s3 ? s3Api.folderLinks() : Promise.resolve(null),
    ]).then(([settings, devices, links]) => {
      if (!current) return;
      setDetails({
        binding,
        settings: settings.status === "fulfilled" ? settings.value : null,
        devices: devices.status === "fulfilled" ? devices.value : [],
        console: links.status === "fulfilled" && !!links.value?.console,
      });
    });
    return () => {
      current = false;
    };
  }, [binding, s3, syncedAt, visible]);
  return details?.binding === binding ? details : null;
}

/** How many waiting changes the card names before it counts the rest. */
const SHOWN_UPLOADS = 3;

/** Workspace settings and the sidebar use the same status and recovery rules. */
export function useWorkspaceSyncRow(visible: boolean): SyncStatusRow {
  const { status, openSettings, openReview } = useSyncStatus();
  const { busy, failure, run } = useCommand({
    readable: status?.provider === "s3",
  });
  const { open: openFolder, failure: linkFailure } = useOpenSyncFolder(status);
  const now = useNow();
  const details = useWorkspaceDetails(visible);
  const provider =
    status?.connection === "not_connected"
      ? "google_drive"
      : (status?.provider ?? "google_drive");
  const name = storageName(provider).full;
  const identity = {
    id: "workspace-sync",
    name,
    icon:
      provider === "s3" ? (
        <DesktopIcon name="Database" size="inherit" />
      ) : (
        driveIcon
      ),
  };
  const settingsLink = {
    label: "Settings",
    icon: <DesktopIcon name="Settings" size="inherit" />,
    onClick: () => openSettings(),
  };
  if (!status)
    return { ...identity, detail: "Reading status…", urgency: "setup" };
  if (status.connection === "not_connected") {
    const setup = () => openSettings("google_drive");
    return {
      ...identity,
      detail: "Not set up",
      urgency: "setup",
      action: {
        label: "Set up",
        kind: "text",
        onClick: setup,
        closeOnSelect: true,
      },
      card: {
        status: "Not set up",
        description: (
          <span className="text-popover-foreground">
            Keep this Workspace the same on your other computers. ticketd keeps
            a readable copy in your Google Drive.
          </span>
        ),
        primary: {
          label: "Set up Google Drive…",
          onClick: setup,
          closeOnSelect: true,
        },
        links: [{ label: "Use S3 instead", onClick: () => openSettings("s3") }],
      },
    };
  }
  if (status.connection === "choosing") {
    return {
      ...identity,
      detail: "Finish setup",
      urgency: "setup",
      card: {
        status: "Finish setup",
        description: "Choose the Workspace this computer will sync.",
        primary: {
          label: "Continue setup",
          onClick: settingsLink.onClick,
          closeOnSelect: true,
        },
      },
    };
  }

  const state = statusRow(status, now);
  const recovery = recoveryCopy(status);
  const waiting = pendingCount(status);
  const lastSynced = status.last_synced_at
    ? ago(status.last_synced_at, now)
    : null;
  const first = !status.recovery ? status.first_sync : null;
  const uploadProgress =
    !first && !status.recovery && status.syncing
      ? status.upload_progress
      : null;
  const progress = first && first.total > 0 ? first : uploadProgress;
  const uploading =
    !status.recovery && (!!uploadProgress || status.state === "upload_pending");
  const downloading =
    status.state === "attachment_download_pending" && !status.recovery;
  const working =
    busy || !!first || (status.syncing ?? (uploading || downloading));
  const offline = status.recovery === "offline";
  const canReview = workspaceSyncNeedsReview(status);
  const canSyncWithReview = canReview && !recovery;
  const needsAttention = state.tone === "attention";
  const selfMending = offline || status.recovery === "rate_limited";
  const prerequisite =
    status.recovery === "authorization_expired" ||
    status.recovery === "folder_missing";
  const openRecoverySettings =
    status.recovery === "service_changed" ||
    status.recovery === "cli_unavailable";
  const tryAgain = () => void run(syncApi.recover, "sync");
  const syncNow = () => void run(syncApi.syncNow, "sync");
  const uploadingNow = first
    ? first.direction === "upload"
    : uploading && working;
  const actionText = uploadingNow
    ? "Uploading"
    : first || (downloading && working)
      ? "Downloading"
      : "Syncing…";
  const activeUpload = uploadingNow && !needsAttention && !recovery;
  const statusText =
    needsAttention || recovery || !working ? state.label : actionText;
  const cardStatus = activeUpload
    ? "Uploading · saved on this computer"
    : lastSynced
      ? `${statusText} · ${working || statusText !== "Synced" ? "Last synced " : ""}${lastSynced}`
      : statusText;
  const statusTone = needsAttention
    ? "attention"
    : recovery
      ? "neutral"
      : working
        ? undefined
        : state.tone;
  const detail = needsAttention
    ? statusText
    : offline
      ? "Waiting"
      : progress
        ? `${progress.done.toLocaleString("en-US")} of ${progress.total.toLocaleString("en-US")}`
        : working && uploading && waiting
          ? `Uploading ${changes(waiting)}…`
          : working && downloading
            ? state.label
            : working && !recovery
              ? "Syncing…"
              : recovery
                ? state.label
                : waiting
                  ? `${changes(waiting)} waiting`
                  : (lastSynced ?? "Not synced yet");
  const primary: SyncStatusCard["primary"] = canReview
    ? {
        label: "Review",
        icon: (
          <DesktopIcon
            name="TriangleAlert"
            size="inherit"
            data-icon="inline-start"
          />
        ),
        onClick: openReview,
        closeOnSelect: true,
      }
    : recovery && !selfMending
      ? openRecoverySettings
        ? {
            label:
              status.recovery === "service_changed"
                ? "Disconnect in Settings"
                : "Choose the aws program in Settings",
            onClick: settingsLink.onClick,
            closeOnSelect: true,
          }
        : {
            label:
              busy && recovery.working ? recovery.working : recovery.action,
            onClick: () =>
              void run(
                syncApi.recover,
                recovery.action === "Retry"
                  ? "sync"
                  : recovery.action.toLowerCase(),
              ),
            busy: working,
          }
      : recovery
        ? undefined
        : {
            label: "Sync now",
            icon: (
              <DesktopIcon
                name="RefreshCw"
                size="inherit"
                data-icon="inline-start"
              />
            ),
            onClick: syncNow,
            busy: working,
          };
  const folderLabel =
    provider === "google_drive"
      ? "Open in Google Drive"
      : "Open in AWS console";
  const folderLink =
    !activeUpload &&
    !status.recovery &&
    status.folder &&
    (provider === "google_drive" || details?.console)
      ? {
          label: folderLabel,
          external: true,
          closeOnSelect: false,
          onClick: () => openFolder(folderLabel.toLowerCase()),
        }
      : null;
  const links: SyncStatusLink[] = canSyncWithReview
    ? [
        settingsLink,
        {
          label: "Sync now",
          icon: <DesktopIcon name="RefreshCw" size="inherit" />,
          onClick: syncNow,
          closeOnSelect: false,
          busy: working,
        },
      ]
    : [...(folderLink ? [folderLink] : []), settingsLink];

  const devices =
    details?.devices.map(({ name, this: local }) =>
      local ? (details.settings?.desktop_name ?? name) : name,
    ) ?? [];
  const computers = devices.length
    ? devices.join(", ")
    : details?.settings?.desktop_name;
  const facts = [
    ...(status.account ? [{ label: "Account", value: status.account }] : []),
    ...(status.s3 ? [{ label: "Bucket", value: status.s3.bucket }] : []),
    ...(status.folder
      ? [
          {
            label: "Folder",
            value: status.s3
              ? `${status.s3.prefix}${status.folder.name}`
              : status.folder.name,
          },
        ]
      : []),
    ...(computers ? [{ label: "Computers", value: computers }] : []),
    ...(details?.settings
      ? [
          {
            label: "Checks",
            value:
              status.recovery === "authorization_expired"
                ? "Paused until you sign in"
                : `Every ${details.settings.poll_interval_secs} s`,
          },
        ]
      : []),
  ];
  const uploadPercent = progress
    ? Math.floor((progress.done * 100) / progress.total)
    : 0;
  const progressCount =
    progress &&
    `${progress.done.toLocaleString("en-US")} of ${progress.total.toLocaleString("en-US")} ${first ? "files" : "changes"}`;
  const pending = status.pending_uploads.length > 0;
  // While sync is stopped the card gives the waiting count once and no list.
  const stopped = needsAttention && !!recovery;
  const countInDescription =
    status.recovery === "authorization_expired" ||
    status.recovery === "storage_full";
  const shownFailure = failure ?? (activeUpload ? null : linkFailure);
  const description = canReview
    ? state.description
    : (recovery?.description ??
      (!activeUpload && (working || waiting > 0)
        ? "Changes are saved on this computer."
        : undefined));
  return {
    ...identity,
    detail,
    ...(needsAttention
      ? { urgency: "attention", tone: "attention" }
      : offline
        ? { urgency: "offline", tone: "neutral" }
        : waiting > 0 || downloading
          ? { urgency: "pending", ...(recovery && { tone: "neutral" }) }
          : status.recovery === "rate_limited"
            ? { urgency: "slowed", tone: "neutral" }
            : !lastSynced && !recovery
              ? { urgency: "setup" }
              : {}),
    busy: working,
    action: {
      label: prerequisite
        ? status.recovery === "authorization_expired"
          ? `Sign in to sync ${name}`
          : `Restore the folder to sync ${name}`
        : working
          ? `Syncing ${name}`
          : recovery
            ? `Try ${name} again`
            : `Sync ${name} now`,
      onClick: recovery ? tryAgain : syncNow,
      disabled: prerequisite,
    },
    card: {
      status: (
        <SyncStatusIndicator
          tone={statusTone}
          busy={working && !needsAttention && !recovery}
        >
          {cardStatus}
        </SyncStatusIndicator>
      ),
      ...(description && { description }),
      children: (
        <>
          <p
            className="sr-only"
            role="status"
            aria-live="polite"
            aria-atomic="true"
          >
            {progressCount && `${actionText} ${progressCount}`}
          </p>
          {progressCount && (
            <div className="workspace-sync-progress">
              <div className="workspace-sync-progress-label">
                <span>{progressCount}</span>
                <span className="sync-status-percent" aria-hidden="true">
                  {uploadPercent}%
                </span>
              </div>
              <SyncStatusProgress
                label={
                  first
                    ? `${actionText} Workspace files`
                    : "Processing Workspace uploads"
                }
                percent={uploadPercent}
              />
            </div>
          )}
          {downloading && (
            <p>{formatSize(status.attachment_downloads.bytes_left)} left</p>
          )}
          {waiting > 0 && !(stopped && countInDescription) && (
            <section
              className="sync-status-card-list"
              aria-label="Pending uploads"
            >
              <p>
                {activeUpload
                  ? "Up next"
                  : `${changes(waiting)} waiting to upload`}
              </p>
              {pending && !stopped && (
                <ul>
                  {status.pending_uploads
                    .slice(0, SHOWN_UPLOADS)
                    .map((item) => (
                      <li key={item.id}>
                        <span>
                          {item.reference
                            ? `${item.reference} ${syncRecordTitle(item)}`
                            : syncRecordTitle(item)}
                        </span>
                        <span>
                          {item.kind === "attachment" &&
                          item.size_bytes !== undefined
                            ? formatSize(item.size_bytes)
                            : KINDS[item.kind]}
                        </span>
                      </li>
                    ))}
                  {waiting > SHOWN_UPLOADS && (
                    <li className="sync-more">
                      and {(waiting - SHOWN_UPLOADS).toLocaleString("en-US")}{" "}
                      more
                    </li>
                  )}
                </ul>
              )}
            </section>
          )}
          {status.needs_review.length > 0 && (
            <ul
              className="workspace-sync-review"
              aria-label="Records that need review"
            >
              {status.needs_review.map((record) => (
                <li key={record.id}>{syncRecordTitle(record)}</li>
              ))}
            </ul>
          )}
          {canSyncWithReview && folderLink && (
            <Button
              type="button"
              variant="link"
              size="inline"
              className="self-start"
              onClick={folderLink.onClick}
            >
              {folderLink.label}
            </Button>
          )}
          {shownFailure && (
            <FailureAlert size="compact" failure={shownFailure} />
          )}
        </>
      ),
      ...(activeUpload || (working && (progress || pending)) ? {} : { facts }),
      ...(primary && { primary }),
      links,
    },
  };
}
