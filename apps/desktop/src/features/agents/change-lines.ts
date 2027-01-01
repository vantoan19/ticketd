import {
  stepPaths,
  type AutomationDefinition,
  type AutomationStep,
} from "@/features/automations/client";
import {
  conditionsLine,
  scheduleText,
  statusText,
  textInWords,
  typeText,
} from "@/features/automations/automation-text";
import { FACE_CHOICES } from "@/features/agents/faces";
import type { ProposedChange } from "@/features/agents/proposals-client";
import type { Project } from "@/lib/api/client";
import type { WorkflowSetup } from "@/lib/api/ticket-types";

/** One setting in words. */
export type Line = { label: string; text: string };

/** How IDs read; an unknown one is shown as it is. */
export type Names = {
  agent: (id: string) => string;
  harness?: (id: string) => string;
  /** To name a Project's own status. */
  projects?: readonly Project[] | undefined;
  workflow?: WorkflowSetup | undefined;
};

const PROFILE = [
  ["name", "Name"],
  ["handle", "Handle"],
  ["avatar", "Avatar"],
  ["description", "Description"],
  ["instructions", "Instructions"],
  ["preferences", "Preferences"],
] as const;

function ticketTypeName(id: string | null, workflow?: WorkflowSetup) {
  return workflow ? typeText(id, workflow) : id || "…";
}

function trigger(
  { trigger }: AutomationDefinition,
  { projects, workflow }: Names,
): string {
  if (!trigger) return "Not chosen";
  switch (trigger.kind) {
    case "schedule":
      return scheduleText(trigger.schedule);
    case "status_changed": {
      const { from, from_project_status, to, to_project_status } = trigger;
      const was = from && statusText(from, from_project_status, projects);
      const now = to ? statusText(to, to_project_status, projects) : "…";
      return `Status changes${was ? ` from ${was}` : ""} to ${now}`;
    }
    case "ticket_type_changed":
      return `Ticket type changes to ${ticketTypeName(trigger.to, workflow)}`;
    case "tag_added":
      return `Tag ${trigger.tag} is added`;
    case "tag_removed":
      return `Tag ${trigger.tag} is removed`;
    case "ticket_created":
      return "A ticket is created";
    case "ticket_updated":
      return "A ticket is updated";
    case "activity_created":
      return "An update is posted";
    case "agent_assigned":
      return "An Agent is assigned";
    case "by_hand":
      return "Only when you run it";
  }
}

function stepText(step: AutomationStep, names: Names): string {
  switch (step.kind) {
    case "run_agent": {
      const agent = step.agent_id ? names.agent(step.agent_id) : "no Agent";
      return `Run ${agent}${step.execution_folder ? ` in ${step.execution_folder}` : ""}`;
    }
    case "change_ticket": {
      const change = step.change;
      if (!change) return "Change the ticket";
      if (change.action === "set_status")
        return `Set status ${statusText(change.status, change.project_status, names.projects)}`;
      if (change.action === "set_ticket_type")
        return `Set ticket type ${ticketTypeName(change.ticket_type, names.workflow)}`;
      if (change.action === "post_update")
        return `Post update “${textInWords(change.text)}”`;
      return `${change.action === "add_tag" ? "Add" : "Remove"} tag ${change.tag}`;
    }
    case "notify":
      return `Notify “${textInWords(step.text)}” and open the ${step.opens}`;
    case "if":
      return `If ${step.checks
        .map((check) => {
          switch (check.kind) {
            case "tag":
              return `${check.has ? "has" : "lacks"} tag ${check.tag}`;
            case "status":
              return `status ${check.is ? "is" : "is not"} ${check.status ? statusText(check.status, check.project_status, names.projects) : "…"}`;
            case "ticket_type":
              return `ticket type ${check.is ? "is" : "is not"} ${ticketTypeName(check.ticket_type, names.workflow)}`;
            case "project":
              return `project ${check.is ? "is" : "is not"} ${check.project_id ?? "none"}`;
          }
        })
        .join(" and ")}`;
  }
}

/** Every step, with those on an If's or a failure's path indented under it. */
function stepLines(
  steps: AutomationStep[],
  names: Names,
  indent = "",
): string[] {
  return steps.flatMap((step) => {
    const paths = stepPaths(step);
    const under = (title: string, path?: AutomationStep[] | null) =>
      path?.length
        ? [`${indent}  ${title}:`, ...stepLines(path, names, `${indent}    `)]
        : [];
    return [
      `${indent}${stepText(step, names)}`,
      ...under("Yes", paths.yes),
      ...under("No", paths.no),
      ...under("If it fails", paths.on_failure),
    ];
  });
}

/** The settings a change would set, in the order a person reads them. */
export function changeLines(change: ProposedChange, names: Names): Line[] {
  if (change.kind === "agent") {
    const lines: Line[] = PROFILE.flatMap(([field, label]) => {
      const text = change.changes[field];
      if (typeof text !== "string") return [];
      const face = FACE_CHOICES.find(({ key }) => key === text);
      return [{ label, text: field === "avatar" && face ? face.label : text }];
    });
    const runsWith = change.changes.runs_with;
    if (runsWith)
      lines.push({
        label: "Runs with",
        text: `${names.harness?.(runsWith.harness) ?? runsWith.harness} · ${runsWith.model ?? "default model"}`,
      });
    const advisers = change.changes.advisers;
    if (advisers)
      lines.push({
        label: "Can ask",
        text: advisers.map(names.agent).join(", ") || "Nobody",
      });
    return lines;
  }
  const definition = change.definition;
  return [
    { label: "Name", text: definition.name },
    { label: "Starts", text: trigger(definition, names) },
    {
      label: "Conditions",
      text:
        conditionsLine(definition.conditions, [], [], names.workflow) ?? "None",
    },
    { label: "Steps", text: stepLines(definition.steps, names).join("\n") },
  ];
}
