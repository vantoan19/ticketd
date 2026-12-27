/**
 * What an answer in a discussion's Chat led to, under the answer: the change to
 * read, a ticket made from it, and the rest of the answer's actions.
 */
import { useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useDiscussionResults } from "@/features/chats/use-agent-records";
import { CreateTicketForm, Outcomes } from "@/features/discussions/Outcomes";
import "@/features/discussions/discussions.css";
import "./agent-chat.css";

export function AgentResults({
  discussionId,
  conclusion,
  readOnly,
  onReview,
  onOpenTicket,
  children,
}: {
  discussionId: string;
  /** The answer, which starts the new ticket's description. */
  conclusion: string;
  readOnly: boolean;
  /** Opens the discussion, where the change is compared and recorded. */
  onReview: () => void;
  onOpenTicket: ((reference: string) => void) | undefined;
  /** The answer's other actions, at the end of the row. */
  children: ReactNode;
}) {
  const { review, outcomes, reload } = useDiscussionResults(discussionId);
  const [creating, setCreating] = useState(false);
  return (
    <div className="agent-results">
      <div className="agent-results-row">
        {review && (
          <Button
            type="button"
            variant="edge"
            size="xs"
            data-review=""
            onClick={onReview}
          >
            <DesktopIcon name="FilePenLine" size={14} />
            {review}
            <DesktopIcon name="ChevronRight" size={14} />
          </Button>
        )}
        {!readOnly && (
          <Button
            type="button"
            variant="ghost"
            size="control"
            aria-expanded={creating}
            onClick={() => setCreating(true)}
          >
            <DesktopIcon name="Plus" size={14} />
            Create ticket
          </Button>
        )}
        {children}
      </div>
      <Outcomes outcomes={outcomes} onOpenTicket={onOpenTicket} />
      {creating && (
        <CreateTicketForm
          discussionId={discussionId}
          conclusion={conclusion}
          onSaved={() => {
            setCreating(false);
            reload();
          }}
          onCancel={() => setCreating(false)}
        />
      )}
    </div>
  );
}
