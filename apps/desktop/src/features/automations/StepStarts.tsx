/**
 * The steps that start an Agent by themselves, listed with the Automations. They
 * are read from the workflows, so the switch and the settings here are the step's
 * own, in both places.
 */
import { use, useCallback, useContext, useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Disclosure } from "@/components/ui/disclosure";
import { IconButton } from "@/components/ui/icon-button";
import { Item } from "@/components/ui/item";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Switch } from "@/components/ui/switch";
import { Tooltip } from "@/components/ui/tooltip";
import type { Agent } from "@/features/agents/client";
import { agentsRead } from "@/features/agents/reads-boot";
import {
  stepStartId,
  useStepName,
  useStepProjects,
} from "@/features/automations/step-names";
import {
  automationsClient,
  type ListedRun,
} from "@/features/automations/client";
import {
  AutomationNavigation,
  RunNavigation,
} from "@/features/automations/navigation";
import { AllRunsList } from "@/features/automations/RunsList";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { accessLabel } from "@/features/workflow/step-starts";
import { WorkflowNavigation } from "@/features/workflow/navigation";
import type { StepAutomation } from "@/lib/api/steps";
import { useOnWorkspaceChange } from "@/lib/workspace-change";
import { useRead } from "@/lib/workspace-reads";
import { describeFailure } from "@/lib/api/describe-failure";
import { FailureState } from "@/components/ui/failure-alert";

export function StepStartsList({
  steps,
  selected,
  onOpen,
  open,
  onOpenChange,
}: {
  steps: readonly StepAutomation[];
  selected: string | null;
  onOpen: (id: string) => void;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const name = useStepName();
  if (!steps.length) return null;
  return (
    <div className="auto-step-starts">
      <Disclosure
        label="From workflows"
        count={steps.length}
        open={open}
        onOpenChange={onOpenChange}
      >
        <ul className="chat-rows" aria-label="Automations from workflows">
          {steps.map((step) => (
            <li key={step.step_id}>
              <Item asChild variant="navigator">
                <button
                  type="button"
                  className="chat-row"
                  data-off={!step.on || undefined}
                  aria-current={
                    selected === stepStartId(step) ? "true" : undefined
                  }
                  onClick={() => onOpen(stepStartId(step))}
                >
                  <span className="chat-row-mark">
                    <DesktopIcon name="Workflow" size={15} />
                  </span>
                  <Tooltip overflowOnly content={name(step)}>
                    <span className="chat-row-title">{name(step)}</span>
                  </Tooltip>
                  <span className="chat-row-time" />
                  <span className="chat-row-sub">
                    <span>{`Status → ${step.step}`}</span>
                    <span className="mgmt-automation-state">
                      {step.on ? "On" : "Off"}
                    </span>
                  </span>
                </button>
              </Item>
            </li>
          ))}
        </ul>
      </Disclosure>
    </div>
  );
}

/** The runs of one step, as the Runs tab of an Automation lists its own. */
function StepRuns({ stepId }: { stepId: string }) {
  const [runs, setRuns] = useState<ListedRun[] | null>(null);
  const [failure, setFailure] = useState<unknown>(null);
  const openRun = use(RunNavigation);
  const load = useCallback(
    () =>
      automationsClient.stepRuns(stepId).then(
        (found) => {
          setRuns(found);
          setFailure(null);
        },
        (reason: unknown) => setFailure(reason),
      ),
    [stepId],
  );
  useEffect(() => void load(), [load]);
  useOnWorkspaceChange(() => void load());

  if (failure)
    return (
      <FailureState
        size="inline"
        failure={describeFailure(failure, "load the runs")}
        onRetry={() => void load()}
      />
    );
  if (runs === null) return null;
  return (
    <div className="q-scroll auto-step-runs">
      <AllRunsList runs={runs} openId={null} onOpen={(id) => openRun?.(id)} />
    </div>
  );
}

export function StepStartPane({
  step,
  busy,
  onSwitch,
  onClose,
}: {
  step: StepAutomation;
  busy: boolean;
  onSwitch: (on: boolean) => void;
  onClose: () => void;
}) {
  const name = useStepName();
  const project = useStepProjects()(step.workflow_id);
  const agents: Agent[] = useRead(agentsRead, null).value ?? [];
  const catalog = useHarnessCatalog();
  const openWorkflow = useContext(WorkflowNavigation);
  const openAutomation = useContext(AutomationNavigation);
  const [view, setView] = useState<"steps" | "runs">("steps");
  const agent = agents.find(({ id }) => id === step.agent);
  const app = catalog.find(({ id }) => id === agent?.runs_with.harness);
  const title = name(step);
  return (
    <section
      className="ticket-detail chat-pane auto-detail-pane"
      aria-label={title}
    >
      <div className="detail-header">
        <div className="detail-title-group">
          <h2 className="chat-head-title" tabIndex={-1}>
            {title}
          </h2>
          <SegmentedControl
            aria-label="Show"
            value={view}
            onValueChange={setView}
            options={[
              { value: "steps", label: "Steps" },
              { value: "runs", label: "Runs" },
            ]}
          />
        </div>
        <div className="detail-actions">
          <label className="auto-on">
            <Switch
              aria-label="On for this desktop"
              size="compact"
              disabled={busy}
              checked={step.on}
              onCheckedChange={onSwitch}
            />
            {step.on ? "On" : "Off"}
          </label>
          <IconButton label="Close" onClick={onClose}>
            <DesktopIcon name="X" />
          </IconButton>
        </div>
      </div>
      {view === "runs" ? (
        <StepRuns key={step.step_id} stepId={step.step_id} />
      ) : (
        <div className="auto-step-flow q-scroll">
          <div className="flow-card">
            <div className="flow-card-main">
              <span className="flow-card-icon">
                <DesktopIcon name="Zap" size={16} />
              </span>
              <span className="flow-card-text">
                <span className="flow-card-kind">Status changes to</span>
                <span className="flow-card-title">{step.step}</span>
              </span>
            </div>
          </div>
          <span className="auto-step-line" aria-hidden="true" />
          <div className="flow-card">
            <div className="flow-card-main">
              <span className="flow-card-icon">
                <DesktopIcon name="Bot" size={16} />
              </span>
              <span className="flow-card-text">
                <span className="flow-card-kind">Run agent</span>
                <span className="flow-card-title">
                  {agent?.name ?? "Agent unavailable"}
                </span>
                <span className="flow-card-detail">
                  {[app?.name, accessLabel(step.access)]
                    .filter(Boolean)
                    .join(" · ")}
                </span>
              </span>
            </div>
          </div>
          {openWorkflow && (
            <Button
              variant="outline"
              size="sm"
              onClick={() =>
                openWorkflow({
                  destination: {
                    id: step.workflow_id,
                    step: step.step_id,
                    projectId: project?.id ?? null,
                  },
                })
              }
            >
              Open in {step.workflow}
            </Button>
          )}
          {step.others.length > 0 && openAutomation && (
            <div className="auto-step-others">
              <span className="text-muted-foreground">
                Also runs at {step.step}
              </span>
              {step.others.map(({ id, name }) => (
                <Button
                  key={id}
                  variant="link"
                  size="inline"
                  onClick={() => openAutomation(id)}
                >
                  {name || "New Automation"}
                </Button>
              ))}
            </div>
          )}
        </div>
      )}
    </section>
  );
}
