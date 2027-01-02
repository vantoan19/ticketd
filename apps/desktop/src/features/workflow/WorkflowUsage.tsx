import { useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { FailureAlert } from "@/components/ui/failure-alert";
import { TicketTypeMark } from "@/features/ticket-types/TicketTypeMark";
import type { Project } from "@/lib/api/client";
import type { TicketType } from "@/lib/api/ticket-types";
import {
  EVERYDAY_WORKFLOW_ID,
  type Workflow,
} from "@/lib/api/workflow-contract";
import { plural } from "@/lib/format";
import { useWorkflowProjectCounts } from "@/lib/workspace-reads/workflow-setup";
import { enabledAgentsAt } from "./starts-at";
import { useStarts } from "./use-starts";

type Usage = {
  workflow: Workflow;
  projects: readonly Project[];
  types: readonly TicketType[];
  total: number | undefined;
};

function typeUsers(workflow: Workflow, types: readonly TicketType[]) {
  return types.filter(
    ({ workflow_id }) => (workflow_id ?? EVERYDAY_WORKFLOW_ID) === workflow.id,
  );
}

export function WorkflowUsageDetails({
  workflow,
  projects,
  types,
  total,
}: Usage) {
  const { automations } = useStarts();
  const sharing = projects.filter(
    ({ status_source, statuses }) =>
      status_source === "workspace" ||
      (status_source === undefined && !statuses?.length),
  );
  const counts = useWorkflowProjectCounts(sharing.map(({ id }) => id));
  const users = typeUsers(workflow, types);
  const everyday = workflow.id === EVERYDAY_WORKFLOW_ID;
  const byProject = sharing.map((project) => {
    const value = counts.value(project.id);
    return {
      project,
      count:
        value &&
        workflow.steps.reduce((sum, { id }) => sum + (value.steps[id] ?? 0), 0),
    };
  });
  const failures = sharing.flatMap(({ id }) => {
    const failure = counts.failure(id);
    return failure ? [failure] : [];
  });
  const waiting = byProject.some(({ count }) => count === undefined);
  const withoutProject =
    total === undefined || waiting
      ? undefined
      : Math.max(
          0,
          total - byProject.reduce((sum, { count }) => sum + (count ?? 0), 0),
        );

  const sharingProjectIds = sharing.map(({ id }) => id);
  const agentStarts = workflow.steps.filter(
    (step) =>
      enabledAgentsAt(automations, {
        projectId: null,
        sharingProjectIds,
        id: step.id.startsWith("builtin-") ? null : step.id,
        kind: step.kind,
      }).length > 0,
  ).length;

  return (
    <div className="wf-usage">
      <section aria-label="Ticket types">
        <h3>Ticket types</h3>
        <div className="wf-usage-types">
          {users.map((type) => (
            <TicketTypeMark key={type.id} type={type} />
          ))}
          {everyday ? (
            <span>Tickets without a type</span>
          ) : (
            users.length === 0 && <p>No ticket types use this workflow.</p>
          )}
        </div>
      </section>
      <section aria-label="Where">
        <h3>Where</h3>
        {failures[0] && (
          <FailureAlert
            failure={failures[0]}
            onRetry={() => void counts.retry()}
          />
        )}
        {waiting && !failures.length && (
          <p role="status">Loading Project counts…</p>
        )}
        <ul className="wf-usage-projects">
          {byProject.map(({ project, count }) =>
            count ? (
              <li key={project.id}>
                <span>
                  {project.name}
                  {project.archived && " (archived)"}
                </span>
                <span>{plural(count, "ticket")}</span>
              </li>
            ) : null,
          )}
          {!!withoutProject && (
            <li>
              <span>No project</span>
              <span>{plural(withoutProject, "ticket")}</span>
            </li>
          )}
        </ul>
        {total === 0 && !waiting && <p>No tickets use this workflow.</p>}
      </section>
      {agentStarts > 0 && (
        <p>
          {plural(agentStarts, "step")} {agentStarts === 1 ? "starts" : "start"}{" "}
          an Agent. You find {agentStarts === 1 ? "it" : "them"} in Automations
          too.
        </p>
      )}
    </div>
  );
}

export function WorkflowUsage({ workflow, projects, types, total }: Usage) {
  const [open, setOpen] = useState(false);
  const everyday = workflow.id === EVERYDAY_WORKFLOW_ID;
  const users = typeUsers(workflow, types);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button
          variant="ghost"
          size="sm"
          aria-label={`Who uses ${workflow.name}?`}
        >
          {!everyday &&
            users.map((type) => (
              <span
                key={type.id}
                className="inline-flex align-middle"
                aria-hidden="true"
              >
                <TicketTypeMark type={type} iconOnly />
              </span>
            ))}
          {everyday
            ? "Tickets without a type"
            : users.length
              ? new Intl.ListFormat().format(users.map(({ name }) => name))
              : "No ticket types"}
          {total !== undefined && <> · {plural(total, "ticket")}</>}
          <DesktopIcon name="ChevronDown" size={14} />
        </Button>
      </PopoverTrigger>
      <PopoverContent align="start" aria-label={`Who uses ${workflow.name}?`}>
        {open && (
          <WorkflowUsageDetails
            workflow={workflow}
            projects={projects}
            types={types}
            total={total}
          />
        )}
      </PopoverContent>
    </Popover>
  );
}
