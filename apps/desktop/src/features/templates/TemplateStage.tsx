import { useLayoutEffect, useRef, useState } from "react";
import { MessageSquare } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { CommentRow, Timeline } from "@/components/ui/timeline";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { AgentFace } from "@/features/agents/AgentFace";
import { TicketTypeMark } from "@/features/ticket-types/TicketTypeMark";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { ExampleDecision } from "./ExampleDecision";
import { RouteArt } from "./RouteArt";
import {
  holderOf,
  workflowOf,
  type Template,
  type TemplateStep,
} from "./template-file";

export function StepOwner({
  template,
  step,
}: {
  template: Template;
  step: TemplateStep;
}) {
  const steps =
    template.data.workflows.find((entry) => entry.steps.includes(step))
      ?.steps ?? [];
  const name = holderOf(steps, steps.indexOf(step));
  if (name)
    return (
      <span className="tpl-step-who">
        <AgentFace agent={agentNamed(template, name)} size={18} />
        {name}
      </span>
    );
  return (
    <span className="tpl-step-who">
      {step.who === "you" && (
        <>
          <span className="tpl-you">
            <DesktopIcon name="UserRound" size={14} />
          </span>
          You
        </>
      )}
      {step.who === "holder" && "Whoever has it"}
    </span>
  );
}

const agentNamed = (template: Template, name: string) => ({
  id: name,
  avatar:
    template.data.agents.find((agent) => agent.name === name)?.picture ?? "",
});

