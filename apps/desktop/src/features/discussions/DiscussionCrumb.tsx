/** The way back from a discussion's Chat to the passage or File location it is about. */
import { useContext, useState } from "react";
import { ArrowLeft } from "lucide-react";
import { Button } from "@/components/ui/button";
import { AttachmentPreview } from "@/features/attachments/AttachmentPreview";
import {
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import type { ChatSource } from "@/lib/api/agent-requests";
import { returnToDiscussion } from "./return-to";
import { recordOf } from "./surface";

export function DiscussionCrumb({
  source,
  openTicket,
}: {
  source: ChatSource;
  openTicket: ((reference: string) => void) | null;
}) {
  const openDocument = useContext(DocumentNavigation);
  const openPlan = useContext(PlanNavigation);
  const reference = source.ticket_reference;
  const [viewing, setViewing] = useState(false);
  const { kind, id } = source.source;
  const file = kind === "attachment";
  const plan = kind === "plan";
  const passage = plan ? "Back to the Plan" : "Back to the passage";
  return (
    <>
      <Button
        variant="ghost"
        size="xs"
        aria-label={file ? "Back to the File" : passage}
        onClick={() => {
          returnToDiscussion({
            sourceId: recordOf(source.source),
            discussionId: source.discussion_id,
          });
          if (file) setViewing(true);
          else if (plan) openPlan?.(id);
          else if (reference) openTicket?.(reference);
          else openDocument?.(id);
        }}
      >
        <ArrowLeft aria-hidden />
        {reference ?? (file ? "File" : plan ? "Plan" : "Document")}
        <span aria-hidden="true">/</span>
      </Button>
      {viewing && (
        <AttachmentPreview target={{ id }} onClose={() => setViewing(false)} />
      )}
    </>
  );
}
