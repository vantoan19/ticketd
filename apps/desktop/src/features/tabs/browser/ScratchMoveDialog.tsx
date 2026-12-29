import { DialogShell } from "@/components/ui/dialog-shell";
import type { ScratchMoveRequest } from "@/lib/api/scratch-browser";
import { ScratchMovePicker, type ScratchMoveTarget } from "./ScratchMovePicker";

export function ScratchMoveDialog({
  request,
  onClose,
  onPick,
}: {
  request: ScratchMoveRequest;
  onClose: () => void;
  onPick: (target: ScratchMoveTarget) => void;
}) {
  return (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title="Move to Chat, ticket or Plan"
      size="sm"
      description={<span data-transfer-url="">{request.url}</span>}
      primaryLabel={null}
      blockedReason={null}
      onSubmit={() => {}}
    >
      <ScratchMovePicker onPick={onPick} />
    </DialogShell>
  );
}
