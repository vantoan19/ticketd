import { useState } from "react";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { SettingsRow } from "@/features/settings/layout/SettingsList";
import type { Project } from "@/lib/api/client";
import {
  EVERYDAY_WORKFLOW_ID,
  type ProjectTypeChoice,
  type Workflow,
  type WorkflowFollow,
} from "@/lib/api/workflow-contract";

export function ProjectTypeWorkflowPicker({
  projects,
  follows,
  workflows,
  workspaceWorkflow,
  onChange,
}: {
  projects: readonly Project[];
  follows: readonly WorkflowFollow[];
  workflows: readonly Workflow[];
  workspaceWorkflow: string;
  onChange: (
    project: string,
    choice: ProjectTypeChoice | null,
    label: string,
  ) => void;
}) {
  const [selected, setSelected] = useState<string>();
  const project = projects.find(({ id }) => selected === id);
  const follow = follows.find(({ project_id }) => project_id === selected);
  const choices =
    project &&
    workflows.filter(
      ({ id, project_id, steps }) =>
        (project_id === null || project_id === project.id) &&
        (id === EVERYDAY_WORKFLOW_ID ||
          (steps.some(({ start }) => start) &&
            steps.some(({ kind }) => kind === "Done"))),
    );
  const own =
    project?.status_source === "built_in"
      ? "Built-in statuses"
      : project?.status_source === "private"
        ? "Project statuses"
        : null;
  const choice = follow?.choice;
  const value = !choice ? "inherit" : choice.kind === "own" ? "own" : choice.id;
  const effective = workflows.find(({ id }) => id === follow?.workflow_id);
  const inheritedLabel = own
    ? "Use the Project default"
    : `Use the Workspace’s ${workspaceWorkflow}`;

  if (projects.length === 0 || follows.length === 0) return null;
  return (
    <>
      <SettingsRow
        title="Project"
        trailing={
          <Select
            value={selected ?? "none"}
            onValueChange={(id) => setSelected(id === "none" ? undefined : id)}
          >
            <SelectTrigger size="compact" aria-label="Project for workflow">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="none">Choose a Project</SelectItem>
              {projects.map(({ id, name }) => (
                <SelectItem key={id} value={id}>
                  {name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        }
      />
      {project && choices && (
        <SettingsRow
          title={`Workflow in ${project.name}`}
          description={effective?.name ?? own ?? "Everyday"}
          trailing={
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
          }
        />
      )}
    </>
  );
}
