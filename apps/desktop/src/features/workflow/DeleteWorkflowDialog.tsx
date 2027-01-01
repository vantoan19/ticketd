import { useState } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { FailureDescription } from "@/lib/api/describe-failure";
import type { TicketType } from "@/lib/api/ticket-types";
import {
  EVERYDAY_WORKFLOW_ID,
  type Workflow,
} from "@/lib/api/workflow-contract";

export function DeleteWorkflowDialog({
  open,
  workflow,
  workflows,
  resolveReturnFocus,
  types,
  busy,
  failure,
  onClose,
  onDelete,
}: {
  open: boolean;
  workflow: Workflow;
  workflows: readonly Workflow[];
  resolveReturnFocus?: (() => HTMLElement | null) | undefined;
  types: readonly TicketType[];
  busy: boolean;
  failure: FailureDescription | null;
  onClose: () => void;
  onDelete: (replacement: string | null) => void;
}) {
  const [replacement, setReplacement] = useState(EVERYDAY_WORKFLOW_ID);
  const following = types.filter(
    ({ workflow_id }) => workflow_id === workflow.id,
  );
  const choices = workflows.filter(
    ({ id, project_id, steps }) =>
      id !== workflow.id &&
      id !== EVERYDAY_WORKFLOW_ID &&
      project_id === null &&
      steps.some(({ start }) => start) &&
      steps.some(({ kind }) => kind === "Done"),
  );
  return (
    <DialogShell
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title={`Delete ${workflow.name}?`}
      {...(resolveReturnFocus && { resolveReturnFocus })}
      primaryLabel="Delete workflow"
      primaryVariant="destructive"
      blockedReason={null}
      busy={busy}
      preventDismiss={busy}
      onSubmit={() =>
        onDelete(replacement === EVERYDAY_WORKFLOW_ID ? null : replacement)
      }
      error={failure && <FailureAlert failure={failure} />}
    >
      {following.length > 0 ? (
        <div className="grid gap-2">
          <p>
            {new Intl.ListFormat().format(following.map(({ name }) => name))}{" "}
            will follow another workflow.
          </p>
          <Select value={replacement} onValueChange={setReplacement}>
            <SelectTrigger aria-label="Workflow for its ticket types">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={EVERYDAY_WORKFLOW_ID}>Everyday</SelectItem>
              {choices.map(({ id, name }) => (
                <SelectItem key={id} value={id}>
                  {name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
      ) : (
        <p>The steps in this workflow will be deleted.</p>
      )}
    </DialogShell>
  );
}
