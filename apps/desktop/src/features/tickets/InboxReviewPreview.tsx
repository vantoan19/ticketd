import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Reference } from "@/components/ui/reference";
import { AttachmentThumbnail } from "@/features/attachments/AttachmentThumbnail";
import { fileType } from "@/features/attachments/file-words";
import { attachments } from "@/lib/api/attachments";
import { client } from "@/lib/api/client";
import { latestReviewReport } from "@/lib/api/progress";
import { read, skip, useRead } from "@/lib/workspace-reads";
import type { Entry } from "@/lib/api/inbox";
import { progressBrief } from "./progress-brief";

const reportRead = read({
  key: "inbox-review-report",
  call: ({
    reference,
    reviewNumber,
  }: {
    reference: string;
    reviewNumber: number;
  }) => latestReviewReport(reference, reviewNumber),
  failure: "load the review report",
});
const filesRead = read({
  key: "attachments",
  call: (reference: string) => attachments.forTicket(reference),
  failure: "load attachments",
});

const evidenceRead = read({
  key: "review-preview-evidence",
  call: (reference: string) => client.evidence(reference, 0),
  failure: "load the review evidence",
});

export function InboxReviewPreview({
  entry,
  reviewNumber,
  fallback,
  onOpen,
  onDismiss,
  blocked,
  showEvidenceWithoutPicture = false,
}: {
  entry: Entry;
  reviewNumber: number | undefined;
  fallback?: string | null | undefined;
  onOpen: () => void;
  onDismiss: (() => void) | undefined;
  blocked: boolean;
  showEvidenceWithoutPicture?: boolean;
}) {
  const report = useRead(
    reportRead,
    reviewNumber === undefined
      ? skip
      : { reference: entry.reference, reviewNumber },
  );
  const { value: files } = useRead(filesRead, entry.reference);
  const startedAt = entry.review_cycle?.started_at ?? entry.timestamp;
  const picture = files
    ?.filter(
      (file) =>
        !file.quarantined &&
        file.link_origin?.actor === entry.editing_agent &&
        file.link_origin?.created_at &&
        file.link_origin.created_at >= startedAt &&
        fileType(file.original_filename).family === "image",
    )
    .sort((a, b) =>
      (b.link_origin?.created_at ?? "").localeCompare(
        a.link_origin?.created_at ?? "",
      ),
    )[0];
  const evidence = useRead(
    evidenceRead,
    showEvidenceWithoutPicture &&
      reviewNumber !== undefined &&
      files &&
      !picture
      ? entry.reference
      : skip,
  );
  const proof = evidence.value?.filter(
    (item) =>
      (item.editing_agent ?? item.origin?.actor ?? "Command line") ===
        (entry.editing_agent ?? "Command line") && item.created_at >= startedAt,
  );
  const brief =
    report.value?.brief.text || (report.value === null ? fallback : null);
  return (
    <div className="inbox-review-preview">
      {picture && <AttachmentThumbnail file={picture} size="row" />}
      <div>
        <div>
          <Reference>{entry.reference}</Reference> {entry.title}
        </div>
        {brief && (
          <p className="inbox-review-brief text-muted-foreground">
            {progressBrief(brief)}
          </p>
        )}
        {proof && proof.length > 0 && (
          <ul
            aria-label="Review evidence"
            className="mt-1 space-y-1 text-sm text-muted-foreground"
          >
            {proof.map((item) => (
              <li key={item.id}>
                <span className="font-medium">{item.name}</span>
                {" · "}
                <span>{item.value}</span>
              </li>
            ))}
          </ul>
        )}
        {evidence.failure && (
          <FailureAlert
            size="compact"
            failure={evidence.failure}
            onRetry={evidence.retry}
          />
        )}
      </div>
      <div className="inbox-review-actions">
        {onDismiss && (
          <Button
            variant="ghost"
            size="compact"
            disabled={blocked}
            onClick={onDismiss}
          >
            Dismiss
          </Button>
        )}
        <Button variant="secondary" size="compact" onClick={onOpen}>
          Open ticket
        </Button>
      </div>
    </div>
  );
}
