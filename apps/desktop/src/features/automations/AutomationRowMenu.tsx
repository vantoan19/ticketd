import { ArrowUpRight, CopyPlus, Pencil, Power, Trash2 } from "lucide-react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { Input } from "@/components/ui/input";
import { useMenuParts } from "@/components/ui/menu-parts";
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
  onRename: (automation: Automation, name: string) => void;
  onStopAndTurnOff: (automation: Automation) => void;
  onDelete: (automation: Automation) => void;
}) {
  const close = () => onChange(null);
  return (
    <>
      <DialogShell
        open={dialog?.kind === "rename"}
        onOpenChange={(open) => !open && close()}
        title="Rename Automation"
        primaryLabel="Rename"
        blockedReason={
          dialog?.kind === "rename" && !dialog.name.trim()
            ? "Give it a name."
            : null
        }
        size="sm"
        onSubmit={() => {
          if (dialog?.kind !== "rename") return;
          onRename(dialog.automation, dialog.name.trim());
          close();
        }}
      >
        <Input
          aria-label="Name"
          placeholder="e.g. Triage new tickets"
          // The core's AUTOMATION_NAME_LIMIT.
          maxLength={120}
          value={dialog?.kind === "rename" ? dialog.name : ""}
          onChange={(event) =>
            dialog?.kind === "rename" &&
            onChange({ ...dialog, name: event.target.value })
          }
        />
      </DialogShell>
      <DialogShell
        open={dialog?.kind === "turn-off"}
        onOpenChange={(open) => !open && close()}
        size="sm"
        title={`Turn off ${dialog ? nameOf(dialog.automation) : ""}?`}
        primaryLabel="Stop and turn off"
        primaryIcon={<Power />}
        primaryVariant="destructive"
        blockedReason={null}
        onSubmit={() => {
          if (dialog?.kind !== "turn-off") return;
          onStopAndTurnOff(dialog.automation);
          close();
        }}
      >
        <p className="chat-dialog-text">
          {dialog?.kind === "turn-off" && dialog.active.length === 1
            ? "Its run in progress is ended now"
            : `Its ${dialog?.kind === "turn-off" ? dialog.active.length : 0} runs in progress are ended now`}
          , as Needs attention.
        </p>
      </DialogShell>
      <DialogShell
        open={dialog?.kind === "delete"}
        onOpenChange={(open) => !open && close()}
        size="sm"
        title="Delete Automation?"
        primaryLabel="Delete"
        primaryIcon={<Trash2 />}
        primaryVariant="destructive"
        blockedReason={null}
        onSubmit={() => {
          if (dialog?.kind !== "delete") return;
          onDelete(dialog.automation);
          close();
        }}
      >
        <p className="chat-dialog-text">
          {dialog?.kind === "delete" && nameOf(dialog.automation)} is removed
          and will no longer run.{" "}
          {dialog?.kind === "delete" && dialog.active.length === 1
            ? "Its run in progress is ended now. "
            : dialog?.kind === "delete" && dialog.active.length > 1
              ? `Its ${dialog.active.length} runs in progress are ended now. `
              : ""}
          This cannot be undone.
        </p>
      </DialogShell>
    </>
  );
}
