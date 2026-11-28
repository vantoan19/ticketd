import { useContext } from "react";
import { Archive } from "lucide-react";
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
  const { listing, busy, saveFailure, save } = useRestorePoints(visible);
  const openSettings = useContext(SettingsNavigation);
  const now = new Date(useNow());
  const when = (savedAt: string) => restorePointWhen(savedAt, now, "compact");
  const points = listing.status === "ready" ? listing.list.points : [];
  const newest = points.find(({ problem }) => problem === null);
  const readFailure = listing.status === "failed" ? listing.failure : null;
  const failure = saveFailure ?? readFailure;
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
        : listing.status === "loading"
          ? "Reading restore points…"
          : latest;
  return {
    id: "backups",
    name: "Backups",
    icon: <Archive />,
    detail,
    busy,
    ...(failure && !busy && { urgency: "attention", tone: "attention" }),
    action: {
      label: busy ? "Backing up…" : "Back up now",
      onClick: () => void save(),
    },
    card: {
      status: busy ? (
        <SyncStatusIndicator busy>Backing up…</SyncStatusIndicator>
      ) : (
        "A restore point every day"
      ),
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
