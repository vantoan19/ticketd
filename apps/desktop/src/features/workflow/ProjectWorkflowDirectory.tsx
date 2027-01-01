import type { Ref } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { SettingsList } from "@/features/settings/layout/SettingsList";
import { TicketTypeMark } from "@/features/ticket-types/TicketTypeMark";
import type { Project } from "@/lib/api/client";
import type { WorkflowSetup } from "@/lib/api/ticket-types";
import {
  EVERYDAY_WORKFLOW_ID,
  type Workflow,
} from "@/lib/api/workflow-contract";
import { useRead } from "@/lib/workspace-reads/use-read";
import { statusesRead, visibleSteps } from "./steps";
import { WorkflowRow } from "./WorkflowDirectory";

export function ProjectWorkflowDirectory({
  project,
  setup,
  counts,
  opener,
  restoreOpenerFor,
  onOpen,
  onCopy,
  onRestore,
  onUseWorkspace,
  onOpenKept,
}: {
  project: Project;
  setup: WorkflowSetup;
  counts?: Readonly<Record<string, number>> | undefined;
  opener: Ref<HTMLButtonElement>;
  restoreOpenerFor: string | undefined;
  onOpen: (id: string) => void;
  onCopy: (workflow: Workflow) => void;
  onRestore: (workflow: Workflow) => void;
  onUseWorkspace: () => void;
  onOpenKept: () => void;
}) {
  const follows = setup.follows.filter(
    ({ project_id }) => project_id === project.id,
  );
  const local = setup.workflows.filter(
    ({ project_id }) => project_id === project.id,
  );
  const shown = new Set(follows.map(({ workflow_id }) => workflow_id));
  const ordered = setup.workflows.flatMap((workflow) => {
    if (workflow.project_id !== null) return [];
    const copy = local.find(({ copy_of }) => copy_of === workflow.id);
    return [
      ...(copy ? [copy] : []),
      ...(shown.has(workflow.id) ? [workflow] : []),
    ];
  });
  const workflows = [
    ...ordered,
    ...local.filter((copy) => !ordered.includes(copy)),
  ];
  const everyday = workflows.find(({ id }) => id === EVERYDAY_WORKFLOW_ID);
  const builtIn = project.status_source === "built_in";
  const kept = builtIn || project.status_source === "private";
  const keptStatuses = useRead(statusesRead, project.id, {
    active: kept,
  }).value;
  const keptName = builtIn ? "Built-in statuses" : "Project statuses";
  const keptOwner = builtIn ? "built_in" : project.id;
  const keptTypes = setup.ticket_types.filter(({ id }) =>
    follows.some(
      ({ ticket_type_id, workflow_id }) =>
        ticket_type_id === id && workflow_id === keptOwner,
    ),
  );
  const keepsUntyped = follows.some(
    ({ ticket_type_id, workflow_id }) =>
      ticket_type_id === null && workflow_id === keptOwner,
  );
  return (
    <div className="wf-directory">
      <p className="wf-directory-note">
        {kept
          ? `${project.name} keeps its ${keptName.toLowerCase()}.`
          : local.length === 0
            ? `${project.name} uses the Workspace’s workflows.`
            : `${project.name} uses the Workspace’s workflows, except its own ${new Intl.ListFormat().format(local.map(({ name }) => name))}.`}{" "}
        Counts show tickets in {project.name}.
      </p>
      {kept && (
        <SettingsList role="list" aria-label="Kept statuses">
          <WorkflowRow
            name={keptName}
            description={
              <span className="flex flex-wrap gap-x-3">
                {keptTypes.map((type) => (
                  <TicketTypeMark key={type.id} type={type} />
                ))}
                {keepsUntyped && (
                  <span>
                    {keptTypes.length > 0
                      ? "and tickets without a type"
                      : "Tickets without a type"}
                  </span>
                )}
              </span>
            }
            onOpen={onOpenKept}
            steps={keptStatuses ? visibleSteps(keptStatuses) : []}
            trailing={
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <IconButton label={`More for ${keptName}`}>
                    <DesktopIcon name="Ellipsis" />
                  </IconButton>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuItem onSelect={onUseWorkspace}>
                    Use the Workspace’s workflows
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            }
          />
        </SettingsList>
      )}
      {workflows.some(({ id }) => id !== EVERYDAY_WORKFLOW_ID) && (
        <SettingsList role="list" aria-label={`Workflows in ${project.name}`}>
          {workflows
            .filter(({ id }) => id !== EVERYDAY_WORKFLOW_ID)
            .map((workflow) => {
              const usedBy = setup.ticket_types.filter(({ id }) =>
                follows.some(
                  (follow) =>
                    follow.ticket_type_id === id &&
                    follow.workflow_id === workflow.id,
                ),
              );
              const isLocal = workflow.project_id === project.id;
              const original = setup.workflows.find(
                ({ id }) => id === workflow.copy_of,
              );
              const action =
                isLocal && workflow.copy_of
                  ? {
                      label: `Use the Workspace’s ${original?.name ?? "workflows"}`,
                      select: () => onRestore(workflow),
                    }
                  : !isLocal &&
                      workflow.steps.length > 0 &&
                      !local.some(({ copy_of }) => copy_of === workflow.id)
                    ? {
                        label: `Give ${project.name} its own copy`,
                        select: () => onCopy(workflow),
                      }
                    : null;
              return (
                <WorkflowRow
                  key={workflow.id}
                  name={workflow.name}
                  description={
                    <span className="flex flex-wrap gap-x-3">
                      {isLocal && <span>{project.name}’s own</span>}
                      {usedBy.map((type) => (
                        <TicketTypeMark key={type.id} type={type} />
                      ))}
                      {!usedBy.length && workflow.about}
                    </span>
                  }
                  steps={workflow.steps.map((step) => ({
                    ...step,
                    tickets: counts?.[step.id] ?? 0,
                  }))}
                  opener={restoreOpenerFor === workflow.id ? opener : undefined}
                  onOpen={() => onOpen(workflow.id)}
                  trailing={
                    action && (
                      <DropdownMenu>
                        <DropdownMenuTrigger asChild>
                          <IconButton
                            label={`More for ${isLocal ? `${project.name}’s own ` : ""}${workflow.name}`}
                          >
                            <DesktopIcon name="Ellipsis" />
                          </IconButton>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end">
                          <DropdownMenuItem onSelect={action.select}>
                            {action.label}
                          </DropdownMenuItem>
                        </DropdownMenuContent>
                      </DropdownMenu>
                    )
                  }
                />
              );
            })}
        </SettingsList>
      )}
      {everyday && (
        <SettingsList role="list" aria-label="Everyday">
          <WorkflowRow
            name={everyday.name}
            description="Tickets without a type"
            steps={everyday.steps.map((step) => ({
              ...step,
              tickets: counts?.[step.id] ?? 0,
            }))}
            opener={restoreOpenerFor === everyday.id ? opener : undefined}
            onOpen={() => onOpen(everyday.id)}
          />
        </SettingsList>
      )}
    </div>
  );
}
