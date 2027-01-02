import { useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { StepPanel } from "@/features/automations/StepPanel";
import { tagGlyphIcon } from "@/features/settings/tags/tag-glyph-icon";
import type { TicketType } from "@/lib/api/ticket-types";
import type {
  WorkflowStep,
  ResolvedWorkflowOutcome,
} from "@/lib/api/workflow-contract";
import { WorkflowStepOwner } from "./WorkflowStepOwner";
import type { Agent } from "./use-starts";
import { ColorIcon } from "./StepPanels";
import { outcomeLabel, type WorkflowRoutes } from "./workflow-routes";

type TraceStop = {
  step: ResolvedWorkflowOutcome["to"];
  outcome?: string;
  way?: ResolvedWorkflowOutcome["way"];
};

export function WorkflowTrace({
  name,
  start,
  type,
  routes,
  steps,
  agents,
  onStep,
  onClose,
}: {
  name: string;
  start: WorkflowStep;
  type: TicketType | undefined;
  routes: WorkflowRoutes;
  steps: readonly WorkflowStep[];
  agents: readonly Agent[];
  onStep?: (id: string) => void;
  onClose: () => void;
}) {
  const [trace, setTrace] = useState<TraceStop[]>([]);
  const current = useRef<HTMLDivElement>(null);
  const retarget = useRef(false);
  useLayoutEffect(() => {
    if (!retarget.current) return;
    retarget.current = false;
    current.current?.focus({ preventScroll: true });
    current.current?.scrollIntoView({ block: "nearest" });
  }, [trace]);
  const now = trace.at(-1);
  const step = now?.step ?? start;
  const previous = trace.at(-2)?.step ?? start;
  const byId = new Map(steps.map((step) => [step.id, step]));
  const visited = [
    start,
    ...trace.slice(0, -1).map(({ step }) => byId.get(step.id)),
  ];
  const who = byId.get(step.id)?.who;
  const holder = visited
    .reverse()
    .find((visitedStep) => visitedStep?.who?.kind === "agent")?.who;
  const glyph = type && tagGlyphIcon(type.icon);
  const options =
    now?.way === "pause" || now?.way === "end" ? [] : (routes[step.id] ?? []);
  function advance(event: TraceStop) {
    retarget.current = true;
    setTrace([...trace, event]);
    onStep?.(event.step.id);
  }
  return (
    <StepPanel
      title={`Try ${name}`}
      icon={<DesktopIcon name="Play" size={16} />}
      onClose={onClose}
    >
      <div className="flow-panel-section wf-trace-intro">
        <strong>
          {glyph && <DesktopIcon name={glyph} size={14} />} An example ticket
        </strong>
        <p>Nothing is saved and no Agent starts.</p>
      </div>
      {trace.length > 0 && (
        <div className="flow-panel-section wf-trace-past">
          <h4>So far</h4>
          <ol>
            {trace.map(({ outcome }, index) => (
              <li key={index}>
                <ColorIcon item={trace[index - 1]?.step ?? start} />
                <span>{trace[index - 1]?.step.name ?? start.name}</span>
                <span>{outcome}</span>
              </li>
            ))}
          </ol>
        </div>
      )}
      <div
        className="flow-panel-section wf-trace-now"
        ref={current}
        role="status"
        tabIndex={-1}
      >
        <h4>Now</h4>
        <strong>
          <ColorIcon item={step} /> {step.name}
        </strong>
        {now?.way !== "pause" && now?.way !== "end" && (
          <WorkflowStepOwner
            kind={step.kind}
            who={who}
            agents={agents}
            holder={holder?.kind === "agent" ? holder.agent : undefined}
            trial
          />
        )}
        {now?.way === "pause" && (
          <p>Waits for one answer, then goes back to {previous.name}.</p>
        )}
        {now?.way === "end" && <p>Ends here.</p>}
        {step.kind === "Duplicate" && <p>Would link the first report.</p>}
      </div>
      <div className="flow-panel-section wf-trace-next">
        {(options.length > 0 || now?.way === "pause") && (
          <h4>What happens next?</h4>
        )}
        {options.map((route) => (
          <Button
            key={route.outcome}
            aria-label={outcomeLabel(route.name, route.to.name)}
            variant="outline"
            size="sm"
            onClick={() =>
              advance({ step: route.to, outcome: route.name, way: route.way })
            }
          >
            <span>{route.name}</span>
            <span>{route.to.name}</span>
          </Button>
        ))}
        {now?.way === "pause" && (
          <Button
            variant="outline"
            size="sm"
            onClick={() => advance({ step: previous, outcome: "Answered" })}
          >
            Answer
          </Button>
        )}
        {!options.length && now?.way !== "pause" && now?.way !== "end" && (
          <p>No outcomes from this step.</p>
        )}
        <Button
          variant="ghost"
          size="sm"
          disabled={trace.length === 0}
          onClick={() => {
            retarget.current = true;
            setTrace([]);
            onStep?.(start.id);
          }}
        >
          <DesktopIcon name="RotateCcw" size={14} /> Start again
        </Button>
      </div>
    </StepPanel>
  );
}
