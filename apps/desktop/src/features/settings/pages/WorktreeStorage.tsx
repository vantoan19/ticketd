import { Count } from "@/components/ui/count";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { Tooltip } from "@/components/ui/tooltip";
import { writeClipboard } from "@/lib/clipboard";
import { formatDateTime } from "@/lib/format";
import { worktreeName } from "@/lib/worktree-name";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  worktreeStorage,
  type StorageMeasurement,
  type StorageWorktree,
} from "@/lib/api/worktree-storage";
import { SettingsSection } from "../layout/SettingsSection";
import { formatBytes, lineFailure } from "../settings-format";
import { WorktreeRemovalDialog } from "./WorktreeRemovalDialog";
import "./worktree-storage.css";

type Sort = "size" | "last_edit";
type CompleteValues = Pick<StorageMeasurement, "size_bytes" | "last_file_edit">;
type Reading = {
  worktree: StorageWorktree;
  measurement?: StorageMeasurement | null;
  previous?: CompleteValues;
};
const lastCompleted = new Map<
  string,
  { path: string; values: CompleteValues }
>();

function values(reading: Reading) {
  const { measurement, previous } = reading;
  if (reading.worktree.availability !== "available" || measurement === null)
    return { bytes: null, edit: null, partial: false, stale: false };
  const oldSize = measurement?.size_complete ? undefined : previous?.size_bytes;
  const oldEdit = measurement?.edit_complete
    ? undefined
    : previous?.last_file_edit;
  return {
    bytes: oldSize ?? measurement?.size_bytes ?? null,
    edit: oldEdit ?? measurement?.last_file_edit ?? null,
    partial: measurement?.size_complete === false && oldSize == null,
    stale: oldSize != null || oldEdit != null,
  };
}

function sortRows(readings: Reading[], sort: Sort) {
  return [...readings].sort((left, right) => {
    const a = values(left);
    const b = values(right);
    const order =
      sort === "size"
        ? (b.bytes ?? -1) - (a.bytes ?? -1)
        : (b.edit?.slice(0, -1) ?? "").localeCompare(
            a.edit?.slice(0, -1) ?? "",
          );
    return order || left.worktree.branch.localeCompare(right.worktree.branch);
  });
}

function DateValue({ edit }: { edit: string | null }) {
  if (!edit) return <span className="worktree-storage-muted">—</span>;
  const date = new Date(edit);
  return (
    <Tooltip content={formatDateTime(edit)}>
      <time dateTime={edit} tabIndex={0}>
        {date.toLocaleDateString(undefined, {
          month: "short",
          day: "numeric",
          ...(date.getFullYear() !== new Date().getFullYear() && {
            year: "numeric",
          }),
        })}
      </time>
    </Tooltip>
  );
}

function folderStatus(reading: Reading) {
  switch (reading.worktree.availability) {
    case "moved":
      return "Folder moved";
    case "unverified":
      return "Folder unverified";
    case "missing":
      return "Folder unavailable";
    case "available":
      return reading.measurement === null ? "Folder unavailable" : null;
  }
}

function measurementStatus(reading: Reading, pending: boolean) {
  if (pending) return null;
  if (values(reading).stale) return "Previous reading";
  if (!reading.measurement) return null;
  if (reading.measurement.size_bytes === null) return "Measurement unavailable";
  if (!reading.measurement.size_complete) return "Partial measurement";
  if (!reading.measurement.edit_complete) return "Edit time unavailable";
  return null;
}

