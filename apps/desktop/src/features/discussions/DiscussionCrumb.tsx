/** The way back from a discussion's Chat to the passage it is about. */
import { useContext } from "react";
import { ArrowLeft } from "lucide-react";
import { Button } from "@/components/ui/button";
import { DocumentNavigation } from "@/features/documents/navigation";
import type { ChatSource } from "@/lib/api/agent-requests";
import { returnToDiscussion } from "./return-to";

export function DiscussionCrumb({ source }: { source: ChatSource }) {
  const openDocument = useContext(DocumentNavigation);
  return (
    <Button
      variant="ghost"
      size="xs"
      aria-label="Back to the passage"
      onClick={() => {
        returnToDiscussion({
          documentId: source.document_id,
          discussionId: source.discussion_id,
        });
        openDocument?.(source.document_id);
      }}
    >
      <ArrowLeft aria-hidden />
      Document
      <span aria-hidden="true">/</span>
    </Button>
  );
}
