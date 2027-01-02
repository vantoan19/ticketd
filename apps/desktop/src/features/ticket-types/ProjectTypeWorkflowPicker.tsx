import { useState, type ReactNode } from "react";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { Button } from "@/components/ui/button";
import type { Project } from "@/lib/api/client";
import {
  EVERYDAY_WORKFLOW_ID,
  type ProjectTypeChoice,
  type Workflow,
  type WorkflowFollow,
} from "@/lib/api/workflow-contract";

/** A type's Workflow, and under it the Projects that follow something else. */
export function ProjectTypeWorkflowSection({
  projects,
  follows,
  workflows,
  workspaceWorkflow,
  onChange,
  onOpenWorkflow,
  children,
}: {
  projects: readonly Project[];
  follows: readonly WorkflowFollow[];
  workflows: readonly Workflow[];
  workspaceWorkflow: string;
  onChange?:
    | ((
        project: string,
        choice: ProjectTypeChoice | null,
        label: string,
      ) => void)
    | undefined;
  onOpenWorkflow?: ((id: string) => void) | undefined;
  /** The row of the Workflow the type follows everywhere else. */
  children: ReactNode;
}) {
  const [selected, setSelected] = useState<string>();
  const choosable = onChange && follows.length > 0 ? projects : [];
  // A Project that was just asked for keeps its row until the page is left.
  const shown = choosable.filter(
    ({ id }) =>
      id === selected ||
      follows.some((follow) => follow.project_id === id && follow.choice),
  );
  return (
    <SettingsSection
      className="ticket-type-workflow"
      title="Workflow"
      actions={
        choosable.length > 0 && (
          <Select value="none" onValueChange={setSelected}>
            <SelectTrigger
              variant="ghost"
              size="compact"
              aria-label="Project for workflow"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="none" className="hidden">
                Choose for one Project
              </SelectItem>
              {choosable.map(({ id, name }) => (
                <SelectItem key={id} value={id}>
                  {name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )
      }
    >
      <SettingsList>
        {children}
        {onChange &&
          shown.map((project) => (
            <ProjectRow
              key={project.id}
              project={project}
              follow={follows.find(
                ({ project_id }) => project_id === project.id,
              )}
              workflows={workflows}
              workspaceWorkflow={workspaceWorkflow}
              onChange={onChange}
              onOpenWorkflow={onOpenWorkflow}
            />
          ))}
      </SettingsList>
    </SettingsSection>
  );
}

function ProjectRow({
  project,
  follow,
  workflows,
  workspaceWorkflow,
  onChange,
  onOpenWorkflow,
}: {
  project: Project;
  follow: WorkflowFollow | undefined;
  workflows: readonly Workflow[];
  workspaceWorkflow: string;
  onChange: (
    project: string,
    choice: ProjectTypeChoice | null,
    label: string,
  ) => void;
  onOpenWorkflow?: ((id: string) => void) | undefined;
}) {
  const choices = workflows.filter(
    ({ id, project_id, steps }) =>
      (project_id === null || project_id === project.id) &&
      (id === EVERYDAY_WORKFLOW_ID ||
        (steps.some(({ start }) => start) &&
          steps.some(({ kind }) => kind === "Done"))),
  );
  const own =
    project.status_source === "built_in"
      ? "Built-in statuses"
      : project.status_source === "private"
        ? "Project statuses"
        : null;
  const choice = follow?.choice;
  const value = !choice ? "inherit" : choice.kind === "own" ? "own" : choice.id;
  const effective = workflows.find(({ id }) => id === follow?.workflow_id);
  const inheritedLabel = own
    ? "Use the Project default"
    : `Use the Workspace’s ${workspaceWorkflow}`;

  return (
    <SettingsRow
      leading={<DesktopIcon name="Folder" />}
      title={project.name}
      description={
        effective?.project_id
          ? `Its own ${effective.name}`
          : (effective?.name ?? own ?? "Everyday")
      }
      trailing={
        <>
          {effective?.project_id && onOpenWorkflow && (
            <Button
              variant="ghost"
              size="sm"
              aria-label={`Open ${project.name}’s ${effective.name}`}
              onClick={() => onOpenWorkflow(effective.id)}
            >
              Open
            </Button>
          )}
          <Select
            value={value}
            onValueChange={(next) => {
              if (next === value) return;
              if (next === "inherit")
                onChange(project.id, null, inheritedLabel);
              else if (next === "own")
                onChange(project.id, { kind: "own" }, own ?? "");
              else {
                const workflow = choices.find(({ id }) => id === next);
                if (workflow)
                  onChange(
                    project.id,
                    { kind: "workflow", id: next },
                    workflow.name,
                  );
              }
            }}
          >
            <SelectTrigger
              size="compact"
              aria-label={`Workflow in ${project.name}`}
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="inherit">{inheritedLabel}</SelectItem>
              {own && <SelectItem value="own">{own}</SelectItem>}
              {choices.map(({ id, name, project_id }) => (
                <SelectItem key={id} value={id}>
                  {project_id ? `${project.name}’s own ${name}` : name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </>
      }
    />
  );
}
