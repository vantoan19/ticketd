import { CircleCheck, CircleMinus } from "lucide-react";
import { DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { useWrote } from "@/lib/workspace-reads";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import { instructions, useWorkspaceInstructions } from "./api";

export function WorkflowGuideMenuItem({
  id,
  onAction,
}: {
  id: string;
  onAction: (goal: string, action: () => Promise<unknown>) => void;
}) {
  const { value, current } = useWorkspaceInstructions();
  const wrote = useWrote();
  const blockedReason = editingBlockedReason(useWorkspaceState());
  if (!value) return null;

  const active = value.active_guide_id === id;
  const Icon = active ? CircleMinus : CircleCheck;
  return (
    <DropdownMenuItem
      disabled={!current || !!blockedReason}
      onSelect={() => {
        const requestId = crypto.randomUUID();
        onAction(
          active ? "stop using this workflow guide" : "use this workflow guide",
          async () => {
            await instructions.chooseGuide(active ? null : id, requestId);
            await wrote();
          },
        );
      }}
    >
      <Icon aria-hidden="true" />
      {active ? "Stop using this guide" : "Use this guide"}
    </DropdownMenuItem>
  );
}
