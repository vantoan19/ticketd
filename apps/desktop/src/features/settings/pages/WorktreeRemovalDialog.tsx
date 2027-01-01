import { useEffect, useRef, useState } from "react";
import { ChoiceTile, ChoiceTiles } from "@/components/ui/choice-tiles";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  storageApi,
  type StorageBlocker,
  type StorageDepth,
  type StorageItem,
  type StorageOutcome,
  type StorageReview,
  type StorageRow,
  type StorageSnapshot,
} from "@/lib/api/worktree-storage";
import { formatBytes } from "../settings-format";

const reasons: Record<StorageBlocker, string> = {
  active_use: "A Chat, Agent or Terminal is using this folder.",
  local_changes: "The folder has unsaved changes.",
  unverified: "Ticketd could not verify the original folder.",
  missing: "The original folder is missing.",
  moved: "The folder moved.",
  removed: "The folder was already removed.",
  partial_removal: "Files remain after Git removed the checkout registration.",
  detached_head: "The checkout is detached from its branch.",
  git_locked: "Git locked the checkout.",
  git_operation: "A Git operation is still in progress.",
  unsupported_submodule: "The folder contains a nested Git repository.",
  hidden_index_changes: "Git is skipping some tracked files.",
  filesystem_boundary:
    "The folder contains a mount or files Ticketd could not verify.",
  git_unavailable: "Git could not verify the checkout.",
  ignored_files: "Git cannot restore these ignored files.",
  no_build_files: "There are no build files to remove.",
};

export function storageItemKey(item: StorageItem) {
  return `${item.kind}:${item.id}`;
}

type Stage =
  | { kind: "select" }
  | { kind: "reviewing" }
  | { kind: "ready"; review: StorageReview }
  | { kind: "freeing"; review: StorageReview }
  | { kind: "result"; outcomes: StorageOutcome[] }
  | { kind: "error"; failure: FailureDescription };

