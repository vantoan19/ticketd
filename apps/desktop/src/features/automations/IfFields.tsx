import { useWorkspaceStatusColumns } from "@/features/tickets/workspace-statuses";
import { Check, CircleDot, Folder, Shapes, Tag, X } from "@/lib/icons";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import {
  projectName,
  namedStatuses,
  statusText,
} from "@/features/automations/automation-text";
import type {
  AutomationCheck,
  AutomationCondition,
} from "@/features/automations/client";
import { checkWords, type CardNames } from "@/features/automations/flow-cards";
import {
  NamedStatusGroups,
  Pick,
  TypeTargetPick,
} from "@/features/automations/TriggerPanel";
import type { Project } from "@/lib/api/client";
import { ticketStatuses } from "@/lib/statuses";

/**
 * The check kinds, as the Add check menu offers them, each as it starts: with
 * nothing chosen, like a new condition, so an untouched check is unfinished.
 */
const ADDABLE: { label: string; note: string; blank: AutomationCheck }[] = [
  {
    label: "Tags",
    note: "Has, or does not have, a tag",
    blank: { kind: "tag", tag: "", has: true },
  },
  {
    label: "Status",
    note: "Is, or is not, a status you choose",
    blank: { kind: "status", status: null, is: true },
  },
  {
    label: "Ticket type",
    note: "Is, or is not, a ticket type you choose",
    blank: { kind: "ticket_type", ticket_type: null, is: true },
  },
  {
    label: "Project",
    note: "Is, or is not, a project you choose",
    blank: { kind: "project", is: true },
  },
];
const LABELS = {
  tag: "Tag",
  status: "Status",
  project: "Project",
  ticket_type: "Ticket type",
};
const NO_PROJECT = "No project";

/** Chooses between a check and its opposite. */
function Whether({
  label,
  words,
  value,
  onChange,
}: {
  label: string;
  /** What it reads as when true and when false. */
  words: [string, string];
  value: boolean;
  onChange: (value: boolean) => void;
}) {
  const word = (value: boolean) => words[value ? 0 : 1];
  return (
    <Pick name={`${label}: ${word(value)}`} text={word(value)} menu={label}>
      {[true, false].map((choice) => (
        <DropdownMenuItem
          key={String(choice)}
          onSelect={() => onChange(choice)}
        >
          {choice ? <Check aria-hidden="true" /> : <X aria-hidden="true" />}
          {word(choice)}
        </DropdownMenuItem>
      ))}
    </Pick>
  );
}

/**
 * What an If asks of the ticket, one row a check. The ticket goes down the Yes
 * path when every check passes, and down the No path otherwise.
 */
