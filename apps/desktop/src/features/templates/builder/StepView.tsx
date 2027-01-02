import { useRef, useState } from "react";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Switch } from "@/components/ui/switch";
import { StepPanel } from "@/features/automations/StepPanel";
import { StepOutcomes } from "@/features/workflow/StepOutcomes";
import { ColorIcon, StepSettings } from "@/features/workflow/StepPanels";
import { StepWhoSettings } from "@/features/workflow/StepWhoSettings";
import type { StatusEdit } from "@/lib/api/project-statuses";
import type {
  OutcomeStepEntries,
  StepOwnerEntries,
} from "@/lib/api/workflow-contract";
import {
  applyOutcomes,
  editorAgents,
  editorSteps,
  editorWho,
  removeStep,
  same,
  type Draft,
  type DraftWorkflow,
} from "./draft-model";
import type { DraftEditing } from "./use-draft";

/** One step of a template's Workflow, with the editors Settings has for a step. */
export function StepView({
  editing,
  workflow,
  stepId,
  focusOutcome,
  rename,
  onClose,
}: {
  editing: DraftEditing;
  workflow: DraftWorkflow;
  stepId: string;
  focusOutcome: { id: string } | undefined;
  /** Opened to be named, as a new step is. */
  rename: boolean;
  onClose: () => void;
}) {
  const { draft, edit } = editing;
  const [open, setOpen] = useState(rename);
  const [typed, setTyped] = useState<string | null>(null);
  const nameInput = useRef<HTMLInputElement>(null);
  const steps = editorSteps(workflow, draft.agents);
  const agents = editorAgents(draft.agents);
  const item = steps.find(({ key }) => key === stepId);
  const stored = workflow.steps.find(({ id }) => id === stepId);
  if (!item || !stored) return null;
  const who = editorWho(stored, draft.agents);
  const sameKind = steps.filter(({ kind }) => kind === item.kind);
  const name = typed ?? item.name;
  const refused = steps.some(
    (step) => step.key !== stepId && same(step.name, name),
  )
    ? "Another step already has this name."
    : null;

  /** Changes this step in its Workflow. */
  const change = (act: (into: DraftWorkflow, from: Draft) => void) =>
    edit((next) => {
      const into = next.workflows.find(({ id }) => id === workflow.id);
      if (into) act(into, next);
    });
  const patch = (entries: StatusEdit) =>
    change((into) => {
      const step = into.steps.find(({ id }) => id === stepId);
      if (!step) return;
      if (entries.name) step.name = entries.name;
      if (entries.kind) step.kind = entries.kind;
      if (entries.color) step.color = entries.color;
      if (entries.default) {
        for (const other of into.steps)
          if (other.kind === step.kind) delete other.default;
        step.default = true;
      }
    });
  const saveStep = (entries: StepOwnerEntries & OutcomeStepEntries) =>
    change((into, next) => {
      const step = into.steps.find(({ id }) => id === stepId);
      if (!step) return;
      if (entries.outcomes) applyOutcomes(into, stepId, entries.outcomes);
      if (entries.only_outcomes !== undefined)
        step.only_outcomes = entries.only_outcomes;
      if (entries.always_asks !== undefined)
        step.always_asks = entries.always_asks;
      const who = entries.who;
      if (who?.kind === "agent") {
        const agent = next.agents.find(({ id }) => id === who.agent);
        const before = typeof step.who === "object" ? step.who : undefined;
        if (agent)
          step.who = {
            ...(before?.says && { says: before.says }),
            agent: agent.name,
            starts: who.starts === "by_itself" ? "automatic" : "manual",
            access: who.access,
          };
      } else if (who) step.who = who.kind;
      if (entries.says !== undefined && typeof step.who === "object") {
        if (entries.says) step.who.says = entries.says;
        else delete step.who.says;
      }
    });

  const agent =
    who?.kind === "agent" ? agents.find(({ id }) => id === who.agent) : null;
  return (
    <StepPanel
      key={item.key}
      title={item.name}
      icon={<ColorIcon item={item} />}
      onClose={onClose}
      onDelete={() => {
        change((into) => removeStep(into, stepId));
        onClose();
      }}
    >
      <div className="wf-step-inspector-body q-scroll">
        {stored.about && <p className="flow-panel-note">{stored.about}</p>}
        <StepSettings
          project={workflow.name}
          item={item}
          disclosure={{ open, onOpenChange: setOpen, nameInput }}
          deleteLabel="Delete step"
          name={name}
          refused={typed === null ? null : refused}
          twins={sameKind.length > 1}
          isDefault={item.default}
          needed={false}
          onName={setTyped}
          onNamed={() => {
            const next = typed?.trim();
            if (next === undefined || refused) return;
            if (next && next !== item.name) patch({ name: next });
            setTyped(null);
          }}
          onRevert={typed === null ? undefined : () => setTyped(null)}
          onChange={patch}
          onDelete={() => {
            change((into) => removeStep(into, stepId));
            onClose();
          }}
          outcomes={
            <StepOutcomes
              key={`outcomes ${item.key}`}
              auto
              item={{ ...item, id: item.key }}
              steps={steps}
              busy={false}
              focusOutcome={focusOutcome}
              save={(entries, saved) => {
                saveStep(entries);
                saved();
              }}
            />
          }
          who={
            <StepWhoSettings
              key={`who ${item.key}`}
              step={{ ...item, who, says: agentSays(stored) }}
              busy={false}
              draft={{
                agents,
                note: agent
                  ? `When you use the template, ${agent.name} can only read here at first.`
                  : undefined,
                starting: who?.kind === "agent" && (
                  <>
                    <div className="wf-who-row">
                      <span className="text-muted-foreground">Start</span>
                      <SegmentedControl
                        aria-label="Start"
                        value={who.starts}
                        onValueChange={(starts) =>
                          saveStep({
                            who: {
                              ...who,
                              starts: starts as typeof who.starts,
                            },
                          })
                        }
                        options={[
                          { value: "by_hand", label: "Manual" },
                          { value: "by_itself", label: "Automatic" },
                        ]}
                      />
                    </div>
                    {who.starts === "by_itself" && (
                      <p className="flow-panel-note">
                        This start stays off until you turn it on.
                      </p>
                    )}
                  </>
                ),
              }}
              save={(entries, saved) => {
                saveStep(entries);
                saved();
              }}
            />
          }
          starts={
            <>
              {item.kind !== "Done" && item.kind !== "Canceled" && (
                <label className="flow-panel-section wf-switch">
                  <span>New tickets start here</span>
                  <Switch
                    size="compact"
                    checked={!!stored.start}
                    disabled={!!stored.start}
                    onCheckedChange={() =>
                      change((into) => {
                        for (const step of into.steps)
                          step.start = step.id === stepId;
                      })
                    }
                  />
                </label>
              )}
            </>
          }
        />
      </div>
    </StepPanel>
  );
}

const agentSays = (step: { who?: unknown }) =>
  typeof step.who === "object"
    ? (step.who as { says?: string }).says
    : undefined;
