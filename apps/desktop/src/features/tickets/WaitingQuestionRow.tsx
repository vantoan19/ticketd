import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Reference } from "@/components/ui/reference";
import { Time } from "@/components/ui/time";
import { RecordAgentFace } from "@/features/agents/RecordAgentFace";
import { useEditingHarness } from "@/features/chats/editing-harness";
import { HarnessMark } from "@/features/chats/HarnessMark";
import type { NeedsInfoAttention } from "@/lib/api/inbox";

/** A question at Needs info, in the Inbox, with the way to answer it. */
export function WaitingQuestionRow({
  question,
  current,
  onAnswer,
}: {
  question: NeedsInfoAttention;
  /** Its ticket is the one open beside the Inbox. */
  current: boolean;
  onAnswer: () => void;
}) {
  const editingHarness = useEditingHarness();
  const harness = editingHarness(question.asked_by);
  return (
    <li>
      <div className="inbox-entry" aria-current={current || undefined}>
        <span className="inbox-dot" />
        <button
          type="button"
          className="inbox-ticket"
          onClick={onAnswer}
          onKeyDown={(event) => {
            // ↑/↓ move between rows, as in every Inbox row.
            if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
            event.preventDefault();
            const rows = [
              ...(event.currentTarget
                .closest(".inbox-body")
                ?.querySelectorAll<HTMLElement>(".inbox-ticket") ?? []),
            ];
            const index = rows.indexOf(event.currentTarget);
            rows[index + (event.key === "ArrowDown" ? 1 : -1)]?.focus();
          }}
        >
          <span className="inbox-title-line">
            <span className="inbox-icon">
              {question.agent_id ? (
                <RecordAgentFace id={question.agent_id} />
              ) : harness ? (
                <HarnessMark
                  harness={harness}
                  name={question.asked_by ?? ""}
                  decorative
                />
              ) : (
                <DesktopIcon name="Bot" size={14} />
              )}
            </span>
            <Reference>{question.reference}</Reference>
            <span className="inbox-title">{question.title}</span>
          </span>
          <span className="inbox-summary">
            {question.asked_by && question.question && (
              <>
                <span className="inbox-agent-name">{question.asked_by}</span>
                {": "}
              </>
            )}
            {question.question ?? "Waits for your answer"}
          </span>
        </button>
        {question.since && (
          <span className="inbox-trailing">
            <Time value={question.since} format="compact" focusable={false} />
          </span>
        )}
        <Button
          data-inbox-primary
          variant="secondary"
          size="compact"
          aria-label={`Answer ${question.reference}`}
          onClick={onAnswer}
        >
          Answer
        </Button>
      </div>
    </li>
  );
}
