import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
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
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  storageApi,
  storageItemKey,
  type StorageBlocker,
  type StorageDepth,
  type StorageOutcome,
  type StorageRow,
  type StorageSnapshot,
} from "@/lib/api/worktree-storage";
import { SettingsSection } from "../layout/SettingsSection";
import { WORKTREES_CAPTION } from "../settings-sections";
import { formatBytes } from "../settings-format";
import { WorktreeRemovalDialog } from "./WorktreeRemovalDialog";
import "./worktree-storage.css";

const folderState: Record<StorageBlocker, string> = {
  active_use: "In use",
  local_changes: "Has unsaved changes",
  unverified: "Folder unverified",
  missing: "Folder unavailable",
  moved: "Folder moved",
  removed: "Removed",
  partial_removal: "Files remain after removal",
  detached_head: "Detached from branch",
  git_locked: "Locked by Git",
  git_operation: "Git operation in progress",
  unsupported_submodule: "Contains a nested repository",
  hidden_index_changes: "Git is skipping files",
  filesystem_boundary: "Contains unverified files",
  git_unavailable: "Git unavailable",
  ignored_files: "Has ignored files",
  no_build_files: "No build files",
};

type Sort = "size" | "last_edit";
const pageSize = 50;
const measurementBatch = 8;

type Dialog = {
  key: number;
  open: boolean;
  rows: StorageRow[];
  initial: { item: StorageRow["item"]; depth: StorageDepth } | null;
};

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

