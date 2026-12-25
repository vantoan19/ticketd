import { useCallback, useEffect, useState } from "react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  changeLines,
  type Line,
  type Names,
} from "@/features/agents/change-lines";
import {
  proposalsClient,
  type Proposal,
  type ProposalReview,
} from "@/features/agents/proposals-client";
import { proposalsRead } from "@/features/agents/reads";
import { TextChanges } from "@/features/agents/TextChanges";
import {
  automationsClient,
  stepPaths,
  type AutomationStep,
} from "@/features/automations/client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useOnWorkspaceChange } from "@/lib/workspace-change";
import { useRead, useWrote } from "@/lib/workspace-reads";
import "@/features/agents/proposals.css";

function title({ change }: Proposal, lines: Line[]): string {
  if (change.kind === "automation")
    return change.definition.name || "New Automation";
  if (!change.agent_id) return `New Agent ${change.changes.name ?? ""}`;
  const [only, more] = lines;
  return only && !more
    ? `Update ${only.label.toLowerCase()}`
    : "Update profile";
}

/** What accepting reaches beyond the settings shown. */
function effects({
  proposal,
  automations,
  switches_off,
}: ProposalReview): string | null {
  const { change } = proposal;
  if (change.kind === "automation") {
    if (!change.automation_id)
      return "It arrives switched off. Switch it on in Automations.";
    return switches_off
      ? "This switches the Automation off until you switch it on again."
      : null;
  }
  if (!change.agent_id) return null;
  const reached = ["new Chats", ...automations.map((item) => item.name)];
  return `Applies to ${reached.join(" and ")}.`;
}

function Suggestion({
  proposal,
  names,
  agentId,
  onDecided,
  onStayedOff,
}: {
  proposal: Proposal;
  names: Names;
  agentId?: string | undefined;
  onDecided: () => void;
  onStayedOff: (name: string) => void;
}) {
  const [review, setReview] = useState<ProposalReview | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [busy, setBusy] = useState(false);
  const [kept, setKept] = useState<string | null>(null);
  const [enabling, setEnabling] = useState(false);
  const { id, change } = proposal;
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
  const accept = (seen: string) =>
    proposalsClient.accept(id, seen).then((applied) => {
      setKept(applied.unattended_kept);
      return applied;
    });

  const lines = changeLines(change, names);
  const current = review?.current
    ? changeLines(review.current, names)
    : undefined;
  const was = (label: string) =>
    current?.find((line) => line.label === label)?.text;
  // An Automation is sent whole; show what differs.
  const differing = lines.filter((line) => was(line.label) !== line.text);
  const automation = change.kind === "automation" ? change.definition : null;
  const isNew =
    change.kind === "automation" ? !change.automation_id : !change.agent_id;
  const startsItself =
    isNew && automation?.trigger && automation.trigger.kind !== "by_hand";
  const starts = lines.find((line) => line.label === "Starts")?.text;
  const heading = title(proposal, differing);
  const runner =
    (automation &&
      agentsRunBy(automation.steps).map(names.agent).join(" and ")) ||
    "It";
  const onlyRunsThisAgent = agentId && `Run ${names.agent(agentId)}`;
  // "Off" and "Add switched off" already say what a new Automation does.
  const effect = review && !startsItself ? effects(review) : null;

  return (
    <section className="agent-suggestion" aria-label={heading}>
      <header>
        <DesktopIcon
          name={automation ? "Workflow" : "NotebookPen"}
          size="inherit"
        />
        <h2>{heading}</h2>
        <small>{automation && isNew ? "Off" : "Needs review"}</small>
      </header>
      {proposal.note && (
        <p className="agent-suggestion-note">{proposal.note}</p>
      )}
      {failure && <FailureAlert size="compact" failure={failure} />}
      {review && (
        <>
          {review.changed_since && (
            <Alert size="compact" tone="attention">
              <AlertDescription>
                This changed since it was suggested. It is compared with
                today’s.
              </AlertDescription>
            </Alert>
          )}
          {automation && isNew ? (
            <>
              <p className="agent-schedule-line">
                <DesktopIcon name="Clock3" />
                <span>{starts}</span>
                <span aria-hidden="true">·</span>
                <DesktopIcon name="Monitor" />
                <span>This desktop</span>
              </p>
              {lines
                .filter(
                  ({ label, text }) =>
                    (label === "Steps" && text !== onlyRunsThisAgent) ||
                    (label === "Conditions" && text !== "None"),
                )
                .map(({ label, text }) => (
                  <pre key={label} className="agent-suggestion-steps">
                    {text}
                  </pre>
                ))}
            </>
          ) : (
            differing.map(({ label, text }) => (
              <div key={label} className="agent-suggestion-field">
                {differing.length > 1 && <h3>{label}</h3>}
                <TextChanges marks before={was(label) ?? ""} after={text} />
              </div>
            ))
          )}
          {effect && <p className="agent-suggestion-effect">{effect}</p>}
          {kept && (
            <Alert size="compact" tone="attention">
              <AlertDescription>
                Automations keep the Chat app they had. {kept}
              </AlertDescription>
            </Alert>
          )}
          <div className="agent-suggestion-actions">
            {startsItself ? (
              <>
                <Button
                  variant="edge"
                  size="control"
                  disabled={busy}
                  onClick={() => setEnabling(true)}
                >
                  Enable Automation…
                </Button>
                <Button
                  variant="ghost-foreground"
                  size="control"
                  disabled={busy}
                  onClick={() =>
                    decide(accept(review.seen), "add the Automation")
                  }
                >
                  Add switched off
                </Button>
              </>
            ) : (
              <Button
                size="control"
                disabled={busy}
                onClick={() =>
                  decide(accept(review.seen), "apply the suggestion")
                }
              >
                {!isNew
                  ? "Apply change"
                  : automation
                    ? "Add Automation"
                    : "Create Agent"}
              </Button>
            )}
            <Button
              variant="ghost-foreground"
              size="control"
              disabled={busy}
              onClick={() =>
                decide(proposalsClient.decline(id), "decline the suggestion")
              }
            >
              Decline
            </Button>
          </div>
          <DialogShell
            variant="centered"
            size="sm"
            open={enabling}
            onOpenChange={setEnabling}
            title={`Enable ${heading}?`}
            primaryLabel="Enable Automation"
            blockedReason={null}
            busy={busy}
            onSubmit={() => {
              setEnabling(false);
              decide(
                accept(review.seen).then((applied) =>
                  automationsClient
                    .setAutomationEnabled(applied.target_id, true)
                    .then(
                      (saved) => saved.enabled || onStayedOff(heading),
                      () => onStayedOff(heading),
                    ),
                ),
                "add the Automation",
              );
            }}
          >
            <p className="agent-enable-note">
              {runner} will run {starts?.replace(/^Every/, "every")} on this
              desktop. This gives it permission to start without a message from
              you.
            </p>
          </DialogShell>
        </>
      )}
    </section>
  );
}

