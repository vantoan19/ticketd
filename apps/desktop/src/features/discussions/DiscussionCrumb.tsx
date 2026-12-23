/** The way back from a discussion's Chat to the passage it is about. */
import { useContext } from "react";
import { ArrowLeft } from "lucide-react";
import { Button } from "@/components/ui/button";
import { DocumentNavigation } from "@/features/documents/navigation";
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
  const reference = source.ticket_reference;
  return (
    <Button
      variant="ghost"
      size="xs"
      aria-label="Back to the passage"
      onClick={() => {
        returnToDiscussion({
          sourceId: recordOf(source.source),
          discussionId: source.discussion_id,
        });
        if (reference) openTicket?.(reference);
        else openDocument?.(source.source.id);
      }}
    >
      <ArrowLeft aria-hidden />
      {reference ?? "Document"}
      <span aria-hidden="true">/</span>
    </Button>
  );
}
