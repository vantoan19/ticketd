import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { ReactNode, RefObject } from "react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { DialogShell } from "@/components/ui/dialog-shell";
import type { MainObjectOwner } from "@/lib/api/bindings/MainObjectOwner";
import type { TerminalInfo } from "@/lib/api/bindings/TerminalInfo";
import {
  ownerEndingCalloutDescription,
  ownerEndingCalloutTitle,
  ownerEndingDialogTitle,
  ownerEndingPrimaryLabel,
  type OwnerEndingAction,
} from "@/features/tabs/owner-ending-copy";
import "./owner-ending.css";

export type { OwnerEndingAction } from "@/features/tabs/owner-ending-copy";

export type OwnerEndingDialogProps = {
  open: boolean;
  owner: MainObjectOwner;
  /** Optional subtitle naming the Chat, Plan, or ticket. */
  name?: string | null | undefined;
  action: OwnerEndingAction;
  runningTerminals: readonly TerminalInfo[];
  browserTabCount: number;
  busy?: boolean | undefined;
  error?: ReactNode | undefined;
  returnFocus?: RefObject<HTMLElement | null> | undefined;
  resolveReturnFocus?: (() => HTMLElement | null) | undefined;
  onCancel: () => void;
  onConfirm: () => void;
};

/**
 * Confirmation dialog shown before archiving a Chat or Plan, or moving a ticket
 * or Chat to Trash, when that main object owns one or more running terminals
 * (a 480px `DialogShell` with the running work named in a quiet callout).
 */
export function OwnerEndingDialog({
  open,
  owner,
  name,
  action,
  runningTerminals,
  browserTabCount,
  busy = false,
  error,
  returnFocus,
  resolveReturnFocus,
  onCancel,
  onConfirm,
}: OwnerEndingDialogProps) {
  const subtitle = name?.trim() || undefined;
  return (
    <DialogShell
      open={open}
      onOpenChange={(next) => {
        if (!next) onCancel();
      }}
      size="sm"
      title={ownerEndingDialogTitle(owner, action)}
      {...(subtitle && { description: subtitle })}
      primaryLabel={ownerEndingPrimaryLabel(owner, action)}
      primaryIcon={
        action === "trash" ? (
          <DesktopIcon name="Trash2" size="inherit" />
        ) : (
          <DesktopIcon name="Archive" size="inherit" />
        )
      }
      primaryVariant="destructive"
      cancelLabel="Cancel"
      initialFocus="cancel"
      blockedReason={busy ? "Closing sessions…" : null}
      busy={busy}
      error={error}
      onCancel={onCancel}
      onSubmit={onConfirm}
      {...(returnFocus && { returnFocus })}
      {...(resolveReturnFocus && { resolveReturnFocus })}
    >
      <Alert presentation="callout" data-tools-ending="">
        <AlertTitle>
          {ownerEndingCalloutTitle(runningTerminals.length)}
        </AlertTitle>
        <AlertDescription>
          {ownerEndingCalloutDescription(
            owner.kind,
            runningTerminals,
            browserTabCount,
          )}
        </AlertDescription>
      </Alert>
    </DialogShell>
  );
}
