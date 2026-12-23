/** The way back from a discussion's Chat to the passage or File location it is about. */
import { useContext, useState } from "react";
import { ArrowLeft } from "lucide-react";
import { Button } from "@/components/ui/button";
import { AttachmentPreview } from "@/features/attachments/AttachmentPreview";
import { DocumentNavigation } from "@/features/documents/navigation";
import type { ChatSource } from "@/lib/api/agent-requests";
import { returnToDiscussion } from "./return-to";

export function DiscussionCrumb({ source }: { source: ChatSource }) {
  const openDocument = useContext(DocumentNavigation);
  const [viewing, setViewing] = useState(false);
  const { kind, id } = source.source;
  const file = kind === "attachment";
  return (
    <>
      <Button
        variant="ghost"
        size="xs"
        aria-label={file ? "Back to the File" : "Back to the passage"}
        onClick={() => {
          returnToDiscussion({
            sourceId: id,
            discussionId: source.discussion_id,
          });
          if (file) setViewing(true);
          else openDocument?.(id);
        }}
      >
        <ArrowLeft aria-hidden />
        {file ? "File" : "Document"}
        <span aria-hidden="true">/</span>
      </Button>
      {viewing && (
        <AttachmentPreview target={{ id }} onClose={() => setViewing(false)} />
      )}
    </>
  );
}
