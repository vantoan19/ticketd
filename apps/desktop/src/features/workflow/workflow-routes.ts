import type { ResolvedWorkflowOutcome } from "@/lib/api/workflow-contract";
import type { Step } from "./steps";

export type WorkflowRoutes = Readonly<
  Record<string, readonly ResolvedWorkflowOutcome[]>
>;

export function outcomeLinks(step: Step, routes: WorkflowRoutes) {
  const resolved = new Map(
    routes[step.key]?.map((route) => [route.outcome, route]),
  );
  return (step.outcomes ?? []).map(({ id, name }) => ({
    id,
    name,
    route: resolved.get(id),
  }));
}

export function outcomeLabel(name: string, destination: string | undefined) {
  return destination
    ? `${name} leads to ${destination}`
    : `Edit ${name}: destination unavailable`;
}

/** A setup has a named holder only when all incoming outcomes name the same Agent. */
export function incomingHolder(
  step: Step,
  steps: readonly Step[],
  routes: WorkflowRoutes,
) {
  if (step.who?.kind !== "holder") return undefined;
  const incoming = steps.filter(({ key }) =>
    routes[key]?.some(({ to }) => to.id === step.id),
  );
  const first = incoming[0]?.who;
  if (first?.kind !== "agent") return undefined;
  return incoming.every(
    ({ who }) => who?.kind === "agent" && who.agent === first.agent,
  )
    ? first.agent
    : undefined;
}
