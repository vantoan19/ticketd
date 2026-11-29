import { useEffect, useState } from "react";
import { ArrowDown, Copy, Ellipsis, FolderOpen, RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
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
  worktreeStorage,
  type StorageMeasurement,
  type StorageWorktree,
} from "@/lib/api/worktree-storage";
import { SettingsSection } from "../layout/SettingsSection";
import { formatBytes, lineFailure } from "../settings-format";
import "./worktree-storage.css";

type Sort = "size" | "last_edit";
type Reading = {
  worktree: StorageWorktree;
  measurement?: StorageMeasurement | null;
  previous?: StorageMeasurement;
};
const lastCompleted = new Map<
  string,
  { path: string; measurement: StorageMeasurement }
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
    stale: measurement !== undefined && (oldSize != null || oldEdit != null),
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
      <time dateTime={edit}>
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

function rowStatus(reading: Reading, pending: boolean) {
  switch (reading.worktree.availability) {
    case "moved":
      return "Folder moved";
    case "unverified":
      return "Folder unverified";
    case "missing":
      return "Folder unavailable";
    case "available":
      if (reading.measurement === null) return "Folder unavailable";
      if (pending || reading.measurement === undefined) return null;
      if (values(reading).stale) return "Previous reading";
      if (reading.measurement.size_bytes === null)
        return "Measurement unavailable";
      if (!reading.measurement.size_complete) return "Partial measurement";
      if (!reading.measurement.edit_complete) return "Edit time unavailable";
      return null;
  }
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

  useEffect(() => {
    let current = true;
    void worktreeStorage
      .list()
      .then(async (worktrees) => {
        if (!current) return;
        const rows = worktrees.map((worktree): Reading => {
          const cached = lastCompleted.get(worktree.id);
          return {
            worktree,
            ...(cached?.path === worktree.path && {
              previous: cached.measurement,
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
          rows.map((row) => {
            const { id, path } = row.worktree;
            if (!byId.has(id)) return row;
            const measurement = byId.get(id) ?? null;
            if (measurement?.size_complete && measurement.edit_complete)
              lastCompleted.set(id, { path, measurement });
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

  return (
    <SettingsSection
      title="Worktrees"
      caption="Created by ticketd on this computer."
      actions={
        <IconButton
          label="Refresh worktrees"
          disabled={pending}
          onClick={refreshStorage}
        >
          <RefreshCw aria-hidden="true" />
        </IconButton>
      }
    >
      <div role="status" className="worktree-storage-caption">
        {pending ? "Measuring worktrees…" : copied ? "Path copied." : ""}
      </div>
      {readings.length > 0 && (
        <div className="worktree-storage-scroll">
          <table className="worktree-storage-table" aria-label="Worktrees">
            <thead>
              <tr>
                <th scope="col">Worktree</th>
                <th
                  scope="col"
                  aria-sort={sort === "size" ? "descending" : undefined}
                >
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    onClick={() => setSort("size")}
                  >
                    {sort === "size" && <ArrowDown aria-hidden="true" />}
                    Size
                  </Button>
                </th>
                <th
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
                      {sort === "last_edit" && <ArrowDown aria-hidden="true" />}
                      Last file edit
                    </Button>
                  </div>
                </th>
              </tr>
            </thead>
            <tbody>
              {sortRows(readings, sort).map((reading) => {
                const { worktree } = reading;
                const { bytes, edit, partial } = values(reading);
                const status = [
                  worktree.project_name,
                  worktree.project_archived ? "Archived" : null,
                  rowStatus(reading, pending),
                ]
                  .filter(Boolean)
                  .join(" · ");
                return (
                  <tr key={worktree.id}>
                    <th scope="row">
                      <Tooltip content={worktree.path}>
                        <div className="worktree-storage-truncate">
                          {worktree.branch}
                        </div>
                      </Tooltip>
                      {status && (
                        <Tooltip content={status} overflowOnly>
                          <div className="worktree-storage-truncate worktree-storage-caption">
                            {status}
                          </div>
                        </Tooltip>
                      )}
                    </th>
                    <td>
                      {bytes === null ? (
                        <span className="worktree-storage-muted">—</span>
                      ) : (
                        <Tooltip content={`${bytes.toLocaleString()} bytes`}>
                          <span>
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
                    <td>
                      <div className="worktree-storage-edit">
                        <DateValue edit={edit} />
                        <DropdownMenu>
                          <DropdownMenuTrigger asChild>
                            <IconButton
                              label={`Actions for ${worktree.branch}`}
                              tooltipLabel="Worktree actions"
                              tooltipSide="top"
                            >
                              <Ellipsis aria-hidden="true" />
                            </IconButton>
                          </DropdownMenuTrigger>
                          <DropdownMenuContent align="end">
                            <DropdownMenuGroup>
                              <DropdownMenuItem
                                disabled={
                                  worktree.availability !== "available" ||
                                  reading.measurement === null
                                }
                                onSelect={() => void openFolder(worktree.id)}
                              >
                                <FolderOpen aria-hidden="true" />
                                Open folder
                              </DropdownMenuItem>
                              <DropdownMenuItem
                                onSelect={() => void copyPath(worktree.path)}
                              >
                                <Copy aria-hidden="true" />
                                Copy path
                              </DropdownMenuItem>
                            </DropdownMenuGroup>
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
      {!pending && !failure && readings.length === 0 && (
        <EmptyState size="inline" description="No worktrees yet." />
      )}
      {failure && <FailureAlert size="compact" failure={failure} />}
      {actionFailure && <FailureAlert size="compact" failure={actionFailure} />}
    </SettingsSection>
  );
}
