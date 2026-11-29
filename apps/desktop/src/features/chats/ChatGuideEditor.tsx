import type { Document } from "@/features/documents/api";
import { InstructionsEditor } from "@/features/instructions/InstructionsEditor";
import { useWorkspaceInstructions } from "@/features/instructions/api";

export function ChatGuideEditor({
  document,
  onClose,
  resolveReturnFocus,
}: {
  document: Document;
  onClose: () => void;
  resolveReturnFocus: () => HTMLElement | null;
}) {
  const { value } = useWorkspaceInstructions();
  return (
    <InstructionsEditor
      document={document}
      activeGuideId={value?.active_guide_id ?? null}
      onClose={onClose}
      resolveReturnFocus={resolveReturnFocus}
    />
  );
}
