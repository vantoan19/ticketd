import type { RefObject } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";

/** Leaving Duplicate removes its canonical relationship in the same core write. */
export function ConfirmLeaveDuplicate({
  canonical,
  status,
  name,
  onConfirm,
  onCancel,
  returnFocus,
}: {
  canonical: string;
  status: string | null;
  /** What the question calls it, when `status` is an ID. */
  name?: string | null | undefined;
  onConfirm: (status: string) => void;
  onCancel: () => void;
  returnFocus: RefObject<HTMLElement | null>;
}) {
  return (
    <DialogShell
      open={status !== null}
      onOpenChange={(open) => {
        if (!open) onCancel();
      }}
      size="sm"
      title={`Change the status to ${name ?? status ?? ""}?`}
      description={
        <>
          This removes the duplicate link to{" "}
          <span className="duplicate-leave-reference">{canonical}</span>. Other
          links stay in place.
        </>
      }
      primaryLabel="Change status"
      primaryIcon={<DesktopIcon name="Unlink" size={14} />}
      // Removing the link is destructive: focus starts on Keep duplicate.
      primaryVariant="destructive"
      cancelLabel="Keep duplicate"
      blockedReason={null}
      returnFocus={returnFocus}
      onSubmit={() => {
        if (status) onConfirm(status);
      }}
    />
  );
}
