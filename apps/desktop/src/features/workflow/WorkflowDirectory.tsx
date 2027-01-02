import { Fragment, type ReactNode, type Ref } from "react";
import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/ui/tooltip";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { AgentFace } from "@/features/agents/AgentFace";
import { TicketTypeMark } from "@/features/ticket-types/TicketTypeMark";
import type { TicketType } from "@/lib/api/ticket-types";
import {
  EVERYDAY_WORKFLOW_ID,
  type Workflow,
} from "@/lib/api/workflow-contract";
import type { Project } from "@/lib/api/client";
import { plural } from "@/lib/format";
import { useRead } from "@/lib/workspace-reads/use-read";
import { ColorIcon } from "./StepPanels";
import { WorkflowMenu, type WorkflowAction } from "./WorkflowMenu";
import type { StatusReference } from "./navigation";
import { enabledAgentsAt } from "./starts-at";
import { useStarts, type Agent } from "./use-starts";
import { statusesRead, visibleSteps } from "./steps";

export const EVERYDAY = "Everyday";

export function WorkflowDirectory({
  opener,
  restoreOpenerFor,
  onOpen,
  workflows,
  projects,
  types,
  counts,
  onOpenWorkflow,
  onWorkflowAction,
  reach,
}: {
  opener?: Ref<HTMLButtonElement> | undefined;
  restoreOpenerFor?: string | undefined;
  onOpen: (opener: HTMLButtonElement | null) => void;
  workflows: readonly Workflow[];
  projects: readonly Project[];
  types: readonly TicketType[];
  counts: Readonly<Record<string, number>> | undefined;
  onOpenWorkflow: (id: string) => void;
  onWorkflowAction: (
    id: string,
    action: WorkflowAction,
    button: HTMLButtonElement | null,
    last?: StatusReference,
  ) => void;
  reach?: ReactNode;
}) {
  const { value, failure, retry } = useRead(statusesRead, null);
  const named = workflows.filter(
    ({ id, project_id }) => id !== EVERYDAY_WORKFLOW_ID && project_id === null,
  );
  const { automations, agents } = useStarts(named.length > 0);
  const sharingProjectIds = projects
    .filter(
      ({ status_source, statuses }) =>
        status_source === "workspace" ||
        (status_source === undefined && !statuses?.length),
    )
    .map(({ id }) => id);
  /** The Agents of the steps, then those an Automation starts there. */
  function started(
    steps: readonly (Pick<Workflow["steps"][number], "kind" | "who"> & {
      id: string | null;
    })[],
  ) {
    const ids = new Set(
      steps.flatMap(({ id, kind, who }) => [
        ...(who?.kind === "agent" ? [who.agent] : []),
        ...enabledAgentsAt(automations, {
          projectId: null,
          sharingProjectIds,
          id,
          kind,
        }),
      ]),
    );
    // In the order of the steps they work at.
    return [...ids].flatMap(
      (id) => agents.find((agent) => agent.id === id) ?? [],
    );
  }
  const everyday = workflows.find(({ id }) => id === EVERYDAY_WORKFLOW_ID);
  const everydaySteps = value ? visibleSteps(value) : [];
  const last = everydaySteps.at(-1);
  return (
    <div className="wf-directory">
      <p className="wf-directory-note">
        Each ticket type follows one workflow. Counts include all Projects and
        tickets without a Project.
      </p>
      {reach}
      {failure && (
        <p role="alert">
          {failure.title}.{" "}
          <Button variant="ghost" size="sm" onClick={() => void retry()}>
            Retry
          </Button>
        </p>
      )}
      {named.length > 0 && (
        <SettingsList role="list" aria-label="Workflows for ticket types">
          {named.map((workflow) => (
            <WorkflowRow
              key={workflow.id}
              name={workflow.name}
              description={
                types.some(({ workflow_id }) => workflow_id === workflow.id) ? (
                  <span className="flex flex-wrap gap-x-3">
                    {types
                      .filter(({ workflow_id }) => workflow_id === workflow.id)
                      .map((type) => (
                        <TicketTypeMark key={type.id} type={type} />
                      ))}
                  </span>
                ) : (
                  workflow.about
                )
              }
              opener={restoreOpenerFor === workflow.id ? opener : undefined}
              steps={workflow.steps.map((step) => ({
                ...step,
                tickets: counts?.[step.id] ?? 0,
              }))}
              agents={started(workflow.steps)}
              onOpen={() => onOpenWorkflow(workflow.id)}
              trailing={
                <WorkflowMenu
                  name={workflow.name}
                  onAction={(action, button) =>
                    onWorkflowAction(workflow.id, action, button)
                  }
                />
              }
            />
          ))}
        </SettingsList>
      )}
      {value ? (
        <SettingsList role="list" aria-label="Workflows">
          <WorkflowRow
            name={EVERYDAY}
            description="Tickets without a type"
            steps={everydaySteps}
            opener={restoreOpenerFor ? undefined : opener}
            onOpen={onOpen}
            trailing={
              everyday && (
                <WorkflowMenu
                  name={EVERYDAY}
                  everyday
                  canAdd={!!last}
                  onAction={(action, button) =>
                    onWorkflowAction(everyday.id, action, button, last)
                  }
                />
              )
            }
          />
        </SettingsList>
      ) : (
        !failure && <p role="status">Loading workflows…</p>
      )}
    </div>
  );
}

