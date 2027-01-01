/** What starts when a ticket gets to a status, from the Automations of the Workspace. */
import {
  stepPaths,
  type Automation,
  type AutomationStep,
} from "@/features/automations/client";
import type { TicketStatus } from "@/lib/statuses";

/** One status in a ticket scope. A built-in one has no ID and is named by its kind. */
export type Place = {
  projectId: string | null;
  /** Workspace Workflow also covers these Projects. A Board shows its own scope. */
  sharingProjectIds?: readonly string[];
  id: string | null;
  kind: TicketStatus;
};

/**
 * The Automations that can start when a ticket of the Project gets here, oldest
 * first. A trigger can name the status or its kind, and at least one ticket
 * scope must pass every Project condition.
 */
export function startsAt(
  automations: readonly Automation[],
  { projectId, sharingProjectIds = [], id, kind }: Place,
): Automation[] {
  const scopes = [projectId, ...sharingProjectIds];
  return automations
    .filter(({ trigger, conditions }) => {
      if (trigger?.kind !== "status_changed") return false;
      const reached = trigger.to_project_status
        ? trigger.to_project_status === id
        : trigger.to === kind;
      return (
        reached &&
        scopes.some((scope) =>
          conditions.every(
            (condition) =>
              condition.kind !== "project" ||
              (scope !== null && condition.any_of.includes(scope)),
          ),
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

/** Agents an enabled, ready Automation can start when tickets reach this step. */
export function enabledAgentsAt(
  automations: readonly Automation[],
  place: Place,
) {
  return startsAt(automations, place)
    .filter(({ enabled, problems }) => enabled && problems.length === 0)
    .flatMap(agentsStarted);
}
