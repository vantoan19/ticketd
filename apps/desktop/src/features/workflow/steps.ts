/** The statuses of a Project as steps on its workflow line. */
import { useState } from "react";
import {
  projectStatusesClient as client,
  type ProjectStatus,
  type ProjectStatuses,
} from "@/lib/api/project-statuses";
import type {
  OutcomeStepEntries,
  StepOwnerEntries,
} from "@/lib/api/workflow-contract";
import { read } from "@/lib/workspace-reads";

export const statusesRead = read({
  key: "project-statuses",
  call: (projectId: string | null) =>
    projectId === null ? client.workspaceStatuses() : client.list(projectId),
  failure: "load the statuses",
});

/** A status on the line. `key` stays the same when a built-in one gets its ID. */
export type Step = ProjectStatus & { key: string } & OutcomeStepEntries &
  StepOwnerEntries;
/** The Project's own statuses, or the built-in ones a ticket can be given here. */
export const visibleSteps = ({ own, statuses }: ProjectStatuses) =>
  statuses.filter(
    (status) => status.id !== null || (!own && status.kind !== "Canceled"),
  );

/** A step keeps its key through a first change, which gives built-in statuses IDs. */
function keyed(
  statuses: ProjectStatus[],
  before: Step[],
  claims: Record<string, string>,
): Step[] {
  const builtIn = new Map(
    before.filter((step) => !step.id).map((step) => [step.name, step]),
  );
  const known = new Map(before.map((step) => [step.id, step.key]));
  const keys = statuses.map((status) => {
    if (!status.id) return status.name;
    const key = claims[status.id] ?? known.get(status.id);
    const same = builtIn.get(status.name);
    if (!key && same) builtIn.delete(status.name);
    return key ?? same?.key;
  });
  // A built-in one renamed by the change that gave it its ID.
  return statuses.map((status, index) => {
    let key = keys[index];
    if (!key) {
      const renamed = [...builtIn.values()].find(
        (step) => step.kind === status.kind,
      );
      if (renamed) builtIn.delete(renamed.name);
      key = renamed?.key ?? status.id!;
    }
    return { ...status, key };
  });
}

export function useSteps(
  data: ProjectStatuses | undefined,
  claims: Record<string, string>,
) {
  const [memory, setMemory] = useState<{
    data: ProjectStatuses | undefined;
    steps: Step[];
  }>({ data: undefined, steps: [] });
  if (memory.data === data) return memory.steps;
  const steps = data ? keyed(visibleSteps(data), memory.steps, claims) : [];
  setMemory({ data, steps });
  return steps;
}
