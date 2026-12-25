import { useId, useRef, type ReactNode, type RefObject } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import type { useEvidenceDraft } from "./use-evidence-draft";
import { typeNames, valueLabels } from "./evidence-model";

export function EvidenceEditor({
  editor,
  owner,
  pending,
  readOnly = false,
  returnFocus,
  resolveReturnFocus,
  onSave,
  onDiscard,
  onChangeValue,
  onChangeKind,
  blockedReason,
  footerNote,
  children,
}: {
  editor: ReturnType<typeof useEvidenceDraft>;
  owner: "ticket" | "Plan";
  pending: boolean;
  readOnly?: boolean;
  returnFocus: RefObject<HTMLElement | null>;
  resolveReturnFocus?: () => HTMLElement | null;
  onSave: () => void;
  onDiscard?: () => void;
  onChangeValue?: (value: string) => void;
  onChangeKind?: () => void;
  blockedReason?: string | null;
  footerNote?: ReactNode;
  children?: ReactNode;
}) {
  const formId = useId();
  const typeTrigger = useRef<HTMLButtonElement>(null);
  const {
    draft,
    setDraft,
    editing,
    dialogError,
    composing,
    setComposing,
    discard,
  } = editor;
  return (
    <DialogShell
      size="sm"
      open={!readOnly && composing}
      onOpenChange={setComposing}
      onCancel={() => {
        discard();
        onDiscard?.();
      }}
      title={editing ? "Edit evidence" : "Add evidence"}
      description={
        editing
          ? "Change this record."
          : `Record a pull request, commit, branch, worktree, or verification for this ${owner}.`
      }
      primaryLabel={
        dialogError?.action === "retry"
          ? "Retry"
          : editing
            ? "Save evidence"
            : "Add evidence"
      }
      preventDismiss={pending}
      submitShortcut
      blockedReason={
        !draft.name.trim()
          ? "Add a name to continue."
          : !draft.value.trim()
            ? "Add the evidence to continue."
            : pending
              ? "Saving…"
              : (blockedReason ?? null)
      }
      footerNote={footerNote}
      onSubmit={onSave}
      returnFocus={returnFocus}
      {...(resolveReturnFocus && { resolveReturnFocus })}
    >
      {dialogError && <FailureAlert size="compact" failure={dialogError} />}
      {children}
      <fieldset className="evidence-fields" disabled={pending}>
        <FieldGroup>
          <Field>
            <FieldLabel htmlFor={`${formId}-type`}>Type</FieldLabel>
            <Select
              disabled={pending}
              value={draft.kind}
              onValueChange={(value) => {
                if (!Object.hasOwn(typeNames, value)) return;
                onChangeKind?.();
                setDraft((draft) => ({
                  ...draft,
                  kind: value as keyof typeof typeNames,
                }));
              }}
            >
              <SelectTrigger
                ref={typeTrigger}
                id={`${formId}-type`}
                className="w-full"
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent
                onCloseAutoFocus={(event) => {
                  const trigger = typeTrigger.current;
                  // The modal trap can take focus while the Type list is leaving.
                  if (
                    trigger &&
                    trigger.closest('[role="dialog"]') ===
                      document.activeElement
                  ) {
                    trigger.focus({ preventScroll: true });
                    event.preventDefault();
                  }
                }}
              >
                <SelectGroup>
                  {Object.entries(typeNames).map(([key, label]) => (
                    <SelectItem key={key} value={key}>
                      {label}
                    </SelectItem>
                  ))}
                </SelectGroup>
              </SelectContent>
            </Select>
          </Field>
          <Field>
            <FieldLabel htmlFor={`${formId}-name`}>Name</FieldLabel>
            <Input
              id={`${formId}-name`}
              required
              placeholder={
                owner === "Plan"
                  ? "e.g. Integration branch"
                  : "e.g. Fix board jump"
              }
              value={draft.name}
              onChange={(event) => {
                const name = event.target.value;
                setDraft((draft) => ({ ...draft, name }));
              }}
            />
          </Field>
          <Field>
            <FieldLabel htmlFor={`${formId}-value`}>
              {valueLabels[draft.kind]}
            </FieldLabel>
            <Textarea
              id={`${formId}-value`}
              className={draft.kind === "pull_request" ? "min-h-20" : undefined}
              required
              value={draft.value}
              onChange={(event) => {
                const value = event.target.value;
                if (onChangeValue) onChangeValue(value);
                else setDraft((draft) => ({ ...draft, value }));
              }}
            />
          </Field>
        </FieldGroup>
      </fieldset>
    </DialogShell>
  );
}