export function IfFields({
  checks,
  projects,
  conditions = [],
  names,
  onChange,
}: {
  checks: AutomationCheck[];
  names?: CardNames | undefined;
  projects: Project[];
  conditions?: AutomationCondition[];
  onChange: (checks: AutomationCheck[]) => void;
}) {
  const set = (index: number, check: AutomationCheck) =>
    onChange(checks.map((item, at) => (at === index ? check : item)));
  const workspaceStatuses = useWorkspaceStatusColumns();
  const statuses = namedStatuses(projects, conditions, workspaceStatuses);
  return (
    <div className="flow-panel-section">
      <h4>Check the ticket</h4>
      {checks.map((check, index) => {
        const label = LABELS[check.kind];
        const words =
          checkWords(check, projects, workspaceStatuses, names) ||
          label.toLowerCase();
        const project =
          check.kind === "project" &&
          (check.project_id === undefined
            ? "Choose a project"
            : check.project_id === null
              ? NO_PROJECT
              : projectName(check.project_id, projects));
        const status =
          check.kind === "status" && check.status
            ? statusText(
                check.status,
                check.project_status,
                projects,
                workspaceStatuses,
                names?.deletedStatuses,
              )
            : "Choose a status";
        return (
          // Rows have no identity of their own, and none is reordered.
          <div key={index} className="flow-condition flow-check">
            <strong>{label}</strong>
            <IconButton
              label={`Remove check: ${words[0]?.toUpperCase()}${words.slice(1)}`}
              onClick={() => onChange(checks.filter((_, at) => at !== index))}
            >
              <X aria-hidden />
            </IconButton>
            <div className="flow-condition-value flow-check-value">
              {check.kind === "tag" ? (
                <>
                  <Whether
                    label={label}
                    words={["has", "does not have"]}
                    value={check.has}
                    onChange={(has) => set(index, { ...check, has })}
                  />
                  <Input
                    aria-label="Check tag"
                    placeholder="e.g. verified"
                    value={check.tag}
                    // Tags are stored in lower case; show the tag as it will match.
                    onChange={(event) =>
                      set(index, {
                        ...check,
                        tag: event.target.value.toLowerCase(),
                      })
                    }
                  />
                </>
              ) : (
                <>
                  <Whether
                    label={label}
                    words={["is", "is not"]}
                    value={check.is}
                    onChange={(is) => set(index, { ...check, is })}
                  />
                  {check.kind === "ticket_type" ? (
                    <TypeTargetPick
                      label="Ticket type"
                      value={check.ticket_type}
                      workflow={names?.workflow}
                      onChange={(ticket_type) =>
                        set(index, { ...check, ticket_type })
                      }
                    />
                  ) : check.kind === "status" ? (
                    <Pick
                      name={`Status is: ${status}`}
                      text={status}
                      menu="Status is"
                    >
                      {ticketStatuses.map((status) => (
                        <DropdownMenuItem
                          key={status}
                          onSelect={() =>
                            set(index, {
                              kind: "status",
                              status,
                              is: check.is,
                            })
                          }
                        >
                          <StatusIcon status={status} decorative />
                          {status}
                        </DropdownMenuItem>
                      ))}
                      <NamedStatusGroups
                        statuses={statuses}
                        item={({ id, kind, color, label }) => (
                          <DropdownMenuItem
                            key={id}
                            onSelect={() =>
                              set(index, {
                                ...check,
                                status: kind,
                                project_status: id,
                              })
                            }
                          >
                            <StatusIcon
                              status={kind}
                              color={color}
                              decorative
                            />
                            {label}
                          </DropdownMenuItem>
                        )}
                      />
                    </Pick>
                  ) : (
                    <Pick
                      name={`Project is: ${project}`}
                      text={project || NO_PROJECT}
                      menu="Project is"
                    >
                      {projects
                        .filter(
                          (project) =>
                            !project.archived ||
                            check.project_id === project.id,
                        )
                        .map(({ id }) => (
                          <DropdownMenuItem
                            key={id}
                            onSelect={() =>
                              set(index, { ...check, project_id: id })
                            }
                          >
                            <Folder aria-hidden="true" />
                            {projectName(id, projects)}
                          </DropdownMenuItem>
                        ))}
                      {projects.some(
                        (project) =>
                          !project.archived || check.project_id === project.id,
                      ) && <DropdownMenuSeparator />}
                      <DropdownMenuItem
                        onSelect={() =>
                          set(index, { ...check, project_id: null })
                        }
                      >
                        <X aria-hidden="true" />
                        {NO_PROJECT}
                      </DropdownMenuItem>
                    </Pick>
                  )}
                </>
              )}
            </div>
          </div>
        );
      })}
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button variant="outline" size="sm" className="self-start">
            Add check
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent
          align="start"
          className="w-70"
          aria-label="Add check"
        >
          {ADDABLE.filter(
            ({ blank }) =>
              blank.kind !== "ticket_type" ||
              names?.workflow?.ticket_types.length,
          ).map(({ label, note, blank }) => {
            const Icon =
              blank.kind === "tag"
                ? Tag
                : blank.kind === "status"
                  ? CircleDot
                  : blank.kind === "ticket_type"
                    ? Shapes
                    : Folder;
            return (
              <DropdownMenuItem
                key={label}
                className="items-start whitespace-normal"
                onSelect={() => onChange([...checks, blank])}
              >
                <Icon aria-hidden="true" className="mt-0.5" />
                <span className="flow-menu-item-text">
                  {label}
                  <small>{note}</small>
                </span>
              </DropdownMenuItem>
            );
          })}
        </DropdownMenuContent>
      </DropdownMenu>
      <p className="flow-panel-note">
        Yes when every check passes. Checked against the ticket when this step
        runs.
      </p>
    </div>
  );
}
