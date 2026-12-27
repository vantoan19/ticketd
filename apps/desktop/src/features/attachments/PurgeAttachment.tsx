import { useEffect, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  attachments,
  type Attachment,
  type AttachmentCleanupReview,
} from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { usageContext } from "./usage-context";
import "./file-dialog.css";

/**
 * Delete a quarantined file permanently (shell AT-15, P7): DialogShell sm
 * with a question title, one sentence, Cancel first and a destructive
 * "Delete permanently". When something still protects the file, the reason
 * shows and there is nothing to confirm. A pending deletion asks to finish.
 */
export function PurgeAttachment({
  file,
  onClose,
  onChanged,
  onPurged,
}: {
  file: Attachment;
  onClose: () => void;
  onChanged: () => void;
  onPurged?: () => void;
}) {
  const [review, setReview] = useState<AttachmentCleanupReview | null>(null);
  const [reviewAttempt, setReviewAttempt] = useState(0);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<FailureDescription | null>(null);
  const pending = (review?.attachment ?? file).purge_state === "pending";
  useEffect(() => {
    let current = true;
    void attachments
      .cleanupReview(file.id)
      .then((value) => {
        if (current) setReview(value);
      })
      .catch((reason: unknown) => {
        if (current)
          setError(describeFailure(reason, "check what uses the file"));
      });
    return () => {
      current = false;
    };
  }, [file.id, reviewAttempt]);
  async function purge() {
    if (!review?.purge_eligible) return;
    setBusy(true);
    setError(null);
    try {
      await attachments.purge(file.id);
      onPurged?.();
      onClose();
    } catch (reason) {
      try {
        setReview(await attachments.cleanupReview(file.id));
      } catch {
        setReview(null);
      }
      setError(describeFailure(reason, "delete the file"));
    } finally {
      setBusy(false);
      onChanged();
    }
  }
  const retained = review !== null && !review.purge_eligible;
  const retainedReason = retained
    ? review.usage.protections.length
      ? usageContext(review.usage)
      : review.reason
    : null;
  return (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      size="sm"
      title={
        retained
          ? `${file.display_name} is still in use`
          : pending
            ? `Finish deleting ${file.display_name}?`
            : `Delete ${file.display_name} permanently?`
      }
      description={
        // The mark gives this dialog the look of a dialog about one file.
        <span data-file-dialog={retained ? "retained" : "delete"}>
          {retained
            ? review.usage.protections.length
              ? "You can delete this file once all references are removed."
              : "The file stays in Quarantine."
            : pending
              ? "Deleting it didn't finish. This can't be undone."
              : "Its name stays in ticketd. The file itself can only come back from an older backup. This can't be undone."}
        </span>
      }
      primaryLabel={
        retained ? null : pending ? "Finish deleting" : "Delete permanently"
      }
      primaryIcon={<DesktopIcon name="Trash2" size={14} />}
      primaryVariant="destructive"
      cancelLabel={retained ? "Close" : "Cancel"}
      blockedReason={
        busy
          ? "Deleting…"
          : review
            ? null
            : error
              ? "Review file usage before deleting."
              : "Checking…"
      }
      busy={busy}
      error={
        error && (
          <FailureAlert
            size="compact"
            {...(!review && {
              onRetry: () => {
                setError(null);
                setReviewAttempt((value) => value + 1);
              },
            })}
            failure={
              pending && review?.purge_eligible
                ? {
                    ...error,
                    sentence:
                      "Deleting is still pending. Finish deleting to complete it.",
                  }
                : error
            }
          />
        )
      }
      onSubmit={() => void purge()}
    >
      {retainedReason && (
        <Alert size="compact">
          <AlertDescription>{retainedReason}</AlertDescription>
        </Alert>
      )}
    </DialogShell>
  );
}
