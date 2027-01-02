/** How a step's start is named and addressed in Automations and Settings. */
import { projectsRead } from "@/features/tickets/ticket-workspace-reads";
import type { StepAutomation } from "@/lib/api/steps";
import { useRead } from "@/lib/workspace-reads";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";

/** The ID by which the Automations page opens a step's start. */
export const stepStartId = (step: StepAutomation) => `step:${step.step_id}`;

/** The Project whose copy of a workflow this is; none for the Workspace's. */
export function useStepProjects() {
  const setup = useWorkflowSetup().value;
  const projects = useRead(projectsRead, undefined).value;
  return (workflowId: string) => {
    const project = setup?.workflows.find(
      ({ id }) => id === workflowId,
    )?.project_id;
    return project
      ? { id: project, name: projects?.find((p) => p.id === project)?.name }
      : undefined;
  };
}

export function useStepName() {
  const project = useStepProjects();
  return (step: StepAutomation) => {
    const own = project(step.workflow_id)?.name;
    return `${step.workflow}${own ? ` (${own})` : ""}: ${step.step}`;
  };
}
