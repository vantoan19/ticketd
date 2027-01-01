import { ticketTypesClient, type WorkflowSetup } from "@/lib/api/ticket-types";
import { fillRead, read } from "./catalog";
import { useRead } from "./use-read";

const workflowSetupRead = read({
  key: "workflow-setup",
  call: ticketTypesClient.setup,
  failure: "load ticket types",
});
const workflowCountsRead = read({
  key: "workflow-counts",
  call: ticketTypesClient.counts,
  failure: "load ticket counts by type",
});

export function useWorkflowSetup(active = true) {
  return useRead(workflowSetupRead, null, { active });
}

/** Counts are separate so changing a ticket leaves the shared setup intact. */
export function useWorkflowCounts(project: string | null) {
  return useRead(workflowCountsRead, project);
}

export function fillWorkflowSetup(setup: WorkflowSetup) {
  return fillRead(workflowSetupRead, null, setup);
}
