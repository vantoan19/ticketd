import { Fragment, type ReactNode, type Ref } from "react";
import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/ui/tooltip";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { TicketTypeMark } from "@/features/ticket-types/TicketTypeMark";
import type { TicketType } from "@/lib/api/ticket-types";
import {
  EVERYDAY_WORKFLOW_ID,
  type Workflow,
} from "@/lib/api/workflow-contract";
import { plural } from "@/lib/format";
import { useRead } from "@/lib/workspace-reads/use-read";
import { ColorIcon } from "./StepPanels";
import { statusesRead, visibleSteps } from "./steps";

export const EVERYDAY = "Everyday";

export function WorkflowDirectory({
  opener,
  restoreOpenerFor,
  onOpen,
  workflows,
  types,
  counts,
  onOpenWorkflow,
}: {
  opener?: Ref<HTMLButtonElement> | undefined;
  restoreOpenerFor?: string | undefined;
  onOpen: (opener: HTMLButtonElement | null) => void;
  workflows: readonly Workflow[];
  types: readonly TicketType[];
  counts: Readonly<Record<string, number>> | undefined;
  onOpenWorkflow: (id: string) => void;
}) {
  const { value, failure, retry } = useRead(statusesRead, null);
  const named = workflows.filter(
    ({ id, project_id }) => id !== EVERYDAY_WORKFLOW_ID && project_id === null,
  );
  return (
    <div className="wf-directory">
      <p className="wf-directory-note">
        Each ticket type follows one workflow. The numbers are the tickets at
        each step now.
      </p>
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
              onOpen={() => onOpenWorkflow(workflow.id)}
            />
          ))}
        </SettingsList>
      )}
      {value ? (
        <SettingsList role="list" aria-label="Workflows">
          <WorkflowRow
            name={EVERYDAY}
            description="Tickets without a type"
            steps={visibleSteps(value)}
            opener={restoreOpenerFor ? undefined : opener}
            onOpen={onOpen}
          />
        </SettingsList>
      ) : (
        !failure && <p role="status">Loading workflows…</p>
      )}
    </div>
  );
}

function WorkflowRow({
  name,
  description,
  steps,
  opener,
  onOpen,
}: {
  name: string;
  description: ReactNode;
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
      detail={
        <div className="wf-directory-summary">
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
                    {step.name}, {plural(step.tickets, "ticket")}
                  </span>
                  <span aria-hidden="true">{step.tickets || "·"}</span>
                </li>
              </Fragment>
            ))}
          </ol>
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
