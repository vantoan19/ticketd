/** What starts when a ticket gets to a status, from the Automations of the Workspace. */
import {
  stepPaths,
  type Automation,
  type AutomationStep,
} from "@/features/automations/client";
import type { TicketStatus } from "@/lib/statuses";

/** One status of a Project. A built-in one has no ID and is named by its kind. */
export type Place = {
  projectId: string | null;
  id: string | null;
  kind: TicketStatus;
};

/**
 * The Automations that can start when a ticket of the Project gets here, oldest
 * first: their trigger names this status, or only its kind, and no Project
 * condition leaves the Project out.
 */
export function startsAt(
  automations: readonly Automation[],
  { projectId, id, kind }: Place,
): Automation[] {
  return automations
    .filter(({ trigger, conditions }) => {
      if (trigger?.kind !== "status_changed") return false;
      const reached = trigger.to_project_status
        ? trigger.to_project_status === id
        : projectId !== null && trigger.to === kind;
      return (
        reached &&
        conditions.every(
          (condition) =>
            condition.kind !== "project" ||
            (projectId !== null && condition.any_of.includes(projectId)),
        )
      );
    })
    .reverse();
}

/** The steps it can run when nothing fails, in order. */
const flow = (steps: readonly AutomationStep[]): AutomationStep[] =>
  steps.flatMap((step) => {
    const { yes, no } = stepPaths(step);
    return [step, ...flow(yes ?? []), ...flow(no ?? [])];
  });

/** The saved Agents an Automation can start. */
export const agentsStarted = (automation: Automation): string[] =>
  flow(automation.steps).flatMap((step) =>
    step.kind === "run_agent" && step.agent_id ? [step.agent_id] : [],
  );