export function WorkflowRow({
  name,
  description,
  trailing,
  agents,
  steps,
  opener,
  onOpen,
}: {
  name: string;
  description: ReactNode;
  trailing?: ReactNode;
  agents?: readonly Agent[];
  steps: ReturnType<typeof visibleSteps>;
  opener?: Ref<HTMLButtonElement> | undefined;
  onOpen: (opener: HTMLButtonElement | null) => void;
}) {
  const tickets = steps.reduce((total, step) => total + step.tickets, 0);
  return (
    <SettingsRow
      className="wf-directory-row"
      role="listitem"
      title={name}
      description={description}
      trailing={trailing}
      detail={
        <div className="wf-directory-summary">
          <StepStrip name={name} steps={steps} counted />
          {/* Kept without Agents too, so every row's strip ends at one place. */}
          <span className="wf-directory-agents">
            {!!agents?.length && <AgentFaces agents={agents} />}
          </span>
          <span className="wf-directory-total">
            {plural(tickets, "ticket")}
          </span>
        </div>
      }
      onOpen={onOpen}
      {...(opener && { openButtonRef: opener })}
      openLabel={`Open ${name}`}
    />
  );
}

/** A Workflow's steps in a row, with how many tickets stand at each when counted. */
export function StepStrip({
  name,
  steps,
  counted = false,
}: {
  name: string;
  steps: ReturnType<typeof visibleSteps>;
  counted?: boolean;
}) {
  return (
    <ol className="wf-step-strip" aria-label={`Steps of ${name}`}>
      {steps.map((step, index) => (
        <Fragment key={step.id ?? step.kind}>
          {index > 0 && (
            <li className="wf-step-strip-line" aria-hidden="true" />
          )}
          <li className="wf-step-strip-cell">
            <Tooltip content={step.name}>
              <span>
                <ColorIcon item={step} />
              </span>
            </Tooltip>
            <span className="sr-only">
              {step.name}
              {counted && `, ${plural(step.tickets, "ticket")}`}
            </span>
            {counted && <span aria-hidden="true">{step.tickets || "·"}</span>}
          </li>
        </Fragment>
      ))}
    </ol>
  );
}

function AgentFaces({ agents }: { agents: readonly Agent[] }) {
  const names = new Intl.ListFormat().format(agents.map(({ name }) => name));
  return (
    <Tooltip content={names}>
      <span
        className="wf-directory-faces"
        role="img"
        aria-label={`Agents: ${names}`}
      >
        {agents.slice(0, 3).map((agent) => (
          <AgentFace key={agent.id} agent={agent} size={20} />
        ))}
        {agents.length > 3 && (
          <span aria-hidden="true">+{agents.length - 3}</span>
        )}
      </span>
    </Tooltip>
  );
}