export function WorktreeStorage() {
  const [readings, setReadings] = useState<Reading[]>([]);
  const [sort, setSort] = useState<Sort>("size");
  const [refresh, setRefresh] = useState(0);
  const [pending, setPending] = useState(true);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [actionFailure, setActionFailure] = useState<FailureDescription | null>(
    null,
  );
  const [copied, setCopied] = useState(false);
  const [removed, setRemoved] = useState<{
    branch: string;
    focusId: string | null;
  } | null>(null);
  const [removal, setRemoval] = useState<{
    worktree: StorageWorktree;
    open: boolean;
    key: number;
  } | null>(null);
  const removedIds = useRef(new Set<string>());
  const rowActions = useRef(new Map<string, HTMLButtonElement>());
  const openingReview = useRef(false);
  const focusRow = useRef<string | null>(null);
  const empty = useRef<HTMLDivElement>(null);
  const ordered = sortRows(readings, sort);

  useEffect(() => {
    let current = true;
    void worktreeStorage
      .list()
      .then(async (worktrees) => {
        if (!current) return;
        const rows = worktrees
          .filter(({ id }) => !removedIds.current.has(id))
          .map((worktree): Reading => {
            const cached = lastCompleted.get(worktree.id);
            return {
              worktree,
              ...(cached?.path === worktree.path && {
                previous: cached.values,
              }),
            };
          });
        setReadings(rows);
        const ids = rows
          .filter(({ worktree }) => worktree.availability === "available")
          .map(({ worktree }) => worktree.id);
        const results = ids.length ? await worktreeStorage.measure(ids) : [];
        if (!current) return;
        const byId = new Map(
          results.map(({ id, measurement }) => [id, measurement]),
        );
        setReadings(
          rows
            .filter(({ worktree }) => !removedIds.current.has(worktree.id))
            .map((row) => {
              const { id, path } = row.worktree;
              if (!byId.has(id)) return row;
              const measurement = byId.get(id) ?? null;
              if (
                measurement &&
                (measurement.size_complete || measurement.edit_complete)
              ) {
                lastCompleted.set(id, {
                  path,
                  values: {
                    size_bytes: measurement.size_complete
                      ? measurement.size_bytes
                      : (row.previous?.size_bytes ?? null),
                    last_file_edit: measurement.edit_complete
                      ? measurement.last_file_edit
                      : (row.previous?.last_file_edit ?? null),
                  },
                });
              }
              return { ...row, measurement };
            }),
        );
      })
      .catch((reason: unknown) => {
        if (current)
          setFailure(describeFailure(reason, "measure worktree storage"));
      })
      .finally(() => {
        if (current) setPending(false);
      });
    return () => {
      current = false;
    };
  }, [refresh]);

  function refreshStorage() {
    setPending(true);
    setFailure(null);
    setActionFailure(null);
    setCopied(false);
    setRemoved(null);
    setRefresh((count) => count + 1);
  }

  async function openFolder(id: string) {
    setActionFailure(null);
    setCopied(false);
    try {
      await worktreeStorage.openFolder(id);
    } catch (reason) {
      setActionFailure(describeFailure(reason, "open the worktree folder"));
    }
  }

  async function copyPath(path: string) {
    setActionFailure(null);
    setCopied(false);
    const reason = await writeClipboard(path);
    if (reason)
      setActionFailure(
        lineFailure(`Couldn’t copy the worktree path. ${reason}.`),
      );
    else setCopied(true);
  }

  function openRemoval(worktree: StorageWorktree) {
    setCopied(false);
    setRemoved(null);
    setActionFailure(null);
    openingReview.current = true;
    focusRow.current = worktree.id;
    setRemoval((current) => ({
      worktree,
      open: true,
      key: (current?.key ?? 0) + 1,
    }));
  }

  function closeRemoval() {
    setRemoval((current) => (current ? { ...current, open: false } : null));
  }

  function finishRemoval(id: string, branch: string) {
    const index = ordered.findIndex(({ worktree }) => worktree.id === id);
    focusRow.current =
      ordered[index + 1]?.worktree.id ??
      ordered[index - 1]?.worktree.id ??
      null;
    removedIds.current.add(id);
    lastCompleted.delete(id);
    setReadings((rows) => rows.filter(({ worktree }) => worktree.id !== id));
    setRemoved({ branch, focusId: focusRow.current });
    closeRemoval();
  }

  return (
    <SettingsSection
      title="Worktrees"
      className="worktree-section"
      headingDetails={readings.length > 0 && <Count>{readings.length}</Count>}
      caption="Created by ticketd on this computer."
      actions={
        <IconButton
          label="Refresh worktrees"
          disabled={pending}
          onClick={refreshStorage}
        >
          <DesktopIcon name="RefreshCw" />
        </IconButton>
      }
    >
      <div role="status" className="worktree-storage-caption">
        {pending ? "Measuring worktrees…" : copied ? "Path copied." : ""}
      </div>
      {readings.length > 0 && (
        <div className="worktree-storage-scroll">
          <table
            role="table"
            className="worktree-storage-table"
            aria-label="Worktrees"
          >
            <thead role="rowgroup">
              <tr role="row">
                <th role="columnheader" scope="col">
                  Worktree
                </th>
                <th
                  role="columnheader"
                  scope="col"
                  aria-sort={sort === "size" ? "descending" : undefined}
                >
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    onClick={() => setSort("size")}
                  >
                    <DesktopIcon name="ArrowDown" size={14} />
                    Size
                  </Button>
                </th>
                <th
                  role="columnheader"
                  scope="col"
                  aria-sort={sort === "last_edit" ? "descending" : undefined}
                >
                  <div className="worktree-storage-edit">
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      onClick={() => setSort("last_edit")}
                    >
                      <DesktopIcon name="ArrowDown" size={14} />
                      Last file edit
                    </Button>
                  </div>
                </th>
              </tr>
            </thead>
            <tbody role="rowgroup">
              {ordered.map((reading) => {
                const { worktree } = reading;
                const { bytes, edit, partial } = values(reading);
                const folderUnavailable = folderStatus(reading);
                const usage =
                  worktree.in_use === true
                    ? "In use"
                    : worktree.in_use === null && !folderUnavailable
                      ? "Usage unknown"
                      : null;
                const status = [
                  worktree.project_name,
                  worktree.project_archived ? "Archived" : null,
                  usage,
                  folderUnavailable ?? measurementStatus(reading, pending),
                ]
                  .filter(Boolean)
                  .join(" · ");
                return (
                  <tr
                    key={worktree.id}
                    role="row"
                    data-worktree={worktree.branch}
                  >
                    <th role="rowheader" scope="row">
                      <Tooltip
                        content={
                          <>
                            <div>{worktree.branch}</div>
                            <div>{worktree.path}</div>
                          </>
                        }
                      >
                        <div className="worktree-storage-branch" tabIndex={0}>
                          <DesktopIcon name="GitBranch" size={14} />
                          <span>{worktreeName(worktree.branch)}</span>
                        </div>
                      </Tooltip>
                      {status && (
                        <Tooltip content={status} overflowOnly>
                          <div className="worktree-storage-label worktree-storage-caption">
                            {status}
                          </div>
                        </Tooltip>
                      )}
                    </th>
                    <td role="cell">
                      {bytes === null ? (
                        <span className="worktree-storage-muted">—</span>
                      ) : (
                        <Tooltip
                          content={`${partial ? "At least " : ""}${bytes.toLocaleString()} bytes`}
                        >
                          <span tabIndex={0}>
                            {partial && "≥ "}
                            {formatBytes(
                              bytes,
                              bytes >= 1024 ** 3 ? 2 : undefined,
                              partial,
                            )}
                          </span>
                        </Tooltip>
                      )}
                    </td>
                    <td role="cell">
                      <div className="worktree-storage-edit">
                        <DateValue edit={edit} />
                        <DropdownMenu>
                          <DropdownMenuTrigger asChild>
                            <IconButton
                              ref={(element) => {
                                if (element)
                                  rowActions.current.set(worktree.id, element);
                                else rowActions.current.delete(worktree.id);
                              }}
                              data-focus-target={
                                removed?.focusId === worktree.id
                                  ? ""
                                  : undefined
                              }
                              label={`Actions for ${worktree.branch}`}
                              tooltipLabel="Worktree actions"
                              tooltipSide="top"
                            >
                              <DesktopIcon name="Ellipsis" />
                            </IconButton>
                          </DropdownMenuTrigger>
                          <DropdownMenuContent
                            align="end"
                            onCloseAutoFocus={(event) => {
                              if (!openingReview.current) return;
                              event.preventDefault();
                              openingReview.current = false;
                            }}
                          >
                            <DropdownMenuGroup>
                              <DropdownMenuItem
                                disabled={folderUnavailable !== null}
                                reason={folderUnavailable}
                                onSelect={() => void openFolder(worktree.id)}
                              >
                                <DesktopIcon name="FolderOpen" />
                                Open folder
                              </DropdownMenuItem>
                              <DropdownMenuItem
                                onSelect={() => void copyPath(worktree.path)}
                              >
                                <DesktopIcon name="Copy" />
                                Copy path
                              </DropdownMenuItem>
                            </DropdownMenuGroup>
                            <DropdownMenuSeparator />
                            <DropdownMenuItem
                              variant="destructive"
                              onSelect={() => openRemoval(worktree)}
                            >
                              <DesktopIcon name="Trash2" />
                              Review removal…
                            </DropdownMenuItem>
                          </DropdownMenuContent>
                        </DropdownMenu>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {readings.length > 0 && (
        <p className="worktree-storage-caption">Size includes ignored files.</p>
      )}
      {removed && (
        <p role="status" className="worktree-storage-caption">
          Removed {removed.branch}. Branch kept.
        </p>
      )}
      {(!pending || removed) && !failure && readings.length === 0 && (
        <div ref={empty} tabIndex={-1} data-focus-target="">
          <EmptyState size="inline" description="No worktrees yet." />
        </div>
      )}
      {removal && (
        <WorktreeRemovalDialog
          key={removal.key}
          worktree={removal.worktree}
          open={removal.open}
          onClose={closeRemoval}
          onRemoved={(branch) => finishRemoval(removal.worktree.id, branch)}
          resolveReturnFocus={() =>
            (focusRow.current && rowActions.current.get(focusRow.current)) ||
            empty.current
          }
        />
      )}
      {failure && <FailureAlert size="compact" failure={failure} />}
      {actionFailure && <FailureAlert size="compact" failure={actionFailure} />}
    </SettingsSection>
  );
}
