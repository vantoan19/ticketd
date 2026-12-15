import { useId, useState } from "react";
import { ArrowUpRight, CopyPlus, Pencil, Power, Trash2 } from "lucide-react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Field, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { useMenuParts } from "@/components/ui/menu-parts";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import type { Automation, AutomationRun } from "@/features/automations/client";

/** What a row's menu is asking about, while its dialog is open. */
export type RowDialog =
  | { kind: "rename"; automation: Automation; name: string }
  | { kind: "turn-off"; automation: Automation; active: AutomationRun[] }
  | { kind: "delete"; automation: Automation; active: AutomationRun[] };

const nameOf = (automation: Automation) =>
  automation.name.trim() || "New Automation";

/**
 * An Automation row's actions: Open, then what changes it, then Delete. A
 * switch is neither on nor off for an Automation run by hand, so it has none.
 * `stopsRuns` marks Turn off as a question (runs are in progress).
 */
export function AutomationRowActions({
  automation,
  stopsRuns,
  onOpen,
  onSetEnabled,
  onRename,
  onDuplicate,
  onDelete,
}: {
  automation: Automation;
  stopsRuns: boolean;
  onOpen: () => void;
  onSetEnabled: (enabled: boolean) => void;
  onRename: () => void;
  onDuplicate: () => void;
  onDelete: () => void;
}) {
  const { Item, Separator, Shortcut, kind } = useMenuParts();
  const byHand = automation.trigger?.kind === "by_hand";
  return (
    <>
      <Item onSelect={onOpen}>
        <ArrowUpRight aria-hidden="true" />
        Open
        {kind === "context" && <Shortcut>↵</Shortcut>}
      </Item>
      <Separator />
      {!byHand && (
        <Item onSelect={() => onSetEnabled(!automation.enabled)}>
          <Power aria-hidden="true" />
          {automation.enabled
            ? `Turn off on this computer${stopsRuns ? "…" : ""}`
            : "Turn on on this computer"}
        </Item>
      )}
      <Item onSelect={onRename}>
        <Pencil aria-hidden="true" />
        Rename…
      </Item>
      <Item onSelect={onDuplicate}>
        <CopyPlus aria-hidden="true" />
        Duplicate
      </Item>
      <Separator />
      <Item variant="destructive" onSelect={onDelete}>
        <Trash2 aria-hidden="true" />
        Delete…
      </Item>
    </>
  );
}

/** The dialogs the row menu opens: Rename, Turn off with runs going, Delete. */
export function AutomationRowDialogs({
  dialog,
  onChange,
  onRename,
  onStopAndTurnOff,
  onDelete,
}: {
  dialog: RowDialog | null;
  onChange: (dialog: RowDialog | null) => void;
  onRename: (automation: Automation, name: string) => Promise<unknown>;
  onStopAndTurnOff: (automation: Automation) => Promise<unknown>;
  onDelete: (automation: Automation) => Promise<unknown>;
}) {
  const [shown, setShown] = useState(dialog);
  if (dialog && dialog !== shown) setShown(dialog);
  const current = dialog ?? shown;
  const [submitting, setSubmitting] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const nameId = useId();
  const close = () => {
    if (submitting) return;
    setFailure(null);
    onChange(null);
  };
  const clearExited = () => {
    if (dialog) return;
    setShown(null);
    setFailure(null);
  };
  const submit = async (action: string, run: () => Promise<unknown>) => {
    if (submitting) return;
    setSubmitting(true);
    setFailure(null);
    try {
      await run();
      onChange(null);
    } catch (reason) {
      setFailure(describeFailure(reason, action));
    } finally {
      setSubmitting(false);
    }
  };
  return (
    <>
      <DialogShell
        open={dialog?.kind === "rename"}
        onOpenChange={(open) => !open && close()}
        onExitComplete={clearExited}
        title="Rename Automation"
        primaryLabel="Rename"
        blockedReason={
          dialog?.kind === "rename" && !dialog.name.trim()
            ? "Give it a name."
            : null
        }
        busy={submitting}
        preventDismiss={submitting}
        error={
          current?.kind === "rename" &&
          failure && <FailureAlert failure={failure} />
        }
        size="sm"
        onSubmit={() => {
          if (dialog?.kind !== "rename") return;
          void submit("rename the Automation", () =>
            onRename(dialog.automation, dialog.name.trim()),
          );
        }}
      >
        <Field>
          <FieldLabel htmlFor={nameId}>Name</FieldLabel>
          <Input
            id={nameId}
            placeholder="e.g. Triage new tickets"
            // The core's AUTOMATION_NAME_LIMIT.
            maxLength={120}
            readOnly={submitting}
            value={current?.kind === "rename" ? current.name : ""}
            onChange={(event) => {
              if (dialog?.kind !== "rename") return;
              setFailure(null);
              onChange({ ...dialog, name: event.target.value });
            }}
          />
        </Field>
      </DialogShell>
      <DialogShell
        open={dialog?.kind === "turn-off"}
        onOpenChange={(open) => !open && close()}
        onExitComplete={clearExited}
        size="sm"
        title={`Turn off ${current ? nameOf(current.automation) : ""}?`}
        primaryLabel="Stop and turn off"
        primaryIcon={<Power />}
        primaryVariant="destructive"
        blockedReason={null}
        busy={submitting}
        preventDismiss={submitting}
        error={
          current?.kind === "turn-off" &&
          failure && <FailureAlert failure={failure} />
        }
        onSubmit={() => {
          if (dialog?.kind !== "turn-off") return;
          void submit("stop and turn off the Automation", () =>
            onStopAndTurnOff(dialog.automation),
          );
        }}
      >
        <p className="chat-dialog-text">
          {current?.kind === "turn-off" && current.active.length === 1
            ? "Its run in progress is ended now"
            : `Its ${current?.kind === "turn-off" ? current.active.length : 0} runs in progress are ended now`}
          , as Needs attention.
        </p>
      </DialogShell>
      <DialogShell
        open={dialog?.kind === "delete"}
        onOpenChange={(open) => !open && close()}
        onExitComplete={clearExited}
        size="sm"
        title="Delete Automation?"
        primaryLabel="Delete"
        primaryIcon={<Trash2 />}
        primaryVariant="destructive"
        blockedReason={null}
        busy={submitting}
        preventDismiss={submitting}
        error={
          current?.kind === "delete" &&
          failure && <FailureAlert failure={failure} />
        }
        onSubmit={() => {
          if (dialog?.kind !== "delete") return;
          void submit("delete the Automation", () =>
            onDelete(dialog.automation),
          );
        }}
      >
        <p className="chat-dialog-text">
          {current?.kind === "delete" && nameOf(current.automation)} is removed
          and will no longer run.{" "}
          {current?.kind === "delete" && current.active.length === 1
            ? "Its run in progress is ended now. "
            : current?.kind === "delete" && current.active.length > 1
              ? `Its ${current.active.length} runs in progress are ended now. `
              : ""}
          This cannot be undone.
        </p>
      </DialogShell>
    </>
  );
}
