/** The way back from a discussion's Chat to the passage it is about. */
import { useContext } from "react";
import { ArrowLeft } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import type { ChatSource } from "@/lib/api/agent-requests";
import { returnToDiscussion } from "./return-to";

export function DiscussionCrumb({ source }: { source: ChatSource }) {
  const openDocument = useContext(DocumentNavigation);
  const openPlan = useContext(PlanNavigation);
  const { kind, id } = source.source;
  const onPlan = kind === "plan";
  return (
    <Button
      variant="ghost"
      size="xs"
      aria-label={onPlan ? "Back to the Plan" : "Back to the passage"}
      onClick={() => {
        returnToDiscussion({
          sourceId: id,
          discussionId: source.discussion_id,
        });
        if (onPlan) openPlan?.(id);
        else openDocument?.(id);
      }}
    >
      <ArrowLeft aria-hidden />
      {onPlan ? "Plan" : "Document"}
      <span aria-hidden="true">/</span>
    </Button>
  );
}
