import { useRef, useState } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  workspaceStatusesClient as client,
  type ProjectStatuses,
  type RemovedProjectStatus,
  type StatusChangePreview,
  type StatusEdit,
} from "@/lib/api/project-statuses";
import { plural } from "@/lib/format";
import type { TicketStatus } from "@/lib/statuses";
import { read, useRead } from "@/lib/workspace-reads";
import { ColorIcon } from "./StepPanels";
import type { Step } from "./steps";

export type StatusReview =
  | { mode: "delete" }
  | { mode: "edit"; edit: StatusEdit & { kind: TicketStatus } };

const impactRead = read({
  key: "workspace-status-impact",
  call: ({
    status,
    action,
    to,
  }: {
    status: string;
    action: StatusReview;
    to: string | null;
  }) =>
    action.mode === "delete"
      ? client.previewDelete(status, to)
      : client.previewEdit(status, action.edit),
  failure: "preview the status change",
});

const CANCELED = "built-in-canceled";

export function WorkspaceStatusReview({
  item,
  status,
  action,
  others,
  onClose,
  onEdited,
  onRemoved,
}: {
  item: Step;
  status: string;
  action: StatusReview;
  others: readonly Step[];
  onClose: () => void;
  onEdited: (value: ProjectStatuses) => void;
  onRemoved: (value: RemovedProjectStatus) => void;
}) {
  const [to, setTo] = useState<string | null>(null);
  const preview = useRead(impactRead, { status, action, to });
  const [updated, setUpdated] = useState<StatusChangePreview>();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription>();
  const writing = useRef(false);
  const impact = updated ?? preview.value;
  const deleting = action.mode === "delete";
  const target = impact?.target;
  const targetStep = others.find(
    (step) => target && (step.id === target.id || step.name === target.name),
  );
  const selected =
    to ?? targetStep?.id ?? targetStep?.name ?? target?.id ?? CANCELED;
  const fallsBackToCanceled =
    item.kind === "Canceled" && !others.some(({ kind }) => kind === "Canceled");

  async function apply() {
    if (!impact || writing.current) return;
    writing.current = true;
    setBusy(true);
    setFailure(undefined);
    try {
      if (action.mode === "delete") {
        const result = await client.remove(status, target?.id ?? null, impact);
        if (result.result === "changed") setUpdated(result.value);
        else onRemoved(result.value);
      } else {
        const result = await client.edit(status, action.edit, impact);
        if (result.result === "changed") setUpdated(result.value);
        else onEdited(result.value);
      }
    } catch (error) {
      setFailure(
        describeFailure(
          error,
          deleting ? "delete the status" : "change the status kind",
        ),
      );
    } finally {
      writing.current = false;
      setBusy(false);
    }
  }

  return (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      size="sm"
      title={
        action.mode === "delete"
          ? `Delete ${item.name}?`
          : `Change ${item.name} to ${action.edit.kind}?`
      }
      primaryVariant={deleting ? "destructive" : "default"}
      initialFocus="cancel"
      primaryLabel={
        deleting
          ? impact?.tickets
            ? `Move ${impact.tickets} and delete`
            : "Delete status"
          : "Change kind"
      }
      blockedReason={
        impact ? null : preview.failure ? "" : "Calculating impact…"
      }
      busy={busy}
      error={failure && <FailureAlert size="compact" failure={failure} />}
      onSubmit={() => void apply()}
    >
      <div className="space-y-3">
        {updated && (
          <p role="status">
            Impact changed. Review the updated counts and confirm again.
          </p>
        )}
        {preview.failure && !impact && (
          <FailureState
            size="inline"
            failure={preview.failure}
            onRetry={preview.retry}
          />
        )}
        {impact && <Impact impact={impact} deleting={deleting} />}
        {deleting && (Boolean(impact?.tickets) || to !== null) && (
          <div className="space-y-2">
            <p>Move tickets to</p>
            <Select
              value={selected}
              disabled={busy}
              onValueChange={(value) => {
                setTo(value === CANCELED ? null : value);
                setUpdated(undefined);
                setFailure(undefined);
              }}
            >
              <SelectTrigger aria-label="Move tickets to">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {fallsBackToCanceled && (
                  <SelectItem value={CANCELED}>Canceled</SelectItem>
                )}
                {others.map((step) => (
                  <SelectItem key={step.key} value={step.id ?? step.name}>
                    <ColorIcon item={step} />
                    {step.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
        )}
      </div>
    </DialogShell>
  );
}

function Impact({
  impact,
  deleting,
}: {
  impact: StatusChangePreview;
  deleting: boolean;
}) {
  const unlinked =
    impact.tickets -
    impact.projects.reduce((count, project) => count + project.tickets, 0);
  const unlinkedTrash =
    impact.trashed_tickets -
    impact.projects.reduce(
      (count, project) => count + project.trashed_tickets,
      0,
    );
  return (
    <>
      <p>
        {plural(impact.tickets, "ticket")}{" "}
        {deleting ? "will move" : "will change kind"}.
        {impact.trashed_tickets > 0 && ` ${impact.trashed_tickets} in Trash.`}
      </p>
      {impact.tickets > 0 && (
        <ul aria-label="Affected Projects">
          {impact.projects.map(({ id, name, tickets, trashed_tickets }) => (
            <li key={id}>
              {name} · {plural(tickets, "ticket")}
              {trashed_tickets > 0 && ` (${trashed_tickets} in Trash)`}
            </li>
          ))}
          {unlinked > 0 && (
            <li>
              No project · {plural(unlinked, "ticket")}
              {unlinkedTrash > 0 && ` (${unlinkedTrash} in Trash)`}
            </li>
          )}
        </ul>
      )}
      {impact.tickets > 0 && <p>These changes won’t start Automations.</p>}
      {impact.automations > 0 && (
        <p>
          {plural(impact.automations, "Automation")} will{" "}
          {deleting ? "be paused" : "be affected"}.
        </p>
      )}
    </>
  );
}
