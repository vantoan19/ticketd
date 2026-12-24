import { Fragment, useEffect, useEffectEvent, useState } from "react";
import { RefreshCw, Trash2 } from "@/features/settings/icons";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  worktreeStorage,
  type StorageWorktree,
  type WorktreeRemovalPreview,
  type WorktreeRunningTerminal,
} from "@/lib/api/worktree-storage";
import { withoutVerbatim } from "@/lib/paths";
import { worktreeName } from "@/lib/worktree-name";
import { formatBytes } from "../settings-format";

function runningTerminalsTitle(count: number): string {
  return count === 1
    ? "1 terminal is running in this folder"
    : `${count} terminals are running in this folder`;
}

function runningTerminalsDescription(
  terminals: readonly WorktreeRunningTerminal[],
): string {
  const names = terminals.map(
    (terminal) =>
      terminal.title.trim() || terminal.shell_name.trim() || "Terminal",
  );
  if (names.length === 1) {
    return `Removing the worktree closes ${names[0]}.`;
  }
  if (names.length === 2) {
    return `Removing the worktree closes ${names[0]} and ${names[1]}.`;
  }
  if (names.length === 3) {
    return `Removing the worktree closes ${names[0]}, ${names[1]}, and ${names[2]}.`;
  }
  const shown = names.slice(0, 3).join(", ");
  const rest = names.length - 3;
  return `Removing the worktree closes ${shown}, and ${rest === 1 ? "1 other" : `${rest} others`}.`;
}

type Review =
  | { kind: "loading" }
  | { kind: "preview" | "removing" | "stale"; preview: WorktreeRemovalPreview }
  | {
      kind: "failed" | "partial";
      failure: FailureDescription;
      preview: WorktreeRemovalPreview | null;
    };

const blockerText: Record<
  NonNullable<WorktreeRemovalPreview["blocker"]>,
  string
> = {
  active_use:
    "A Chat or Automation is using this worktree. Stop it and wait for its process to exit.",
  local_changes:
    "Commit or move the local changes and untracked files before removing this worktree.",
  unverified:
    "Ticketd could not verify that this is the original checkout. Check the folder and its Git registration.",
  missing: "The original folder is missing. Restore it to review removal.",
  moved:
    "The checkout moved. Restore it to its original folder to review removal.",
  removed: "This checkout has already been removed.",
  partial_removal:
    "Git removed the checkout registration. Review the remaining files, move the folder to a safe location, then check again.",
  detached_head:
    "Git has a detached HEAD. Check out a local branch to keep the commits before removing the worktree.",
  git_locked:
    "Git has locked this worktree or its metadata. Check the lock and try again when it is safe to unlock.",
  git_operation:
    "Finish or abort the Git operation before removing this worktree.",
  unsupported_submodule:
    "This worktree contains a submodule or nested Git repository. Ticketd can’t verify safe removal.",
  hidden_index_changes:
    "Git is skipping some tracked files. Clear the index flags or sparse checkout setting and review again.",
  filesystem_boundary:
    "Ticketd could not verify every file in this folder. Check for mounted folders, junctions, or unreadable files.",
  git_unavailable:
    "Git could not verify the worktree state. Check that Git is available and the checkout is readable.",
};

