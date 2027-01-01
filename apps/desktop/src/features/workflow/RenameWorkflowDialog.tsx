import { useState } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Input } from "@/components/ui/input";
import type { FailureDescription } from "@/lib/api/describe-failure";

export function RenameWorkflowDialog({
  name,
  busy,
  failure,
  onClose,
  onRename,
  resolveReturnFocus,
}: {
  name: string;
  busy: boolean;
  failure: FailureDescription | null;
  onClose: () => void;
  onRename: (name: string) => void;
  resolveReturnFocus: () => HTMLElement | null;
}) {
  const [draft, setDraft] = useState(name);
  const next = draft.trim();
  return (
    <DialogShell
      open
      title={`Rename ${name}`}
      size="sm"
      primaryLabel="Rename"
      blockedReason={
        !next
          ? "Enter a workflow name."
          : next === name
            ? "Enter a different name."
            : null
      }
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      onSubmit={() => onRename(next)}
      resolveReturnFocus={resolveReturnFocus}
      busy={busy}
      preventDismiss={busy}
      error={failure && <FailureAlert failure={failure} />}
    >
      <label className="grid gap-1.5">
        <span>Name</span>
        <Input
          value={draft}
          maxLength={80}
          onChange={(event) => setDraft(event.target.value)}
        />
      </label>
    </DialogShell>
  );
}
