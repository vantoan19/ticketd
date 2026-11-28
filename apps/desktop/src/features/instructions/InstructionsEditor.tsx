import { BookOpenText } from "lucide-react";
import { useContext, type ComponentProps, type ReactNode } from "react";
import { StatusDot } from "@/components/ui/status-dot";
import { DocumentEditor } from "@/features/documents/DocumentEditor";
import type { Document } from "@/features/documents/api";
import {
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import { TicketNavigation } from "@/features/tickets/navigation";
import { useWrote } from "@/lib/workspace-reads";

type Capture = NonNullable<
  ComponentProps<typeof DocumentEditor>["modalCapture"]
>;

/** Edits a saved workflow guide or topic Document in Capture from any view. */
export function InstructionsEditor({
  document,
  activeGuideId,
  newlyCreated,
  metadata,
  onClose,
  headerActions,
  resolveReturnFocus,
}: {
  document: Document;
  activeGuideId: string | null;
  newlyCreated?: boolean;
  /** Topic timing or a guide's available action. */
  metadata?: ReactNode;
  onClose: () => void;
  headerActions?: Capture["headerActions"];
  resolveReturnFocus?: Capture["resolveReturnFocus"];
}) {
  const openDocument = useContext(DocumentNavigation);
  const openPlan = useContext(PlanNavigation);
  const openTicket = useContext(TicketNavigation);
  const wrote = useWrote();
  const isTopic = document.role?.kind === "instructions";
  return (
    <DocumentEditor
      key={document.id}
      initial={document}
      onClose={onClose}
      onSaved={() => void wrote()}
      {...(openDocument && { onOpenDocument: openDocument })}
      {...(openPlan && { onOpenPlan: openPlan })}
      {...(openTicket && { onOpenTicket: openTicket })}
      modalCapture={{
        title: isTopic ? "Instructions" : "Workflow guide",
        icon: BookOpenText,
        readOnlyTitle: isTopic,
        ...(newlyCreated && { newlyCreated }),
        ...(headerActions && { headerActions }),
        ...(resolveReturnFocus && { resolveReturnFocus }),
        metadata:
          metadata ??
          (!isTopic &&
            (activeGuideId === document.id ? (
              <span className="document-meta-part">
                <StatusDot tone="positive" size={6} />
                Active workflow guide
              </span>
            ) : (
              "Workflow guide"
            ))),
      }}
    />
  );
}