export function WorktreeRemovalDialog({
  worktree,
  open,
  onClose,
  onRemoved,
  resolveReturnFocus,
}: {
  worktree: StorageWorktree;
  open: boolean;
  onClose: () => void;
  onRemoved: (branch: string) => void;
  resolveReturnFocus: () => HTMLElement | null;
}) {
  const [state, setState] = useState<Review>({ kind: "loading" });
  const [review, setReview] = useState(0);
  const [acknowledged, setAcknowledged] = useState(false);
  const notifyRemoved = useEffectEvent(onRemoved);
  const id = worktree.id;

  useEffect(() => {
    if (!open) return;
    let current = true;
    void worktreeStorage.previewRemoval(id).then(
      (preview) => {
        if (!current) return;
        if (preview.blocker === "removed" && preview.branch) {
          notifyRemoved(preview.branch);
        } else {
          setState({ kind: "preview", preview });
        }
      },
      (reason: unknown) => {
        if (current)
          setState({
            kind: "failed",
            failure: describeFailure(reason, "review worktree removal"),
            preview: null,
          });
      },
    );
    return () => {
      current = false;
    };
  }, [id, open, review]);

  const preview = state.kind === "loading" ? null : state.preview;
  const blocker = preview?.blocker ?? null;
  const ignored =
    state.kind === "preview" || state.kind === "removing"
      ? state.preview.ignored_paths
      : [];
  const blocked = state.kind === "preview" && blocker !== null;
  const partial = state.kind === "partial" || blocker === "partial_removal";
  const retry = state.kind === "stale" || state.kind === "failed" || partial;
  const ready = state.kind === "preview" && !!preview?.review && !blocker;
  const canDelete = ready || state.kind === "removing";

  function reload() {
    setAcknowledged(false);
    setState({ kind: "loading" });
    setReview((count) => count + 1);
  }

  async function submit() {
    if (retry) {
      reload();
      return;
    }
    if (!ready || !preview?.review || (ignored.length > 0 && !acknowledged))
      return;
    setState({ kind: "removing", preview });
    try {
      const result = await worktreeStorage.remove(
        id,
        preview.review,
        acknowledged,
        preview.running_terminals.length > 0,
      );
      setAcknowledged(false);
      switch (result.kind) {
        case "removed":
          onRemoved(result.branch);
          break;
        case "review_again":
          setState({ kind: "stale", preview });
          break;
        case "git_refused":
          setState({
            kind: "failed",
            preview,
            failure: {
              code: "failed",
              title: "Couldn’t remove the worktree",
              sentence:
                "Git refused removal. Check the folder and Git state, then review again.",
              details: result.details,
              action: "retry",
            },
          });
          break;
        case "partial_removal":
          setState({
            kind: "partial",
            preview: { ...preview, clean: null, size_bytes: null },
            failure: {
              code: "failed",
              title: "Files remain in the checkout folder",
              sentence: blockerText.partial_removal,
              details: result.details,
              action: "retry",
            },
          });
      }
    } catch (reason) {
      setAcknowledged(false);
      setState({
        kind: "failed",
        preview,
        failure: describeFailure(reason, "remove the worktree"),
      });
    }
  }

  const branch = preview?.branch ?? worktree.branch;
  const name = worktreeName(branch);
  const currentPreview =
    state.kind === "preview" || state.kind === "removing"
      ? state.preview
      : null;
  const path = withoutVerbatim(preview?.path ?? worktree.path);
  const pathParts = path.split(/(?<=[\\/])/);
  let blockedReason: string | null = null;
  if (state.kind === "removing") blockedReason = "Removing the checkout…";
  else if (ready && ignored.length > 0 && !acknowledged) {
    blockedReason = "Acknowledge deletion of the ignored files.";
  } else if (state.kind === "preview" && blocker === null && !ready) {
    blockedReason = "Review the checkout again.";
  }

  return (
    <DialogShell
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      size="sm"
      title={blocked ? `Can’t remove ${name}` : `Remove ${name}?`}
      {...(canDelete && {
        description:
          "This deletes the local checkout folder. Stop any other programs using the folder first.",
      })}
      primaryLabel={
        partial
          ? "Check folder again"
          : retry
            ? "Review again"
            : ready || state.kind === "removing"
              ? "Remove worktree"
              : null
      }
      primaryIcon={partial || retry ? <RefreshCw /> : <Trash2 />}
      primaryVariant={retry ? "default" : "destructive"}
      blockedReason={blockedReason}
      cancelLabel={blocked ? "Close" : "Cancel"}
      initialFocus="cancel"
      showClose={!blocked}
      busy={state.kind === "removing"}
      onSubmit={() => void submit()}
      resolveReturnFocus={resolveReturnFocus}
    >
      {state.kind === "loading" && (
        <p role="status" className="text-sm text-muted-foreground">
          Reviewing the checkout…
        </p>
      )}
      {state.kind === "stale" && (
        <Alert presentation="callout">
          <AlertDescription>
            The checkout changed. Review the current files before removing it.
          </AlertDescription>
        </Alert>
      )}
      {(state.kind === "failed" || state.kind === "partial") && (
        <FailureAlert failure={state.failure} />
      )}
      {blocker && (
        <Alert presentation="callout">
          <AlertDescription>{blockerText[blocker]}</AlertDescription>
        </Alert>
      )}
      {currentPreview &&
        !blocker &&
        currentPreview.running_terminals.length > 0 && (
          <Alert presentation="callout">
            <AlertTitle>
              {runningTerminalsTitle(currentPreview.running_terminals.length)}
            </AlertTitle>
            <AlertDescription>
              {runningTerminalsDescription(currentPreview.running_terminals)}
            </AlertDescription>
          </Alert>
        )}
      <dl className="worktree-removal-details text-sm">
        <dt>Project</dt>
        <dd>{worktree.project_name ?? "—"}</dd>
        <dt>Folder</dt>
        <dd>
          <code>
            {pathParts.map((part, index) => (
              <Fragment key={index}>
                {index > 0 && <wbr />}
                {part}
              </Fragment>
            ))}
          </code>
        </dd>
        <dt>
          {!preview?.branch
            ? "Recorded branch"
            : canDelete
              ? "Branch kept"
              : "Branch"}
        </dt>
        <dd>
          <code>{branch}</code>
        </dd>
        <dt>Size</dt>
        <dd>
          {currentPreview?.size_bytes != null
            ? formatBytes(
                currentPreview.size_bytes,
                currentPreview.size_bytes >= 1024 ** 3 ? 2 : undefined,
              )
            : "—"}
        </dd>
        <dt>Git status</dt>
        <dd>
          {currentPreview?.clean === true
            ? "Clean working tree"
            : currentPreview?.clean === false
              ? "Local changes"
              : "—"}
        </dd>
        {!!preview?.related_chats.length && (
          <>
            <dt>Related Chats</dt>
            <dd>
              <ul>
                {preview.related_chats.map((chat, index) => (
                  <li key={`${index}-${chat}`}>{chat}</li>
                ))}
              </ul>
            </dd>
          </>
        )}
      </dl>
      {ignored.length > 0 && (
        <div className="mt-2 grid gap-2 border-t border-border pt-4">
          <p className="text-sm font-medium">
            {canDelete ? "Ignored files will be deleted" : "Ignored files"}
          </p>
          <ul className="flex flex-wrap gap-x-4 gap-y-1 text-sm text-muted-foreground">
            {ignored.map((path) => (
              <li key={path} className="min-w-0 wrap-anywhere">
                <code>{path}</code>
              </li>
            ))}
          </ul>
          {canDelete && (
            <label className="flex items-center gap-2 text-sm">
              <input
                type="checkbox"
                checked={acknowledged}
                disabled={state.kind === "removing"}
                onChange={(event) =>
                  setAcknowledged(event.currentTarget.checked)
                }
              />
              Delete these ignored files
            </label>
          )}
        </div>
      )}
    </DialogShell>
  );
}
