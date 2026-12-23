import { useCallback, useEffect, useState } from "react";
import { ArrowLeft } from "lucide-react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { changeLines, type Names } from "@/features/agents/change-lines";
import {
  proposalsClient,
  type Proposal,
  type ProposalReview,
} from "@/features/agents/proposals-client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useOnWorkspaceChange } from "@/lib/workspace-change";
import "@/features/agents/proposals.css";

function title({ change }: Proposal, names: Names): string {
  if (change.kind === "agent")
    return change.agent_id
      ? `Change ${names.agent(change.agent_id)}`
      : `New Agent ${change.changes.name ?? ""}`;
  const name = change.definition.name || "New Automation";
  return change.automation_id ? `Change ${name}` : `New Automation ${name}`;
}

/** What accepting reaches beyond the settings shown. */
function effects({
  proposal,
  automations,
  switches_off,
}: ProposalReview): string[] {
  const { change } = proposal;
  if (change.kind === "automation") {
    if (!change.automation_id)
      return ["It arrives switched off. Switch it on in Automations."];
    return switches_off
      ? ["This switches the Automation off until you switch it on again."]
      : [];
  }
  if (automations.length === 0) return [];
  return [
    `Also changes ${automations.map((item) => item.name).join(", ")} from the next run.`,
  ];
}

function Suggestion({
  proposal,
  names,
  onDecided,
}: {
  proposal: Proposal;
  names: Names;
  onDecided: () => void;
}) {
  const [review, setReview] = useState<ProposalReview | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [busy, setBusy] = useState(false);
  const [kept, setKept] = useState<string | null>(null);
  const { id } = proposal;
  const load = useCallback(() => {
    proposalsClient
      .review(id)
      .then(setReview, (error: unknown) =>
        setFailure(describeFailure(error, "open the suggestion")),
      );
  }, [id]);
  useEffect(load, [load]);
  useOnWorkspaceChange(load);

  const decide = (decision: Promise<unknown>, doing: string) => {
    setBusy(true);
    setFailure(null);
    decision.then(
      () => {
        setBusy(false);
        onDecided();
      },
      (error: unknown) => {
        setBusy(false);
        setFailure(describeFailure(error, doing));
        // Show what there is to accept now.
        load();
      },
    );
  };

  const before = review?.current && changeLines(review.current, names);
  return (
    <article className="suggestion" aria-label={title(proposal, names)}>
      <h3>{title(proposal, names)}</h3>
      {proposal.note && <p className="agent-hint">{proposal.note}</p>}
      {failure && <FailureAlert size="compact" failure={failure} />}
      {review && (
        <>
          {review.changed_since && (
            <Alert size="compact" tone="attention">
              <AlertDescription>
                This changed since it was suggested. “Now” shows today’s.
              </AlertDescription>
            </Alert>
          )}
          <dl>
            {changeLines(review.proposal.change, names).map(
              ({ label, text }) => {
                const now = before?.find((line) => line.label === label)?.text;
                // An Automation is sent whole; show what differs.
                if (now === text) return null;
                return (
                  <div key={label}>
                    <dt>{label}</dt>
                    {now !== undefined && (
                      <dd className="suggestion-now">
                        <span>Now</span>
                        <pre>{now || "Empty"}</pre>
                      </dd>
                    )}
                    <dd>
                      <span>Suggested</span>
                      <pre>{text || "Empty"}</pre>
                    </dd>
                  </div>
                );
              },
            )}
          </dl>
          {effects(review).map((effect) => (
            <p key={effect} className="agent-hint">
              {effect}
            </p>
          ))}
          {kept && (
            <Alert size="compact" tone="attention">
              <AlertDescription>
                Automations keep the Chat app they had. {kept}
              </AlertDescription>
            </Alert>
          )}
          <div className="suggestion-actions">
            <Button
              variant="outline"
              size="sm"
              disabled={busy}
              onClick={() =>
                decide(proposalsClient.decline(id), "decline the suggestion")
              }
            >
              Decline
            </Button>
            <Button
              size="sm"
              disabled={busy}
              onClick={() =>
                decide(
                  proposalsClient
                    .accept(id, review.seen)
                    .then((applied) => setKept(applied.unattended_kept)),
                  "accept the suggestion",
                )
              }
            >
              Accept
            </Button>
          </div>
        </>
      )}
    </article>
  );
}

/** Changes Agents have suggested, each waiting for the person. */
export function Suggestions({
  proposals,
  names,
  onDecided,
  onBack,
}: {
  proposals: readonly Proposal[];
  names: Names;
  onDecided: () => void;
  onBack: () => void;
}) {
  return (
    <section className="ticket-detail chat-pane" aria-label="Suggestions">
      <div className="detail-header">
        <div className="detail-title-group">
          <IconButton label="Back" onClick={onBack}>
            <ArrowLeft aria-hidden />
          </IconButton>
          <h2 className="chat-head-title">Suggestions</h2>
        </div>
      </div>
      <div className="agent-form">
        <div className="agent-column">
          {proposals.length === 0 && (
            <EmptyState size="hint" description="Nothing waits for you." />
          )}
          {proposals.map((proposal) => (
            <Suggestion
              key={proposal.id}
              proposal={proposal}
              names={names}
              onDecided={onDecided}
            />
          ))}
        </div>
      </div>
    </section>
  );
}
