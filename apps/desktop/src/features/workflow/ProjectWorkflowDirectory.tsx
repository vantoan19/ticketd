import { Button } from "@/components/ui/button";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { TicketTypeMark } from "@/features/ticket-types/TicketTypeMark";
import type { Project } from "@/lib/api/client";
import type { WorkflowSetup } from "@/lib/api/ticket-types";
import {
  EVERYDAY_WORKFLOW_ID,
  type Workflow,
} from "@/lib/api/workflow-contract";
import { WorkflowRow } from "./WorkflowDirectory";

export function ProjectWorkflowDirectory({
  project,
  setup,
  counts,
  onOpen,
  onCopy,
  onRestore,
  onUseWorkspace,
  onOpenKept,
}: {
  project: Project;
  setup: WorkflowSetup;
  counts?: Readonly<Record<string, number>> | undefined;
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
  const workflows = setup.workflows.filter(
    ({ id, project_id }) =>
      project_id === project.id ||
      (project_id === null &&
        follows.some(({ workflow_id }) => workflow_id === id)),
  );
  const kept =
    project.status_source === "built_in" || project.status_source === "private";
  return (
    <div className="wf-directory">
      {kept ? (
        <SettingsList role="list" aria-label="Kept statuses">
          <SettingsRow
            role="listitem"
            title={
              project.status_source === "built_in"
                ? "Built-in statuses"
                : "Project statuses"
            }
            description={`${project.name} uses these statuses for tickets that follow them.`}
            openLabel="Open kept statuses"
            onOpen={onOpenKept}
            trailing={
              <Button size="sm" variant="outline" onClick={onUseWorkspace}>
                Use the Workspace’s workflows
              </Button>
            }
          />
        </SettingsList>
      ) : (
        <p className="wf-directory-note">
          {local.length === 0
            ? `${project.name} uses the Workspace’s workflows.`
            : `${project.name} has its own workflows alongside the Workspace’s.`}{" "}
          Counts show tickets in {project.name}.
        </p>
      )}
      <SettingsList role="list" aria-label={`Workflows in ${project.name}`}>
        {workflows.map((workflow) => {
          const usedBy = setup.ticket_types.filter(({ id }) =>
            follows.some(
              (follow) =>
                follow.ticket_type_id === id &&
                follow.workflow_id === workflow.id,
            ),
          );
          const local = workflow.project_id === project.id;
          const original = setup.workflows.find(
            ({ id }) => id === workflow.copy_of,
          );
          return (
            <WorkflowRow
              key={workflow.id}
              name={
                local ? `${project.name}’s own ${workflow.name}` : workflow.name
              }
              description={
                usedBy.length ? (
                  <span className="flex flex-wrap gap-x-3">
                    {usedBy.map((type) => (
                      <TicketTypeMark key={type.id} type={type} />
                    ))}
                  </span>
                ) : workflow.id === EVERYDAY_WORKFLOW_ID ? (
                  "Tickets without a type"
                ) : (
                  workflow.about
                )
              }
              steps={workflow.steps.map((step) => ({
                ...step,
                tickets: counts?.[step.id] ?? 0,
              }))}
              onOpen={() => onOpen(workflow.id)}
              trailing={
                local && original ? (
                  <Button
                    size="sm"
                    variant="ghost"
                    className="h-auto whitespace-normal text-start"
                    onClick={() => onRestore(workflow)}
                  >
                    Use the Workspace’s {original.name}
                  </Button>
                ) : !local &&
                  workflow.id !== EVERYDAY_WORKFLOW_ID &&
                  !setup.workflows.some(
                    (copy) =>
                      copy.project_id === project.id &&
                      copy.copy_of === workflow.id,
                  ) &&
                  workflow.steps.length > 0 ? (
                  <Button
                    size="sm"
                    variant="ghost"
                    className="h-auto whitespace-normal text-start"
                    onClick={() => onCopy(workflow)}
                  >
                    Give {project.name} its own copy
                  </Button>
                ) : undefined
              }
            />
          );
        })}
      </SettingsList>
    </div>
  );
}
