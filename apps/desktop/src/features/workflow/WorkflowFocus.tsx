import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { ColorIcon } from "./StepPanels";
import { WorkflowStepOwner } from "./WorkflowStepOwner";
import type { Agent } from "./use-starts";
import { WorkflowColumn } from "./WorkflowColumn";
import type { Step } from "./steps";
import {
  incomingHolder,
  outcomeLabel,
  outcomeLinks,
  type WorkflowRoutes,
} from "./workflow-routes";

export function WorkflowFocus({
  item,
  steps,
  routes,
  agents,
  project,
  projectNames,
  onSelect,
  onEdit,
  onOutcome,
}: {
  item: Step;
  steps: readonly Step[];
  routes: WorkflowRoutes;
  agents: readonly Agent[];
  project: string | null;
  projectNames: ReadonlyMap<string, string>;
  onSelect: (step: Step) => void;
  onEdit: () => void;
  onOutcome: (step: Step, id: string, opener: HTMLButtonElement) => void;
}) {
  const incoming = steps.flatMap((step) =>
    (routes[step.key] ?? [])
      .filter((route) => route.to.id === item.id)
      .map((route) => ({ step, route })),
  );
  const outgoing = outcomeLinks(item, routes);
  const index = steps.indexOf(item);
  const receivesAnswer = outgoing.some(({ route }) => route?.way === "pause");
  return (
    <section aria-label={`Focus on ${item.name}`} className="wf-focus">
      <nav aria-label="Focus step" className="wf-focus-navigation">
        {steps.map((step) => (
          <Button
            key={step.key}
            variant="ghost"
            size="sm"
            aria-label={`${step.name}, ${step.tickets} ${step.tickets === 1 ? "ticket" : "tickets"}`}
            aria-current={step === item ? "step" : undefined}
            onClick={() => onSelect(step)}
          >
            <ColorIcon item={step} />
            <span className="wf-focus-count">{step.tickets}</span>
          </Button>
        ))}
      </nav>
      <div className="wf-focus-stories">
        <section>
          <h4>Comes from</h4>
          <div>
            {incoming.map(({ step, route }) => (
              <Button
                key={`${step.key}-${route.outcome}`}
                variant="outline"
                size="sm"
                onClick={() => onSelect(step)}
              >
                <span>{route.name}</span>
                <span>{step.name}</span>
              </Button>
            ))}
          </div>
          {receivesAnswer && <p>Answered · Needs info</p>}
          {!incoming.length && !receivesAnswer && <p>No incoming outcomes.</p>}
        </section>
        <section className="wf-focus-step">
          <h3>
            <ColorIcon item={item} /> {item.name}
          </h3>
          <p>
            {index + 1} of {steps.length}
          </p>
          <WorkflowStepOwner
            kind={item.kind}
            who={item.who}
            agents={agents}
            holder={incomingHolder(item, steps, routes)}
          />
          {item.says && <p>{item.says}</p>}
          <Button variant="outline" size="sm" onClick={onEdit}>
            <DesktopIcon name="Pencil" size={14} /> Edit step
          </Button>
          <p>
            {item.tickets} {item.tickets === 1 ? "ticket" : "tickets"} here now
          </p>
          <WorkflowColumn
            project={project}
            projectNameById={projectNames}
            step={item}
            arriving={null}
            gone={false}
            glide={0}
            accessible
          />
        </section>
        <section>
          <h4>Goes to</h4>
          <div>
            {outgoing.map(({ id, name, route }) => (
              <Button
                key={id}
                variant="outline"
                size="sm"
                aria-label={outcomeLabel(name, route?.to.name)}
                onClick={(event) => onOutcome(item, id, event.currentTarget)}
              >
                <span>{name}</span>
                <span>{route?.to.name ?? "Destination unavailable"}</span>
              </Button>
            ))}
          </div>
          {!outgoing.length && <p>No outgoing outcomes.</p>}
        </section>
      </div>
    </section>
  );
}
