import { useEffectEvent, useLayoutEffect, useState } from "react";
import { GitCompare } from "@/lib/icons";
import {
  Alert,
  AlertActions,
  AlertDescription,
  AlertTitle,
} from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import type { ConflictSummary, RecordKind } from "@/lib/sync-review-api";
import { lazyView } from "@/app/lazy-view";
import { fieldList } from "./labels";
import { useConflicts } from "./use-conflicts";

const ConflictReview = lazyView(() =>
  import("./ConflictReview").then((module) => module.ConflictReview),
);

/**
 * The notice at the top of a record whose fields were changed on two desktops.
 * It renders nothing for a record without a conflict.
 */
export function NeedsReviewNotice({
  kind,
  id,
  className,
  primary = true,
  hidden = false,
  onPresenceChange,
}: {
  kind: RecordKind;
  id: string;
  className?: string;
  primary?: boolean;
  hidden?: boolean;
  onPresenceChange?: (present: boolean) => void;
}) {
  const { conflicts, reload } = useConflicts();
  // Kept while its comparison is open: a conflict that sync withdraws meanwhile
  // leaves the list, and the comparison is where the person is told.
  const [reviewing, setReviewing] = useState<ConflictSummary | null>(null);
  const conflict = conflicts.find(
    (item) => item.kind === kind && item.id === id,
  );
  const hasConflict = Boolean(conflict);
  const reportPresence = useEffectEvent((present: boolean) => {
    onPresenceChange?.(present);
  });
  useLayoutEffect(() => {
    reportPresence(hasConflict);
  }, [hasConflict]);
  const message = conflict && (
    <>
      <AlertTitle>Needs review</AlertTitle>
      <AlertDescription>
        {fieldList(kind, conflict.fields, conflict.field_labels)}{" "}
        {conflict.fields.length > 1 ? "were" : "was"} changed on two desktops.
        This desktop’s version is shown until you choose.
      </AlertDescription>
    </>
  );
  return (
    <>
      {conflict && !hidden && (
        <Alert
          tone="attention"
          role="region"
          aria-label="Needs review"
          className={className}
        >
          {kind === "ticket" ? (
            <div data-ticket-notice-message="">{message}</div>
          ) : (
            message
          )}
          <AlertActions
            trailing={
              <Button
                size="compact"
                variant={primary && kind !== "ticket" ? "default" : "paper"}
                onClick={() => setReviewing(conflict)}
              >
                <GitCompare aria-hidden="true" />
                Review changes
              </Button>
            }
          />
        </Alert>
      )}
      {reviewing && (
        <ConflictReview
          conflict={reviewing}
          onClose={() => setReviewing(null)}
          onResolved={reload}
        />
      )}
    </>
  );
}
