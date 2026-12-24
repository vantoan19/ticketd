import type { ComponentProps } from "react";
import { CircleCheck, CircleMinus } from "lucide-react";
import { DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { DocumentEditor } from "@/features/documents/DocumentEditor";
import type { Document } from "@/features/documents/api";
import { useWrote } from "@/lib/workspace-reads";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import { instructions, useWorkspaceInstructions } from "./api";
import { useInstructionTrash } from "./use-instruction-trash";
import "./workflow-guide-dialog.css";

export function WorkflowGuideReader({
  onAction,
  ...editor
}: Omit<ComponentProps<typeof DocumentEditor>, "workflowGuide" | "initial"> & {
  onAction: (goal: string, action: () => Promise<unknown>) => void;
  initial: Document;
}) {
  const { changeGuideTrash } = useInstructionTrash();
  return (
    <DocumentEditor
      {...editor}
      workflowGuide={{
        menuItem: (
          <WorkflowGuideMenuItem id={editor.initial.id} onAction={onAction} />
        ),
        setTrashed: changeGuideTrash,
      }}
    />
  );
}

function WorkflowGuideMenuItem({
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
            if (active) await instructions.stopGuide(id, requestId);
            else await instructions.chooseGuide(id, requestId);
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