export function WorktreeStorage() {
  const [snapshot, setSnapshot] = useState<StorageSnapshot | null>(null);
  const [sort, setSort] = useState<Sort>("size");
  const [visible, setVisible] = useState(pageSize);
  const [refresh, setRefresh] = useState(0);
  const [pending, setPending] = useState(true);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [announcement, setAnnouncement] = useState("");
  const pendingAnnouncement = useRef("");
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const dialogKey = useRef(0);
  const rowActions = useRef(new Map<string, HTMLButtonElement>());
  const opener = useRef<string | null>(null);
  const fallbacks = useRef<string[]>([]);
  const openingReview = useRef(false);
  const changingKeep = useRef(false);
  const heading = useRef<HTMLHeadingElement>(null);
  const free = useRef<HTMLButtonElement>(null);
  const measurementRun = useRef(0);

  const ordered = [...(snapshot?.rows ?? [])].sort((first, second) => {
    const order =
      sort === "size"
        ? (second.bytes ?? -1) - (first.bytes ?? -1)
        : (second.last_file_edit ?? "").localeCompare(
            first.last_file_edit ?? "",
          );
    return order || first.owner.localeCompare(second.owner);
  });

  useEffect(() => {
    const run = ++measurementRun.current;
    let current = true;
    let action = "load Storage";
    void (async () => {
      try {
        const first = await storageApi.snapshot();
        if (!current || measurementRun.current !== run) return;
        setSnapshot(first);
        action = "measure Storage";
        for (
          let index = 0;
          index < first.rows.length;
          index += measurementBatch
        ) {
          if (!current || measurementRun.current !== run) return;
          const batch = first.rows.slice(index, index + measurementBatch);
          const updated = await storageApi.measure(
            batch.map((row) => row.item),
          );
          if (!current || measurementRun.current !== run) return;
          setSnapshot(updated);
        }
      } catch (reason) {
        if (current && measurementRun.current === run)
          setFailure(describeFailure(reason, action));
      } finally {
        if (current && measurementRun.current === run) setPending(false);
      }
    })();
    return () => {
      current = false;
    };
  }, [refresh]);

  async function keepWorktree(row: StorageRow) {
    // A measurement requested before this write might still return the old row.
    changingKeep.current = true;
    measurementRun.current += 1;
    try {
      const updated = await storageApi.keep(row.item.id, !row.keep);
      setSnapshot(updated);
      setAnnouncement(
        row.keep ? "Automatic cleanup enabled." : "Worktree kept.",
      );
      refreshStorage();
    } catch (reason) {
      setPending(false);
      setFailure(
        describeFailure(
          reason,
          row.keep ? "allow automatic cleanup" : "keep the worktree",
        ),
      );
    }
  }

  function refreshStorage() {
    setPending(true);
    setFailure(null);
    setRefresh((previous) => previous + 1);
  }

  function openReview(
    row: StorageRow | null,
    depth: StorageDepth = "everything",
  ) {
    setAnnouncement("");
    pendingAnnouncement.current = "";
    const key = row && storageItemKey(row.item);
    opener.current = key;
    const index = ordered.findIndex(
      (candidate) => storageItemKey(candidate.item) === key,
    );
    fallbacks.current =
      index < 0
        ? []
        : [
            ...ordered.slice(index + 1, visible),
            ...ordered.slice(0, index).reverse(),
          ].map((candidate) => storageItemKey(candidate.item));
    openingReview.current = row !== null;
    setDialog({
      key: ++dialogKey.current,
      open: true,
      rows: ordered,
      initial: row ? { item: row.item, depth } : null,
    });
  }

  function closeReview() {
    setDialog((previous) => previous && { ...previous, open: false });
  }

  function acceptResults(next: StorageSnapshot, outcomes: StorageOutcome[]) {
    measurementRun.current += 1;
    setSnapshot(next);
    const freed = outcomes.filter((outcome) => outcome.kind === "freed");
    const bytes = freed.reduce((sum, outcome) => sum + outcome.bytes, 0);
    if (freed.length)
      pendingAnnouncement.current = `${formatBytes(bytes)} freed.`;
    refreshStorage();
  }

  function returnFocus() {
    if (opener.current) {
      for (const key of [opener.current, ...fallbacks.current]) {
        const button = rowActions.current.get(key);
        if (button) return button;
      }
    }
    return free.current?.disabled
      ? heading.current
      : (free.current ?? heading.current);
  }

  async function showFolder(row: StorageRow) {
    setFailure(null);
    try {
      await storageApi.openFolder(row.item);
    } catch (reason) {
      setFailure(describeFailure(reason, "open the folder"));
    }
  }

  async function copyPath(row: StorageRow) {
    setFailure(null);
    try {
      await writeClipboard(row.path);
      setAnnouncement("Path copied.");
    } catch (reason) {
      setFailure(describeFailure(reason, "copy the folder path"));
    }
  }

  return (
    <SettingsSection
      title="Worktrees"
      caption={WORKTREES_CAPTION}
      className="worktree-section"
      headingRef={heading}
      focusTarget
      actions={
        <IconButton
          label="Refresh storage"
          disabled={pending}
          onClick={refreshStorage}
        >
          <DesktopIcon name="RefreshCw" />
        </IconButton>
      }
    >
      {snapshot && (
        <div className="storage-summary">
          <dl className="storage-totals">
            <div>
              <dt>Used on this computer</dt>
              <dd aria-label="Used on this computer">
                {snapshot.unmeasured > 0 && "≥ "}
                {formatBytes(snapshot.bytes)}
              </dd>
            </div>
            <div>
              <dt>Can be freed now</dt>
              <dd aria-label="Can be freed now">
                {formatBytes(snapshot.reclaimable_bytes)}
              </dd>
            </div>
          </dl>
          <Button
            ref={free}
            disabled={ordered.length === 0}
            onClick={() => openReview(null)}
          >
            Free up space…
          </Button>
        </div>
      )}
      {pending && !snapshot && <p role="status">Loading Storage…</p>}
      {ordered.length > 0 && (
        <div className="worktree-storage-scroll q-scroll">
          <table
            role="table"
            className="worktree-storage-table"
            aria-label="Worktrees and Chat folders"
          >
            <thead role="rowgroup">
              <tr role="row">
                <th role="columnheader" scope="col">
                  Folder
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
                    <DesktopIcon name="ArrowDown" size={14} /> Size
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
                      <DesktopIcon name="ArrowDown" size={14} /> Last file edit
                    </Button>
                  </div>
                </th>
              </tr>
            </thead>
            <tbody role="rowgroup">
              {ordered.slice(0, visible).map((row) => {
                const { blocker } = row;
                const key = storageItemKey(row.item);
                const unavailable =
                  blocker === "missing" ||
                  blocker === "moved" ||
                  blocker === "unverified" ||
                  blocker === "removed";
                let state = pending ? "Measuring…" : "Size unavailable";
                if (blocker) state = folderState[blocker];
                else if (row.keep) state = "Kept";
                else if (row.cleanup_at) {
                  const date = new Date(row.cleanup_at).toLocaleDateString(
                    undefined,
                    {
                      month: "long",
                      day: "numeric",
                    },
                  );
                  state = `Goes on ${date}`;
                } else if (row.measured_at) state = "Can be removed";
                return (
                  <tr key={key} role="row">
                    <th scope="row" role="rowheader">
                      <Tooltip content={row.path}>
                        <div className="worktree-storage-branch" tabIndex={0}>
                          <DesktopIcon
                            name={row.branch ? "GitBranch" : "FolderOpen"}
                            size={14}
                          />
                          <span>{row.owner}</span>
                        </div>
                      </Tooltip>
                      <div className="worktree-storage-label worktree-storage-caption">
                        {row.branch ?? "Chat folder"}
                      </div>
                      <div className="worktree-storage-label worktree-storage-caption">
                        {state}
                      </div>
                    </th>
                    <td role="cell">
                      {row.bytes === null || unavailable ? (
                        <span className="worktree-storage-muted">—</span>
                      ) : (
                        <Tooltip
                          content={`${row.bytes.toLocaleString()} bytes`}
                        >
                          <span tabIndex={0}>{formatBytes(row.bytes)}</span>
                        </Tooltip>
                      )}
                    </td>
                    <td role="cell">
                      <div className="worktree-storage-edit">
                        <DateValue edit={row.last_file_edit} />
                        <DropdownMenu>
                          <DropdownMenuTrigger asChild>
                            <IconButton
                              ref={(button) => {
                                if (button) rowActions.current.set(key, button);
                                else rowActions.current.delete(key);
                              }}
                              label={`Actions for ${row.owner}${row.branch ? ` · ${row.branch}` : ""}`}
                              tooltipLabel="Folder actions"
                              tooltipSide="top"
                            >
                              <DesktopIcon name="Ellipsis" />
                            </IconButton>
                          </DropdownMenuTrigger>
                          <DropdownMenuContent
                            align="end"
                            onCloseAutoFocus={(event) => {
                              if (openingReview.current) {
                                event.preventDefault();
                                openingReview.current = false;
                              } else if (changingKeep.current) {
                                event.preventDefault();
                                changingKeep.current = false;
                                rowActions.current.get(key)?.focus();
                              }
                            }}
                          >
                            <DropdownMenuItem
                              disabled={unavailable}
                              {...(unavailable && { reason: state })}
                              onSelect={() => void showFolder(row)}
                            >
                              <DesktopIcon name="FolderOpen" /> Open folder
                            </DropdownMenuItem>
                            <DropdownMenuItem
                              onSelect={() => void copyPath(row)}
                            >
                              <DesktopIcon name="Copy" /> Copy path
                            </DropdownMenuItem>
                            <DropdownMenuSeparator />
                            {row.item.kind === "worktree" && (
                              <>
                                <DropdownMenuItem
                                  onSelect={() => void keepWorktree(row)}
                                >
                                  {row.keep
                                    ? "Allow automatic cleanup"
                                    : "Keep"}
                                </DropdownMenuItem>
                                <DropdownMenuItem
                                  onSelect={() =>
                                    openReview(row, "build_files")
                                  }
                                >
                                  Remove build files
                                </DropdownMenuItem>
                              </>
                            )}
                            <DropdownMenuItem
                              variant="destructive"
                              onSelect={() => openReview(row)}
                            >
                              <DesktopIcon name="Trash2" /> Remove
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
      {ordered.length > visible && (
        <div className="storage-more">
          <Button
            variant="ghost"
            onClick={(event) => {
              setVisible((previous) => previous + pageSize);
              const next = ordered[visible];
              const previous = event.currentTarget;
              if (next)
                requestAnimationFrame(() =>
                  (
                    rowActions.current.get(storageItemKey(next.item)) ??
                    previous
                  ).focus(),
                );
            }}
          >
            Show more folders
          </Button>
        </div>
      )}
      {snapshot && ordered.length === 0 && (
        <EmptyState
          size="inline"
          description="No worktrees or Chat folders yet."
        />
      )}
      <p role="status" className="worktree-storage-caption">
        {announcement}
      </p>
      {dialog && (
        <WorktreeRemovalDialog
          key={dialog.key}
          rows={dialog.rows}
          initial={dialog.initial}
          open={dialog.open}
          onClose={closeReview}
          onExitComplete={() => {
            if (dialogKey.current !== dialog.key) return;
            setDialog((previous) => (previous?.open ? previous : null));
            setAnnouncement(pendingAnnouncement.current);
            pendingAnnouncement.current = "";
          }}
          onFreed={acceptResults}
          resolveReturnFocus={returnFocus}
        />
      )}
      {failure && <FailureAlert size="compact" failure={failure} />}
    </SettingsSection>
  );
}
