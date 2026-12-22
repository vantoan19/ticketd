/** The way back from a File discussion's Chat to the place it is about. */
import { useEffect, useState } from "react";
import { ArrowLeft } from "lucide-react";
import { z } from "zod";
import { Button } from "@/components/ui/button";
import { AttachmentPreview } from "@/features/attachments/AttachmentPreview";
import { invoke } from "@/lib/api/bridge-failure";

const sourceSchema = z.object({
  discussion_id: z.string(),
  source: z.object({ kind: z.literal("attachment"), id: z.string() }),
});

type FileSource = { discussionId: string; attachmentId: string };

/** The File discussion `chatId` answers on this desktop, or null. Reads only. */
export function useFileDiscussionSource(chatId: string | null) {
  const [found, setFound] = useState<({ chatId: string } & FileSource) | null>(
    null,
  );
  useEffect(() => {
    if (!chatId) return;
    let stale = false;
    invoke("chat_source", { chatId }).then(
      (value) => {
        const read = sourceSchema.safeParse(value);
        if (!stale && read.success)
          setFound({
            chatId,
            discussionId: read.data.discussion_id,
            attachmentId: read.data.source.id,
          });
      },
      // Without it the Chat only lacks its way back.
      () => {},
    );
    return () => {
      stale = true;
    };
  }, [chatId]);
  return found && found.chatId === chatId
    ? {
        discussionId: found.discussionId,
        attachmentId: found.attachmentId,
      }
    : null;
}

export function FileDiscussionCrumb({
  discussionId,
  attachmentId,
}: FileSource) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button
        variant="ghost"
        size="xs"
        aria-label="Back to the place"
        onClick={() => setOpen(true)}
      >
        <ArrowLeft aria-hidden />
        File
        <span aria-hidden="true">/</span>
      </Button>
      {open && (
        <AttachmentPreview
          target={{ id: attachmentId }}
          discussionId={discussionId}
          onClose={() => setOpen(false)}
        />
      )}
    </>
  );
}
