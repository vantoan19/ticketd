import { useId } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import type { FailureDescription } from "@/lib/api/describe-failure";
import { PLAN_NAME_MAX_LENGTH } from "@/lib/limits";

export function PlanRenameDialog({
  open,
  onOpenChange,
  onExitComplete,
  resolveReturnFocus,
  name,
  onNameChange,
  saving,
  blocked,
  failure,
  onSubmit,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onExitComplete: () => void;
  resolveReturnFocus: () => HTMLElement | null;
  name: string;
  onNameChange: (name: string) => void;
  saving: boolean;
  blocked: string | null;
  failure: FailureDescription | null;
  onSubmit: () => void;
}) {
  const nameId = useId();
  return (
    <DialogShell
      open={open}
      onOpenChange={onOpenChange}
      onExitComplete={onExitComplete}
      resolveReturnFocus={resolveReturnFocus}
      title="Rename Plan"
      size="sm"
      primaryLabel="Save name"
      blockedReason={saving ? "Saving…" : blocked}
      busy={saving}
      onSubmit={onSubmit}
      error={failure && <FailureAlert failure={failure} />}
    >
      <FieldGroup>
        <Field>
          <FieldLabel htmlFor={nameId}>Plan name</FieldLabel>
          <Input
            id={nameId}
            value={name}
            maxLength={PLAN_NAME_MAX_LENGTH}
            readOnly={saving}
            onFocus={(event) => event.currentTarget.select()}
            onChange={(event) => onNameChange(event.target.value)}
          />
        </Field>
      </FieldGroup>
    </DialogShell>
  );
}