/** Changes Agents have suggested, each waiting for the person. */
export function Suggestions({
  proposals,
  names,
  agentId,
  onDecided,
  empty = true,
}: {
  proposals: readonly Proposal[];
  names: Names;
  /** The Agent whose page shows them. */
  agentId?: string;
  onDecided: () => void;
  /** Say so when nothing waits. */
  empty?: boolean;
}) {
  const [stayedOff, setStayedOff] = useState<string | null>(null);
  return (
    <div className="agent-suggestions">
      {stayedOff && (
        <Alert size="compact" tone="attention">
          <AlertDescription>
            {stayedOff} was added but is still off. Open Automations to see what
            it needs.
          </AlertDescription>
        </Alert>
      )}
      {empty && proposals.length === 0 && (
        <EmptyState
          size="inline"
          plain
          description="No suggestions to review."
        />
      )}
      {proposals.map((proposal) => (
        <Suggestion
          key={proposal.id}
          proposal={proposal}
          names={names}
          agentId={agentId}
          onDecided={onDecided}
          onStayedOff={setStayedOff}
        />
      ))}
    </div>
  );
}

/** The Agents an Automation's steps run, on every path. */
function agentsRunBy(steps: AutomationStep[]): string[] {
  return steps.flatMap((step) => {
    const paths = stepPaths(step);
    return [
      ...(step.kind === "run_agent" && step.agent_id ? [step.agent_id] : []),
      ...agentsRunBy(paths.yes ?? []),
      ...agentsRunBy(paths.no ?? []),
      ...agentsRunBy(paths.on_failure ?? []),
    ];
  });
}

/** Whose Suggestions a proposal is; none for one that no saved Agent holds. */
function agentsOf({ change }: Proposal): string[] {
  if (change.kind === "agent") return change.agent_id ? [change.agent_id] : [];
  return agentsRunBy(change.definition.steps);
}

/**
 * One Agent's suggestions, and after them those for a new Agent or an Automation
 * no saved Agent runs: they have no page of their own.
 */
export function AgentSuggestions({
  agentId,
  names,
}: {
  agentId: string;
  names: Names;
}) {
  const wrote = useWrote();
  const proposals = useRead(proposalsRead, null);
  const all = proposals.value ?? [];
  const own = all.filter((item) => agentsOf(item).includes(agentId));
  const loose = all.filter((item) => agentsOf(item).length === 0);
  // An accepted one changes an Agent or an Automation too.
  const decided = () => void wrote();
  if (!proposals.value)
    return proposals.failure ? (
      <FailureAlert size="compact" failure={proposals.failure} />
    ) : null;
  return (
    <>
      <Suggestions
        proposals={own}
        names={names}
        agentId={agentId}
        onDecided={decided}
        empty={loose.length === 0}
      />
      {loose.length > 0 && (
        <section className="agent-loose" aria-label="Not for one Agent">
          <h2>Not for one Agent</h2>
          <Suggestions
            proposals={loose}
            names={names}
            onDecided={decided}
            empty={false}
          />
        </section>
      )}
    </>
  );
}
