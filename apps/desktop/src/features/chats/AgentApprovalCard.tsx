/** An approval in a discussion's Chat, answered where it is read. */
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { useDeliberatePress } from "@/features/agents/use-deliberate-press";
import { IssueButton, IssueCard } from "@/features/chats/AgentIssueCard";
import type { RequestAnswer } from "@/features/chats/client";
import { isDenyOption, type PendingRequest } from "@/features/chats/model";
import type { QuestionDrafts } from "@/features/chats/question-drafts";
import { useRequestAnswer } from "@/features/chats/use-request-answer";

export function AgentApprovalCard({
  request,
  title,
  drafts,
  onAnswer,
}: {
  request: PendingRequest;
  title: string;
  drafts: QuestionDrafts;
  onAnswer: (answer: RequestAnswer) => Promise<void | false>;
}) {
  // One approval can stand where another was just answered.
  const { takes, ...press } = useDeliberatePress(true);
  const { submit, sending, error } = useRequestAnswer(request.id, drafts, {
    onAnswer,
    onSent: (_origin, settle) => settle(),
  });
  const options = [...request.options].sort(
    (a, b) => Number(isDenyOption(a)) - Number(isDenyOption(b)),
  );
  const command = request.command || request.subject;
  return (
    <IssueCard
      icon="approval"
      title={title}
      text={request.reason}
      actions={options.map((option, index) => (
        <IssueButton
          key={option.id}
          primary={index === 0 && !isDenyOption(option)}
          busy={sending !== null}
          {...press}
          onClick={(event) => {
            if (takes(event)) submit({ option_id: option.id });
          }}
        >
          {option.label}
        </IssueButton>
      ))}
    >
      {request.subject && request.subject !== command && (
        <p>{request.subject}</p>
      )}
      {request.folder && (
        <div className="agent-issue-folder">
          <DesktopIcon name="Folder" size={16} />
          <span>{request.folder}</span>
        </div>
      )}
      {command && <code>{command}</code>}
      {error && <FailureAlert size="compact" failure={error.failure} />}
    </IssueCard>
  );
}