export function WorktreeRemovalDialog({
  rows,
  initial,
  open,
  onClose,
  onExitComplete,
  onFreed,
  resolveReturnFocus,
}: {
  rows: StorageRow[];
  initial: { item: StorageItem; depth: StorageDepth } | null;
  open: boolean;
  onClose: () => void;
  onExitComplete: () => void;
  onFreed: (
    snapshot: StorageSnapshot,
    outcomes: StorageOutcome[],
    depth: StorageDepth,
  ) => void;
  resolveReturnFocus: () => HTMLElement | null;
}) {
  const [selected, setSelected] = useState(
    () => new Set(initial ? [storageItemKey(initial.item)] : []),
  );
  const [depth, setDepth] = useState<StorageDepth>(
    initial?.depth ?? "everything",
  );
  const [stage, setStage] = useState<Stage>(
    initial ? { kind: "reviewing" } : { kind: "select" },
  );
  const cancel = useRef<HTMLButtonElement>(null);
  const requests = useRef(0);
  const rowMap = new Map(rows.map((row) => [storageItemKey(row.item), row]));

  useEffect(() => {
    if (!initial || !open) return;
    let current = true;
    void storageApi.review([initial.item], initial.depth).then(
      (review) => {
        if (current) setStage({ kind: "ready", review });
      },
      (reason: unknown) => {
        if (current)
          setStage({
            kind: "error",
            failure: describeFailure(reason, "review Storage folders"),
          });
      },
    );
    return () => {
      current = false;
    };
  }, [initial, open]);

  useEffect(() => {
    if (!open || (stage.kind !== "ready" && stage.kind !== "result")) return;
    // Let the focus scope handle the previous stage's removed controls first.
    const frame = requestAnimationFrame(() => cancel.current?.focus());
    return () => cancelAnimationFrame(frame);
  }, [open, stage.kind]);

  async function reviewSelection() {
    const request = ++requests.current;
    const items = rows
      .filter((row) => selected.has(storageItemKey(row.item)))
      .map((row) => row.item);
    setStage({ kind: "reviewing" });
    try {
      const review = await storageApi.review(items, depth);
      if (request === requests.current) setStage({ kind: "ready", review });
    } catch (reason) {
      if (request === requests.current)
        setStage({
          kind: "error",
          failure: describeFailure(reason, "review Storage folders"),
        });
    }
  }

  async function submit() {
    if (stage.kind === "select" || stage.kind === "error") {
      await reviewSelection();
      return;
    }
    if (
      stage.kind !== "ready" ||
      !stage.review.entries.some((entry) => entry.fingerprint)
    )
      return;
    const { review } = stage;
    setStage({ kind: "freeing", review });
    try {
      const result = await storageApi.free(review);
      onFreed(result.snapshot, result.outcomes, review.depth);
      if (result.outcomes.every((outcome) => outcome.kind === "freed")) {
        onClose();
      } else {
        setStage({ kind: "result", outcomes: result.outcomes });
      }
    } catch (reason) {
      setStage({
        kind: "error",
        failure: describeFailure(reason, "free Storage space"),
      });
    }
  }

  const review =
    stage.kind === "ready" || stage.kind === "freeing" ? stage.review : null;
  const removable = review?.entries.filter((entry) => entry.fingerprint) ?? [];
  const selecting = stage.kind === "select";
  const confirming = removable.length > 0;
  const freeingFolders = removable.some(
    (entry) => entry.removal_depth === "everything",
  );
  const trimming = removable.some(
    (entry) => entry.removal_depth === "build_files",
  );
  const finished =
    stage.kind === "result" || (stage.kind === "ready" && !confirming);

  return (
    <DialogShell
      open={open}
      onOpenChange={(next) => {
        if (!next) {
          requests.current += 1;
          onClose();
        }
      }}
      onExitComplete={onExitComplete}
      title={
        selecting
          ? "Free up space"
          : stage.kind === "result"
            ? "Storage updated"
            : depth === "build_files"
              ? "Review build file removal"
              : "Review folder removal"
      }
      description={selecting ? "Choose which folders to review." : undefined}
      size="md"
      primaryLabel={
        selecting
          ? "Review selected"
          : confirming
            ? freeingFolders
              ? trimming
                ? "Free up space"
                : "Remove folders"
              : "Remove build files"
            : stage.kind === "error"
              ? "Review again"
              : null
      }
      primaryVariant={confirming ? "destructive" : "default"}
      primaryIcon={
        confirming ? <DesktopIcon name="Trash2" size={14} /> : undefined
      }
      blockedReason={
        selecting && selected.size === 0 ? "Choose at least one folder." : null
      }
      cancelLabel={finished ? "Close" : "Cancel"}
      showClose={!finished}
      cancelRef={cancel}
      initialFocus={initial ? "cancel" : "first"}
      resolveReturnFocus={resolveReturnFocus}
      onSubmit={() => void submit()}
      busy={stage.kind === "freeing"}
      error={
        stage.kind === "error" ? (
          <FailureAlert size="compact" failure={stage.failure} />
        ) : undefined
      }
    >
      {selecting && (
        <div className="storage-removal-picker">
          <ChoiceTiles
            aria-label="What to remove"
            value={depth}
            onValueChange={(value) =>
              setDepth(value === "build_files" ? value : "everything")
            }
          >
            <ChoiceTile
              value="everything"
              title="Everything"
              description="The folder is removed. Git keeps its branch."
            />
            <ChoiceTile
              value="build_files"
              title="Build files only"
              description="Remove folders Git ignores, such as node_modules."
            />
          </ChoiceTiles>
          <fieldset className="storage-removal-options">
            <legend>Folders</legend>
            {rows.map((row) => {
              const key = storageItemKey(row.item);
              return (
                <label key={key} className="storage-removal-option">
                  <input
                    type="checkbox"
                    checked={selected.has(key)}
                    onChange={(event) => {
                      const checked = event.currentTarget.checked;
                      setSelected((previous) => {
                        const next = new Set(previous);
                        if (checked) next.add(key);
                        else next.delete(key);
                        return next;
                      });
                    }}
                  />
                  <span>
                    <span>{row.owner}</span>
                    {row.branch && <small>{row.branch}</small>}
                  </span>
                  {row.bytes !== null && (
                    <span className="text-muted-foreground">
                      {formatBytes(row.bytes)}
                    </span>
                  )}
                </label>
              );
            })}
          </fieldset>
        </div>
      )}
      {stage.kind === "reviewing" && <p role="status">Checking folders…</p>}
      {review && (
        <div className="storage-removal-review">
          <p role="status">
            {removable.length > 0
              ? `${formatBytes(removable.reduce((sum, entry) => sum + (entry.bytes ?? 0), 0))} can be freed.`
              : "No selected folders can be removed."}
          </p>
          <ul>
            {review.entries.map((entry) => {
              const key = storageItemKey(entry.item);
              const row = rowMap.get(key);
              return (
                <li key={key}>
                  <strong>{row?.owner ?? "Folder"}</strong>
                  {entry.removal_depth === "build_files" && (
                    <p>Build files will be removed.</p>
                  )}
                  {entry.removal_depth === "everything" && (
                    <p>
                      {row?.branch
                        ? "Folder will be removed. Branch kept."
                        : "Chat folder will be removed."}
                    </p>
                  )}
                  {entry.blocker && (
                    <p>
                      {entry.removal_depth === "build_files"
                        ? "Folder stays."
                        : "Stays."}{" "}
                      {reasons[entry.blocker]}
                    </p>
                  )}
                  {entry.removed_paths.length > 0 && (
                    <ul>
                      {entry.removed_paths.map((path) => (
                        <li key={path}>
                          <code>{path}</code>
                        </li>
                      ))}
                    </ul>
                  )}
                  {entry.kept_paths.length > 0 && (
                    <div>
                      <p>Ignored files stay</p>
                      <ul>
                        {entry.kept_paths.map((path) => (
                          <li key={path}>
                            <code>{path}</code>
                          </li>
                        ))}
                      </ul>
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        </div>
      )}
      {stage.kind === "result" && (
        <div className="storage-removal-review">
          <p role="status">{`${formatBytes(
            stage.outcomes.reduce(
              (total, outcome) =>
                total + (outcome.kind === "freed" ? outcome.bytes : 0),
              0,
            ),
          )} freed.`}</p>
          <ul>
            {stage.outcomes.map((outcome) => {
              const key = storageItemKey(outcome.item);
              return (
                <li key={key}>
                  <strong>{rowMap.get(key)?.owner ?? "Folder"}</strong>
                  <p>
                    {outcome.kind === "freed"
                      ? `${formatBytes(outcome.bytes)} freed.`
                      : outcome.kind === "stayed"
                        ? `Stayed. ${reasons[outcome.blocker]}`
                        : outcome.kind === "review_again"
                          ? "Stayed. The folder changed after review."
                          : "Removal could not finish. Review the folder again."}
                  </p>
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </DialogShell>
  );
}
