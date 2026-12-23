/**
 * Says when an Agent's earlier Chat cannot be continued here. It only reads: work starts
 * when the person sends, never because this is on screen.
 */
import { useEffect, useState } from "react";
import {
  discussionHistory,
  type DiscussionHistory,
} from "@/lib/api/discussion-history";

const FRESH = "Asking again starts a new Chat with the thread shown here.";
const NOTICES: Partial<Record<DiscussionHistory, string>> = {
  not_on_this_computer: `The Agent's Chat isn't on this computer. ${FRESH} Comments not yet synced are missing.`,
  restored: `This Chat came back from a backup. ${FRESH}`,
};

export function ContinuationNotice({
  discussionId,
  reloadKey,
}: {
  discussionId: string;
  reloadKey: string;
}) {
  const [notice, setNotice] = useState<string | null>(null);

  useEffect(() => {
    let stale = false;
    discussionHistory(discussionId).then(
      (history) => {
        if (!stale) setNotice(NOTICES[history] ?? null);
      },
      // The thread itself still reads; a send decides again in the core.
      () => {
        if (!stale) setNotice(null);
      },
    );
    return () => {
      stale = true;
    };
  }, [discussionId, reloadKey]);

  return notice && <p className="text-muted-foreground text-xs">{notice}</p>;
}
