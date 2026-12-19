import { useEffect, useId, useRef, useState, type RefObject } from "react";
import { RadioGroup } from "radix-ui";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { useDialogPresence } from "@/components/ui/use-dialog-presence";
import {
  attachments,
  type DuplicateAttachmentGroup,
} from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { compactAgo, plural } from "@/lib/format";
import { matchesShortcut } from "@/lib/shortcuts";
import { AttachmentThumbnail } from "./AttachmentThumbnail";
import { fileType } from "./file-words";
import { formatSize } from "./format-size";
import "./duplicate-attachment-dialog.css";

const GROUPS_SHOWN = 5;
const FILES_SHOWN = 4;

function dismissedGroups(storageKey: string): string[] {
  try {
    const stored: unknown = JSON.parse(
      localStorage.getItem(storageKey) ?? "[]",
    );
    return Array.isArray(stored)
      ? stored.filter((entry): entry is string => typeof entry === "string")
      : [];
  } catch {
    return [];
  }
}

export function DuplicateAttachmentDialog({
  onClose,
  onMerged,
  returnFocus,
}: {
  onClose: () => void;
  onMerged: () => void;
  returnFocus?: RefObject<HTMLElement | null>;
}) {
  const presence = useDialogPresence(onClose);
  const [attempt, setAttempt] = useState(0);
  const [review, setReview] = useState<{
    attempt: number;
    candidates: DuplicateAttachmentGroup[];
    storageKey: string;
    dismissed: string[];
  }>();
  const [loadError, setLoadError] = useState<FailureDescription>();
  const [error, setError] = useState<FailureDescription>();
  const [success, setSuccess] = useState<string>();
  const [groupKey, setGroupKey] = useState<string>();
  const [selected, setSelected] = useState<{ group: string; id: string }>();
  const [showAllGroups, setShowAllGroups] = useState(false);
  const [showFilesFor, setShowFilesFor] = useState<string>();
  const [busy, setBusy] = useState(false);
  const submitting = useRef(false);
  const request = useRef<{ snapshot: string; target: string; id: string }>(
    undefined,
  );
  const groupTitle = useId();

  useEffect(() => {
    let current = true;
    void Promise.all([
      attachments.workspaceId(),
      attachments.duplicateGroups(),
    ]).then(
      ([workspace, candidates]) => {
        if (!current) return;
        const storageKey = "ticketd.dismissed-duplicate-groups." + workspace;
        setReview({
          attempt,
          candidates,
          storageKey,
          dismissed: dismissedGroups(storageKey),
        });
        setLoadError(undefined);
      },
      (reason: unknown) => {
        if (current)
          setLoadError(describeFailure(reason, "find duplicate files"));
      },
    );
    return () => {
      current = false;
    };
  }, [attempt]);

  const ready = review?.attempt === attempt;
  const groups = ready
    ? review.candidates.filter((item) => !review.dismissed.includes(item.key))
    : [];
  const group = groups.find((item) => item.key === groupKey) ?? groups[0];
  const target =
    group?.files.find(
      (item) =>
        item.available &&
        selected?.group === group.key &&
        selected.id === item.attachment.id,
    )?.attachment ?? group?.files.find((item) => item.available)?.attachment;
  const allAvailable = group?.files.every((item) => item.available);
  const visibleGroups = showAllGroups ? groups : groups.slice(0, GROUPS_SHOWN);
  const visibleFiles =
    showFilesFor === group?.key
      ? group?.files
      : group?.files.slice(0, FILES_SHOWN);
  const count = (group?.files.length ?? 1) - 1;

  function reload() {
    setError(undefined);
    setLoadError(undefined);
    setAttempt((previous) => previous + 1);
  }

  function dismiss() {
    if (!review || !group || submitting.current) return;
    const dismissed = [...review.dismissed, group.key];
    setReview({ ...review, dismissed });
    setError(undefined);
    try {
      localStorage.setItem(review.storageKey, JSON.stringify(dismissed));
    } catch {
      // The group remains dismissed for this open review if storage is unavailable.
    }
  }

  async function merge() {
    if (!group || !target || !allAvailable || submitting.current) return;
    submitting.current = true;
    setSuccess(undefined);
    setBusy(true);
    setError(undefined);
    if (
      request.current?.snapshot !== group.snapshot ||
      request.current.target !== target.id
    ) {
      request.current = {
        snapshot: group.snapshot,
        target: target.id,
        id: crypto.randomUUID(),
      };
    }
    try {
      await attachments.mergeDuplicateGroup(
        group.snapshot,
        target.id,
        request.current.id,
      );
      request.current = undefined;
      setSuccess(
        "Merged " + plural(count, "file") + " into " + target.display_name,
      );
      onMerged();
      reload();
    } catch (reason) {
      setError(describeFailure(reason, "merge the files"));
    } finally {
      setBusy(false);
      submitting.current = false;
    }
  }

  return (
    <DialogShell
      {...presence.dialog}
      title="Possible duplicates"
      {...(groups.length > 0 && {
        description:
          plural(groups.length, "group") +
          (groups.length === 1 ? " of files shares" : " of files share") +
          " a name. Nothing merges until you confirm.",
      })}
      size="lg"
      {...(returnFocus && { returnFocus })}
      primaryLabel={group ? "Merge" : null}
      submitShortcut
      busy={busy}
      preventDismiss={busy}
      blockedReason={
        busy
          ? "Merging…"
          : group && !allAvailable
            ? "Every file must be available to merge."
            : null
      }
      footerNote={
        group && target
          ? count === 1
            ? `1 file becomes an older version of ${target.display_name}`
            : `${count} files become older versions of ${target.display_name}`
          : undefined
      }
      onSubmit={() => void merge()}
      error={
        error && (
          <div className="flex flex-col items-start gap-2">
            <FailureAlert size="compact" failure={error} />
            <Button
              type="button"
              variant="ghost"
              size="compact"
              onClick={reload}
            >
              Refresh groups
            </Button>
          </div>
        )
      }
    >
      <p
        role="status"
        className={
          success
            ? "duplicate-attachment-status text-sm text-muted-foreground"
            : "duplicate-attachment-status sr-only"
        }
      >
        {success}
      </p>
      {loadError ? (
        <div className="flex flex-col items-start gap-2">
          <FailureAlert failure={loadError} />
          <Button type="button" size="compact" onClick={reload}>
            Retry
          </Button>
        </div>
      ) : !ready ? (
        <p role="status" className="text-sm text-muted-foreground">
          Finding possible duplicates…
        </p>
      ) : !group ? (
        <p role="status" className="text-sm text-muted-foreground">
          No possible duplicates.
        </p>
      ) : (
        <div className="duplicate-attachment-layout">
          <nav
            aria-label="Duplicate groups"
            className="duplicate-attachment-groups q-scroll flex min-w-0 flex-col gap-0.5 overflow-y-auto"
          >
            {visibleGroups.map((item) => (
              <Button
                key={item.key}
                type="button"
                variant={item.key === group.key ? "secondary" : "ghost"}
                size="compact-wrap"
                className="min-h-13 min-w-0 justify-start text-start"
                aria-current={item.key === group.key}
                disabled={busy}
                onClick={() => {
                  setGroupKey(item.key);
                  setError(undefined);
                }}
              >
                <span className="flex min-w-0 flex-col gap-0.5">
                  <span className="truncate">{item.filename}</span>
                  <span className="text-xs text-muted-foreground">
                    {plural(item.files.length, "file")} ·{" "}
                    {item.ticket_count > 0
                      ? plural(item.ticket_count, "ticket")
                      : plural(item.plan_count, "plan")}
                  </span>
                </span>
              </Button>
            ))}
            {!showAllGroups && groups.length > GROUPS_SHOWN && (
              <div className="flex justify-center pt-2">
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  disabled={busy}
                  onClick={() => setShowAllGroups(true)}
                >
                  Show {groups.length - GROUPS_SHOWN} more
                </Button>
              </div>
            )}
          </nav>
          <section
            aria-labelledby={groupTitle}
            className="duplicate-attachment-candidates flex min-w-0 flex-col gap-3"
          >
            <div className="flex flex-wrap items-start justify-between gap-x-3 gap-y-1">
              <div className="min-w-0">
                <h3
                  id={groupTitle}
                  className="wrap-break-word text-sm font-medium"
                >
                  {group.filename}
                </h3>
                <p className="text-xs text-muted-foreground">
                  Choose the file to keep. The others become its older versions.
                </p>
              </div>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                disabled={busy}
                onClick={dismiss}
              >
                Not duplicates
              </Button>
            </div>
            <RadioGroup.Root
              aria-label="File to keep"
              orientation="vertical"
              value={target?.id ?? ""}
              onKeyDownCapture={(event) => {
                // Radix reserves Enter on radios. Keep the form shortcut available from a target row.
                if (
                  event.nativeEvent.isComposing ||
                  event.keyCode === 229 ||
                  !matchesShortcut(event.nativeEvent, "dialog-submit-form")
                )
                  return;
                event.preventDefault();
                event.stopPropagation();
                if (!event.repeat) void merge();
              }}
              onValueChange={(id) => {
                setSelected({ group: group.key, id });
                setError(undefined);
              }}
              disabled={busy}
              className="q-scroll flex min-h-0 min-w-0 flex-col gap-0.5 overflow-y-auto"
            >
              {visibleFiles?.map(({ attachment, owner_label, available }) => (
                <Button
                  key={attachment.id}
                  asChild
                  variant={target?.id === attachment.id ? "secondary" : "ghost"}
                  size="compact-wrap"
                  className="min-h-14 min-w-0 justify-start text-start"
                >
                  <RadioGroup.Item
                    value={attachment.id}
                    disabled={!available}
                    className="duplicate-attachment-option"
                  >
                    <span
                      aria-hidden="true"
                      className="duplicate-attachment-radio size-4 shrink-0 rounded-full"
                    />
                    <AttachmentThumbnail
                      file={attachment}
                      storage={{ available, current: true }}
                      size="row"
                    />
                    <span className="flex min-w-0 flex-1 flex-col gap-0">
                      <span className="truncate">
                        {attachment.display_name}
                      </span>
                      <span className="whitespace-normal wrap-break-word text-xs text-muted-foreground">
                        {owner_label} ·{" "}
                        {fileType(attachment.original_filename).word} ·{" "}
                        {formatSize(attachment.size_bytes)}
                        {!available && " · Unavailable"}
                      </span>
                    </span>
                    {attachment.added_at && (
                      <time
                        dateTime={attachment.added_at}
                        className="min-w-7 shrink-0 self-end text-right text-xs text-muted-foreground tabular-nums"
                      >
                        {compactAgo(attachment.added_at)}
                      </time>
                    )}
                  </RadioGroup.Item>
                </Button>
              ))}
            </RadioGroup.Root>
            {showFilesFor !== group.key && group.files.length > FILES_SHOWN && (
              <div className="flex justify-center">
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  disabled={busy}
                  onClick={() => setShowFilesFor(group.key)}
                >
                  Show {group.files.length - FILES_SHOWN} more
                </Button>
              </div>
            )}
          </section>
        </div>
      )}
    </DialogShell>
  );
}
