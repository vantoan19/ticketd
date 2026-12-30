import { DialogShell } from "@/components/ui/dialog-shell";
import type { ScratchMoveRequest } from "@/lib/api/scratch-browser";
import { ScratchMovePicker, type ScratchMoveTarget } from "./ScratchMovePicker";

export function ScratchMoveDialog({
  open,
  request,
  onClose,
  onPick,
}: {
  open: boolean;
  request: ScratchMoveRequest;
  onClose: () => void;
  onPick: (target: ScratchMoveTarget) => void;
}) {
  return (
    <DialogShell
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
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
