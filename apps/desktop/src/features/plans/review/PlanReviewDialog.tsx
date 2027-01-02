import { useId, useState } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { agentsRead } from "@/features/agents/reads";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import type { PlanReview } from "@/lib/api/plan-reviews";
import { useRead } from "@/lib/workspace-reads";
import { planReviewRead } from "./reads";
import { useReviewChange } from "./use-review-change";
import { onceSentence } from "./words";
import "./plan-review.css";

const CHOICES = [
  {
    once: false,
    label: "Ticket by ticket",
    help: "An Agent checks each one first. Then it waits for you.",
  },
  {
    once: true,
    label: "Once, at the end",
    help: "Agents close the tickets they checked. When the last one is done, you get one report of the result.",
  },
] as const;

type DialogProps = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onExitComplete?: () => void;
  resolveReturnFocus?: () => HTMLElement | null;
};

export function PlanReviewDialog({
  planId,
  ...dialog
}: DialogProps & { planId: string }) {
  const { open } = dialog;
  const read = useRead(planReviewRead, planId, { active: open });
  if (!read.value)
    return (
      <DialogShell
        {...dialog}
        title="How do you want to review this Plan?"
        size="sm"
        primaryLabel="Save"
        blockedReason="Loading…"
        onSubmit={() => {}}
      >
        {read.failure && (
          <FailureState failure={read.failure} onRetry={read.retry} />
        )}
      </DialogShell>
    );
  return <ReviewChoice review={read.value} {...dialog} />;
}

function ReviewChoice({
  review,
  ...dialog
}: DialogProps & { review: PlanReview }) {
  const { open, onOpenChange } = dialog;
  const group = useId();
  const agentLabel = useId();
  const agents = useRead(agentsRead, null, { active: open }).value ?? [];
  const { change, busy, failure } = useReviewChange(review.plan_id);
  const catalog = useHarnessCatalog();
  const [once, setOnce] = useState(review.once);
  const [agent, setAgent] = useState(review.agent);

  async function save() {
    const saved = await change(
      { kind: "choose", once, agent },
      "change how you review this Plan",
    );
    if (saved) onOpenChange(false);
  }

  return (
    <DialogShell
      {...dialog}
      title="How do you want to review this Plan?"
      size="sm"
      primaryLabel="Save"
      blockedReason={
        busy
          ? "Saving…"
          : once && !agent
            ? "Choose who writes the report."
            : null
      }
      busy={busy}
      onSubmit={() => void save()}
      error={failure && <FailureAlert failure={failure} />}
    >
      <div className="plan-review-form">
        <fieldset className="plan-review-choices">
          <legend className="sr-only">How you review</legend>
          {CHOICES.map((choice) => (
            <label key={choice.label} className="plan-review-choice">
              <input
                type="radio"
                name={group}
                checked={once === choice.once}
                disabled={choice.once && !review.can_choose && !review.once}
                aria-describedby={`${group}-${choice.once}`}
                onChange={() => setOnce(choice.once)}
              />
              <span>{choice.label}</span>
              <small id={`${group}-${choice.once}`}>{choice.help}</small>
            </label>
          ))}
        </fieldset>
        {once && (
          <>
            <div className="plan-review-agent">
              <span id={agentLabel}>Who writes the report</span>
              <Select value={agent ?? ""} onValueChange={setAgent}>
                <SelectTrigger size="compact" aria-labelledby={agentLabel}>
                  <SelectValue placeholder="Choose an Agent" />
                </SelectTrigger>
                <SelectContent>
                  {agents.map(({ id, name, runs_with }) => {
                    // An app you drive cannot write a report by itself.
                    const app = catalog.find((h) => h.id === runs_with.harness);
                    const driven = app?.unattended === null;
                    return (
                      <SelectItem key={id} value={id} disabled={driven}>
                        {name}
                        {driven && ` · ${app.name} can’t work alone`}
                      </SelectItem>
                    );
                  })}
                </SelectContent>
              </Select>
            </div>
            {review.open.length > 0 && (
              <ul className="plan-review-changes" aria-label="What changes">
                {review.open.map((ticket) => (
                  <li key={ticket.reference}>{onceSentence(ticket)}</li>
                ))}
              </ul>
            )}
          </>
        )}
      </div>
    </DialogShell>
  );
}
