import { useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { AgentFace } from "@/features/agents/AgentFace";
import { TicketTypeMark } from "@/features/ticket-types/TicketTypeMark";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { RouteArt } from "./RouteArt";
import { workflowOf, type Template, type TemplateStep } from "./template-file";

function agentOf(step: TemplateStep) {
  return typeof step.who === "object" ? step.who.agent : null;
}

export function StepOwner({
  template,
  step,
}: {
  template: Template;
  step: TemplateStep;
}) {
  const name = agentOf(step);
  if (name) {
    const picture = template.data.agents.find(
      (agent) => agent.name === name,
    )?.picture;
    return (
      <span className="tpl-step-who">
        <AgentFace agent={{ id: name, avatar: picture ?? "" }} size={18} />
        {name}
      </span>
    );
  }
  return (
    <span className="tpl-step-who">
      {step.who === "you" && (
        <>
          <DesktopIcon name="UserRound" size={14} />
          You
        </>
      )}
      {step.who === "holder" && "Whoever has it"}
    </span>
  );
}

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
  if (!workflow || !step) return null;
  const example =
    template.data.examples.find((entry) => entry.type === type) ??
    template.data.examples[0];
  const kind = template.data.types.find((entry) => entry.name === type);
  const reviewing = step.who === "you" && at > 0 ? example?.result : undefined;
  const note = example?.says[at];
  const speaker = agentOf(step);
  return (
    <div className="tpl-stage" data-tag-color={template.data.color}>
      <div className="tpl-story">
        <div className="tpl-way">
          <RouteArt template={template} />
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
                {example.tags.map((tag) => (
                  <span key={tag} className="tpl-chip">
                    <i
                      aria-hidden="true"
                      data-color={
                        template.data.tags.find((entry) => entry.name === tag)
                          ?.color
                      }
                    />
                    {tag}
                  </span>
                ))}
              </div>
            </header>
            <div className="tpl-ticket-body">
              {reviewing && (
                <div className="tpl-result-card">
                  <strong>{reviewing.lead}</strong>
                  <p>{reviewing.text}</p>
                  {reviewing.open && <p>{reviewing.open}</p>}
                  <span className="tpl-chip">{reviewing.proof}</span>
                </div>
              )}
              {example.ask && <p className="tpl-ask">{example.ask}</p>}
              {note && !reviewing && speaker && (
                <div className="tpl-turn">
                  <AgentFace
                    agent={{
                      id: speaker,
                      avatar:
                        template.data.agents.find(
                          (agent) => agent.name === speaker,
                        )?.picture ?? "",
                    }}
                    size={28}
                  />
                  <header>
                    <strong>{speaker}</strong>
                    <span>{step.name}</span>
                  </header>
                  <p className="tpl-says">{note}</p>
                </div>
              )}
              {note && !reviewing && !speaker && (
                <p className="tpl-says">{note}</p>
              )}
            </div>
            <footer>
              <span>
                Example · {at + 1} of {steps.length}
              </span>
              <Button
                type="button"
                variant="outline"
                size="compact"
                onClick={() => setAt((at + 1) % steps.length)}
              >
                {at + 1 === steps.length ? "Start again" : "Next step"}
                <DesktopIcon name="ArrowRight" size={14} />
              </Button>
            </footer>
          </article>
        )}
      </div>
    </div>
  );
}