/** The way a ticket goes, beside an example that stays here. */
export function TemplateStage({
  template,
  type,
}: {
  template: Template;
  type: string | undefined;
}) {
  const workflow = workflowOf(template, type);
  const steps = workflow?.steps ?? [];
  const [at, setAt] = useState(0);
  const [shownFor, setShownFor] = useState(workflow);
  if (shownFor !== workflow) {
    setShownFor(workflow);
    setAt(0);
  }
  const step = steps[at];
  const body = useRef<HTMLDivElement>(null);
  // The ticket opens at what was asked and the card to review sits at the top;
  // otherwise the newest words are read.
  useLayoutEffect(() => {
    const element = body.current;
    if (element)
      element.scrollTop =
        at === 0 || step?.who === "you" ? 0 : element.scrollHeight;
  }, [step, at]);
  if (!workflow || !step) return null;
  const example =
    template.data.examples.find((entry) => entry.type === type) ??
    template.data.examples[0];
  const kind = template.data.types.find((entry) => entry.name === type);
  const reviewing = step.who === "you" && at > 0 ? example?.result : undefined;
  const values = Object.entries(example?.fields ?? {}).flatMap(
    ([name, value]): [string, string][] =>
      typeof value === "string" || typeof value === "number"
        ? [[name, String(value)]]
        : [],
  );
  // The last Agent before you wrote what you review.
  const reviewer = steps
    .slice(0, at)
    .map((_, index) => holderOf(steps, index))
    .filter(Boolean)
    .at(-1);
  // What each Agent said, up to where the ticket stands now.
  const said = steps.slice(0, at + 1).flatMap((entry, index) => {
    const words = example?.says[index];
    if (!words) return [];
    return [
      {
        entry,
        words,
        speaker: holderOf(steps, index),
        outcome: index < at ? Object.keys(entry.on ?? {})[0] : undefined,
      },
    ];
  });
  const done = steps.findIndex((entry) => entry.kind === "Done");
  return (
    <div className="tpl-stage" data-tag-color={template.data.color}>
      <div className="tpl-story">
        <div className="tpl-way">
          <RouteArt template={template} ticket={{ steps, at }} />
          <div
            className="tpl-steps"
            role="radiogroup"
            aria-label={`Steps of ${workflow.name}`}
          >
            {steps.map((entry, index) => (
              <button
                key={entry.name}
                type="button"
                role="radio"
                aria-checked={index === at}
                data-state={index === at ? "checked" : "unchecked"}
                className="tpl-step"
                tabIndex={index === at ? 0 : -1}
                onClick={() => setAt(index)}
                onKeyDown={(event) => {
                  const by = { ArrowDown: 1, ArrowUp: -1 }[event.key];
                  if (!by) return;
                  event.preventDefault();
                  const next = (index + by + steps.length) % steps.length;
                  setAt(next);
                  const row = event.currentTarget.parentElement;
                  (row?.children[next] as HTMLElement | undefined)?.focus();
                }}
              >
                <StatusIcon
                  status={entry.kind}
                  color={entry.color}
                  decorative
                />
                <span>{entry.name}</span>
                <StepOwner template={template} step={entry} />
              </button>
            ))}
          </div>
        </div>
        {example && (
          <article className="tpl-ticket" aria-label="Example ticket">
            <header>
              <h3>{example.title}</h3>
              <div className="tpl-chips">
                <span className="tpl-chip">
                  <StatusIcon
                    status={step.kind}
                    color={step.color}
                    decorative
                  />
                  {step.name}
                </span>
                {kind && (
                  <span className="tpl-chip">
                    <TicketTypeMark
                      type={{
                        id: kind.name,
                        name: kind.name,
                        icon: kind.icon ?? "shapes",
                        color: kind.color ?? "neutral",
                      }}
                    />
                  </span>
                )}
                {values.map(([name, value]) => (
                  <ExampleChip
                    key={name}
                    label={value}
                    color={
                      template.data.fields.find((field) => field.name === name)
                        ?.options?.[value]
                    }
                  />
                ))}
                {example.tags.map((tag) => (
                  <ExampleChip
                    key={tag}
                    label={tag}
                    color={
                      template.data.tags.find((entry) => entry.name === tag)
                        ?.color
                    }
                  />
                ))}
              </div>
            </header>
            <div
              ref={body}
              className="tpl-ticket-body"
              tabIndex={0}
              role="group"
              aria-label="What happened to the example ticket"
            >
              {reviewing && (
                <ExampleDecision
                  result={reviewing}
                  agent={
                    reviewer
                      ? {
                          name: reviewer,
                          picture: agentNamed(template, reviewer).avatar,
                        }
                      : null
                  }
                  onDone={() => setAt(done >= 0 ? done : at)}
                  onChange={() => setAt(at - 1)}
                />
              )}
              {example.ask && <p className="tpl-ask">{example.ask}</p>}
              {said.length > 0 && (
                <Timeline>
                  {said.map(({ entry, words, speaker, outcome }) => (
                    <CommentRow
                      key={entry.name}
                      icon={MessageSquare}
                      mark={
                        speaker ? (
                          <AgentFace
                            agent={agentNamed(template, speaker)}
                            size={18}
                          />
                        ) : undefined
                      }
                      label={`${speaker ?? "Update"} at ${entry.name}`}
                      header={
                        <>
                          {speaker && <strong>{speaker}</strong>}
                          <span>{entry.name}</span>
                        </>
                      }
                      time={outcome}
                    >
                      <p className="tpl-says">{words}</p>
                    </CommentRow>
                  ))}
                </Timeline>
              )}
            </div>
            <footer>
              <span>
                Example · {at + 1} of {steps.length}
              </span>
              {!reviewing && (
                <Button
                  type="button"
                  variant="outline"
                  size="compact"
                  onClick={() => setAt((at + 1) % steps.length)}
                >
                  {at + 1 === steps.length ? "Start again" : "Next step"}
                  <DesktopIcon name="ArrowRight" size={14} />
                </Button>
              )}
            </footer>
          </article>
        )}
      </div>
    </div>
  );
}

function ExampleChip({
  label,
  color,
}: {
  label: string;
  color: string | undefined;
}) {
  return (
    <span className="tpl-chip">
      <span className="tpl-chip-mark" aria-hidden="true">
        <i data-color={color} />
      </span>
      {label}
    </span>
  );
}
