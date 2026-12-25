import { useContext } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { useRestorePoints } from "@/features/backups/restore-points";
import {
  formatBytes,
  restorePointWhen,
} from "@/features/settings/settings-format";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { useNow } from "@/lib/use-now";
import { SyncStatusIndicator } from "./SyncStatusParts";
import type { SyncStatusRow } from "./sync-status-model";

export function useBackupsSyncRow(visible: boolean): SyncStatusRow {
  const { listing, busy, saveFailure, dailyFailure, save, refresh } =
    useRestorePoints(visible);
  const openSettings = useContext(SettingsNavigation);
  const now = new Date(useNow());
  const when = (savedAt: string) => restorePointWhen(savedAt, now, "compact");
  const points = listing.list?.points ?? [];
  const newest = points.find(({ problem }) => problem === null);
  const readFailure = listing.status === "failed" ? listing.failure : null;
  const failure = saveFailure ?? readFailure ?? dailyFailure;
  const retry = saveFailure ? save : readFailure ? refresh : undefined;
  const needsAttention = !!failure || (points.length > 0 && !newest);
  const latest = newest
    ? when(newest.saved_at)
    : points.length > 0
      ? "No verified restore point"
      : "No restore points yet";
  const detail = busy
    ? "Backing up…"
    : saveFailure
      ? "Backup failed"
      : readFailure
        ? "Unavailable"
        : dailyFailure
          ? "Daily backup failed"
          : listing.status === "loading"
            ? "Reading restore points…"
            : latest;
  return {
    id: "backups",
    name: "Backups",
    icon: <DesktopIcon name="Archive" size="inherit" />,
    detail,
    busy,
    ...(needsAttention && !busy && { urgency: "attention", tone: "attention" }),
    action: {
      label: "Back up now",
      onClick: () => void save(),
    },
    card: {
      status:
        busy || needsAttention ? (
          <SyncStatusIndicator
            busy={busy}
            tone={busy ? undefined : "attention"}
          >
            {detail}
            {failure && !busy && newest && ` · Last verified ${latest}`}
          </SyncStatusIndicator>
        ) : (
          "A restore point every day"
        ),
      ...(retry &&
        failure?.action === "retry" &&
        !busy && {
          primary: {
            label: "Retry",
            onClick: () => void retry(),
          },
        }),
      children: (
        <>
          {failure && <FailureAlert size="compact" failure={failure} />}
          <section
            aria-label="Restore points"
            className="sync-status-card-list"
          >
            <p>Restore points</p>
            {points.length > 0 ? (
              <ul>
                {points.slice(0, 3).map((point) => (
                  <li key={point.path}>
                    <span>
                      <time dateTime={point.saved_at}>
                        {when(point.saved_at)}
                      </time>
                    </span>
                    <span>
                      {point.problem === null
                        ? formatBytes(point.size_bytes, 1)
                        : "Can't be restored"}
                    </span>
                  </li>
                ))}
              </ul>
            ) : (
              !failure && !busy && <span>{detail}</span>
            )}
          </section>
        </>
      ),
      ...(openSettings && {
        links: [
          {
            label: "Open Backups",
            onClick: () => openSettings("backups-export"),
          },
        ],
      }),
    },
  };
}
