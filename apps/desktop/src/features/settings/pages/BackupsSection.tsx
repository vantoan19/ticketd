import { Fragment, useState } from "react";
import { ChevronRight, Plus } from "@/features/settings/icons";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { workspaceClient, type RestorePoint } from "@/lib/api/workspace";
import { useRestorePoints } from "@/features/backups/restore-points";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { Skeleton } from "@/components/ui/skeleton";
import { plural } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import {
  formatBytes,
  restorePointDay,
  restorePointWhen,
} from "@/features/settings/settings-format";
import { RestoreDialog } from "@/features/settings/RestoreDialog";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { SettingsLink } from "@/features/settings/layout/SettingsLink";
import {
  SettingsList,
  SettingsListFooter,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import "@/features/settings/restore-review.css";

/** How many restore points show before "Show all". */
const SHOWN = 3;
/** The footer says how much disk the points use only from here. */
const SIZE_SHOWN_FROM = 1024 ** 3;

/** Why a point that was not a daily one was saved, or nothing for a daily one. */
function labelOf(point: RestorePoint): string | null {
  switch (point.kind) {
    case "daily":
      return null;
    case "manual":
      return "Saved by you";
    case "safety":
      return "Before restoring";
    case "pre_migration":
      return point.update_version
        ? `Before the ${point.update_version} update`
        : "Before an update";
  }
}

/** A reason from the core as a sentence: capitalized, with its full stop. */
function sentence(reason: string) {
  const text = reason.charAt(0).toUpperCase() + reason.slice(1);
  return text.endsWith(".") ? text : `${text}.`;
}

function PointRow({
  point,
  onRestore,
}: {
  point: RestorePoint;
  onRestore: (point: RestorePoint) => void;
}) {
  const when = restorePointWhen(point.saved_at);
  const label = labelOf(point);
  // The time stays on one line; the row's badge and counts give way instead.
  const time = <span className="whitespace-nowrap">{when}</span>;
  const counts = point.summary
    ? `${counted(point.summary.tickets, "ticket")} · ${counted(point.summary.documents, "Document")}`
    : null;
  return (
    <SettingsRow
      tight={!point.problem}
      title={
        label ? (
          <span className="restore-kind inline-flex flex-wrap items-center gap-x-2">
            {time}
            <Badge size="sm">{label}</Badge>
          </span>
        ) : (
          time
        )
      }
      description={point.problem ? sentence(point.problem) : undefined}
      trailing={
        point.problem ? (
          <span className="settings-hint">Can't be restored</span>
        ) : (
          <>
            {counts && <span className="settings-hint">{counts}</span>}
            <Button
              type="button"
              variant="ghost"
              size="sm"
              aria-label={`Restore… ${when}${label ? `, ${label}` : ""}`}
              onClick={() => onRestore(point)}
            >
              Restore…
            </Button>
          </>
        )
      }
    />
  );
}

/** "6,210 tickets": a count large enough to need its thousands marked. */
function counted(count: number, noun: string) {
  return plural(count, noun).replace(String(count), count.toLocaleString());
}

/** Points this recent stay rows of their own when the whole list is open. */
const RECENT_MS = 7.6 * 24 * 60 * 60 * 1000;

type Month = { name: string; points: RestorePoint[] };

/** The points older than a week, one group for each month, newest first. */
function byMonth(points: RestorePoint[], now: Date): Month[] {
  const months: Month[] = [];
  let key = "";
  for (const point of points) {
    const saved = new Date(point.saved_at);
    const month = saved.toLocaleDateString("en-US", {
      month: "long",
      ...(saved.getFullYear() !== now.getFullYear() && { year: "numeric" }),
    });
    if (month !== key) {
      key = month;
      const current =
        saved.getFullYear() === now.getFullYear() &&
        saved.getMonth() === now.getMonth();
      months.push({
        name: current ? `Earlier in ${month}` : month,
        points: [],
      });
    }
    months.at(-1)?.points.push(point);
  }
  return months;
}

export type BackupsProps = {
  onRestore: () => Promise<void>;
  onWorkspaceReplaced?: (() => void) | undefined;
  /** Opens Workspace sync, where a restore that turned sync off offers to rejoin. */
  onOpenSync?: (() => void) | undefined;
};

/**
 * Backups & export › Restore points: the copies to come back to, newest first, saved every
 * day, with Back up now and Restore… on each. Restore from a file… opens a copy made
 * elsewhere through the same review.
 */
export function BackupsSection({
  onRestore,
  onWorkspaceReplaced,
  onOpenSync,
}: BackupsProps) {
  const { listing, saveFailure, dailyFailure, message, busy, save, refresh } =
    useRestorePoints();
  const [fileFailure, setFileFailure] = useState<FailureDescription | null>(
    null,
  );
  const failure = fileFailure ?? saveFailure ?? dailyFailure;
  const [showAll, setShowAll] = useState(false);
  // One month is open at a time; the newest until the person says otherwise.
  const [openMonth, setOpenMonth] = useState<string | null>();
  // What the review is of: a restore point, or a file the person chose.
  const [restoring, setRestoring] = useState<{
    path: string;
    point?: RestorePoint;
  } | null>(null);
  async function chooseFile() {
    setFileFailure(null);
    try {
      const path = await workspaceClient.chooseBackupFile({
        title: "Choose a ticketd backup",
      });
      if (path !== null) setRestoring({ path });
    } catch (reason) {
      setFileFailure(describeFailure(reason, "open the file dialog"));
    }
  }
  const points = listing.list?.points ?? [];
  const readFailure = listing.status === "failed" ? listing.failure : null;
  const now = new Date(useNow());
  const recent = points.filter(
    (point) => now.getTime() - new Date(point.saved_at).getTime() < RECENT_MS,
  );
  const shown = showAll ? recent : points.slice(0, SHOWN);
  const months = showAll ? byMonth(points.slice(recent.length), now) : [];
  const opened = openMonth === undefined ? months[0]?.name : openMonth;
  const row = (point: RestorePoint) => (
    <PointRow
      key={point.path}
      point={point}
      onRestore={(chosen) => setRestoring({ path: chosen.path, point: chosen })}
    />
  );
  const older = points.length - shown.length;
  const oldest = points.at(-1);
  const totalBytes = listing.list?.total_bytes ?? 0;
  const size = totalBytes > SIZE_SHOWN_FROM ? formatBytes(totalBytes) : null;
  const summary = [
    older > 0 && oldest
      ? `${older} older, back to ${restorePointDay(oldest.saved_at)}`
      : null,
    size,
  ].filter(Boolean);
  return (
    <>
      <SettingsSection
        title="Restore points"
        caption="Copies to come back to, saved on this computer every day. The last 7 are kept."
        actions={
          <Button
            type="button"
            variant="ghost"
            size="sm"
            busy={busy}
            onClick={() => {
              setFileFailure(null);
              void save();
            }}
          >
            <Plus aria-hidden="true" />
            {busy ? "Backing up…" : "Back up now"}
          </Button>
        }
      >
        {readFailure && (
          <FailureState
            size="inline"
            failure={readFailure}
            {...(listing.list && {
              label: "Can’t refresh. Showing the last list.",
            })}
            onRetry={() => void refresh()}
          />
        )}
        {(!readFailure || listing.list) && (
          <SettingsList aria-label="Restore points" role="group">
            {listing.status === "loading" && (
              <div role="status" aria-label="Listing the restore points">
                <SettingsRow tight>
                  <Skeleton className="h-2.5 w-45" />
                </SettingsRow>
              </div>
            )}
            {listing.list && points.length === 0 && (
              <SettingsRow
                title="No restore points yet"
                description="One is saved the first time ticketd opens each day."
              />
            )}
            {shown.map(row)}
            {months.map((month) => (
              <Fragment key={month.name}>
                <button
                  type="button"
                  className="restore-month"
                  aria-expanded={opened === month.name}
                  onClick={() =>
                    setOpenMonth(opened === month.name ? null : month.name)
                  }
                >
                  <ChevronRight aria-hidden />
                  <span className="restore-month-name">{month.name}</span>
                  <span>
                    {plural(month.points.length, "restore point")} ·{" "}
                    {formatBytes(
                      month.points.reduce(
                        (total, point) => total + point.size_bytes,
                        0,
                      ),
                    )}
                  </span>
                </button>
                {opened === month.name && month.points.map(row)}
              </Fragment>
            ))}
            <SettingsListFooter
              actions={
                <SettingsLink onClick={() => void chooseFile()}>
                  Restore from a file…
                </SettingsLink>
              }
            >
              {summary.join(" · ")}
              {points.length > SHOWN && (
                <>
                  {summary.length > 0 && " · "}
                  <SettingsLink onClick={() => setShowAll(!showAll)}>
                    {showAll ? "Show fewer" : "Show all"}
                  </SettingsLink>
                </>
              )}
            </SettingsListFooter>
          </SettingsList>
        )}
        {failure && (
          <FailureAlert size="compact" failure={failure} className="mt-3" />
        )}
        <p role="status" className="sr-only">
          {message}
        </p>
      </SettingsSection>

      {restoring !== null && (
        <RestoreDialog
          path={restoring.path}
          {...(restoring.point && { point: restoring.point })}
          onClose={() => setRestoring(null)}
          onWorkspaceReplaced={onWorkspaceReplaced}
          onOpenSync={onOpenSync}
          onRestored={async () => {
            await refresh(true);
            await onRestore();
          }}
        />
      )}
    </>
  );
}
