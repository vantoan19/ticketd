// What a list can be filtered and sorted by, and how a filter reads. The core
// filters and sorts, because it pages (ADR 0071).
import type { BrowseTicket, Project, ProjectField } from "@/lib/api/client";
import type { TicketFieldCondition } from "@/lib/api/bindings/TicketFieldCondition";
import type { TicketFieldFilter } from "@/lib/api/bindings/TicketFieldFilter";
import {
  formatDay,
  formatNumber,
  shortLink,
  weekStart,
  withWorkspaceFields,
} from "./fields";

export type { TicketFieldCondition };
/** A filter on a field, keeping its name for a chip when the field is gone. */
export type FieldChoice = TicketFieldFilter & { name: string };
export type ListSort = { by: string; name: string; descending: boolean };

/** The filter's name for the assigned Agent: each Project has its own Agent field. */
export const AGENT = "agent";

/**
 * The fields a list can use: the one Project's, or those every Project in view
 * shares. `project` is "all", "unlinked" or a Project's ID.
 */
export function listFields(
  projects: readonly Project[],
  project: string,
  workspace: ProjectField[] = [],
): ProjectField[] {
  const inView = projects.filter((item) =>
    project === "all" ? !item.archived : item.id === project,
  );
  const normalize = (fields: ProjectField[]) =>
    fields.map((field) =>
      field.type === "agent" ? { ...field, id: AGENT } : field,
    );
  if (project !== "all") {
    const local = inView[0];
    return normalize(
      withWorkspaceFields(
        workspace,
        local?.fields,
        local?.name,
        local?.field_overrides,
      ),
    );
  }
  const [first, ...rest] = inView.map((item) => normalize(item.fields ?? []));
  const common = (first ?? []).filter((field) =>
    rest.every((fields) => fields.some(({ id }) => id === field.id)),
  );
  return normalize(
    withWorkspaceFields(
      workspace,
      workspace.some(({ type }) => type === "agent")
        ? common.filter(({ id }) => id !== AGENT)
        : common,
      inView.length === 1 ? inView[0]?.name : "Projects",
    ),
  );
}

/** Why a list leaves a filter or order on the field `id` out, or null when it uses it. */
export function fieldMissing(
  id: string,
  projects: readonly Project[],
  project: string,
  workspace: ProjectField[] = [],
): string | null {
  if (
    id === AGENT ||
    listFields(projects, project, workspace).some((field) => field.id === id)
  )
    return null;
  if (workspace.some((field) => field.id === id))
    return "left out of this Project";
  if (!projects.some((item) => item.fields?.some((field) => field.id === id)))
    return "deleted";
  return project === "all" ? "not in every Project" : "not in this Project";
}

const WEEKS = ["this_week", "next_week"];

/** The filters a read sends: without fields that are gone, with this person's week. */
export function appliedFilters(
  choices: readonly FieldChoice[],
  missing: (id: string) => boolean,
): TicketFieldFilter[] {
  return choices
    .filter(({ field }) => !missing(field))
    .map(({ field, conditions }) => ({
      field,
      conditions: conditions.map((condition) =>
        WEEKS.includes(condition.is)
          ? { ...condition, value: String(weekStart()) }
          : condition,
      ),
    }));
}

const PLAIN = {
  this_week: "This week",
  next_week: "Next week",
  this_month: "This month",
} as const;

/** One condition in the menu's words; empty for an option that is gone. */
export function conditionLabel(
  field: ProjectField | undefined,
  { is, value }: TicketFieldCondition,
  agentName: (id: string) => string | undefined,
): string {
  if (is === "this_week" || is === "next_week" || is === "this_month")
    return PLAIN[is];
  if (is === "empty") return field?.type === "agent" ? "No Agent" : "Empty";
  const type = field?.type;
  const word =
    type === "date"
      ? formatDay(value)
      : type === "number"
        ? formatNumber(Number(value))
        : type === "link"
          ? shortLink(value)
          : type === "checkbox"
            ? value === "true"
              ? "Yes"
              : "No"
            : type === "single" || type === "multiple"
              ? (field?.options.find(({ id }) => id === value)?.name ?? "")
              : type === "agent"
                ? (agentName(value) ?? "")
                : value;
  const lead = {
    equals: "",
    contains: "Contains ",
    at_least: "At least ",
    at_most: "At most ",
    before: "Before ",
    after: "After ",
  }[is];
  return word && `${lead}${word}`;
}

/** A row's end while the list is sorted by a field. */
export function sortedValue(field: ProjectField, ticket: BrowseTicket) {
  // A full Ticket, as Trash can hand over, carries no value.
  const value = "sort_value" in ticket ? ticket.sort_value : undefined;
  if (value === undefined) return "—";
  if (field.type === "date") return formatDay(value);
  if (field.type === "number") return formatNumber(Number(value));
  if (field.type === "checkbox") return "Yes";
  return field.type === "link" ? shortLink(value) : value;
}
