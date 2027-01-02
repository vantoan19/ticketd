import { useState, type ReactNode } from "react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import type { FailureDescription } from "@/lib/api/describe-failure";
import type { SetupPreview } from "@/lib/api/ticket-types";
import type { StatusMoves } from "@/lib/api/workflow-contract";
import { plural } from "@/lib/format";
import { StatusMappingRows } from "./StatusMappingRows";
import { selectedStatusMoves } from "./status-moves";
import type { WorkflowReview } from "./use-workflow-change";

export function WorkflowDeviceWarnings({ preview }: { preview: SetupPreview }) {
  if (!preview.older_devices.length && !preview.inactive_devices.length)
    return null;
  return (
    <Alert tone="attention">
      <AlertDescription>
        {preview.older_devices.map(({ id, name }) => (
          <p key={id}>
            {name} needs a ticketd update before it can read the new workflow.
          </p>
        ))}
        {preview.inactive_devices.map(({ id, name }) => (
          <p key={id}>
            {name} hasn’t synced for at least 30 days. Update it before using
            the new workflow there.
          </p>
        ))}
      </AlertDescription>
    </Alert>
  );
}

export function WorkflowSetupReview({
  review,
  busy,
  failure,
  onClose,
  onSubmit,
  workflowName,
  children,
}: {
  review: WorkflowReview;
  busy: boolean;
  failure: FailureDescription | null;
  onClose: () => void;
  onSubmit: (moves: StatusMoves) => void;
  workflowName?: (id: string) => string | undefined;
  children?: ReactNode;
}) {
  const [moves, setMoves] = useState<StatusMoves>({});
  const { preview, label, title, destructive, changed } = review;
  return (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title={title}
      primaryLabel={label}
      primaryVariant={destructive ? "destructive" : "default"}
      blockedReason={null}
      busy={busy}
      preventDismiss={busy}
      onSubmit={() => onSubmit(selectedStatusMoves(preview.mappings, moves))}
      error={failure && <FailureAlert failure={failure} />}
    >
      {changed && (
        <Alert tone="attention">
          <AlertDescription>
            Impact changed. Review the current choices.
          </AlertDescription>
        </Alert>
      )}
      <WorkflowDeviceWarnings preview={preview} />
      {children}
      {preview.affected_tickets > 0 && (
        <p>{plural(preview.affected_tickets, "ticket")} will be affected.</p>
      )}
      {preview.automations_paused > 0 && (
        <p>{plural(preview.automations_paused, "Automation")} will pause.</p>
      )}
      <StatusMappingRows
        mappings={preview.mappings}
        moves={moves}
        onChange={(key, status) =>
          setMoves((previous) => ({ ...previous, [key]: status }))
        }
        {...(workflowName && { workflowName })}
      />
    </DialogShell>
  );
}
