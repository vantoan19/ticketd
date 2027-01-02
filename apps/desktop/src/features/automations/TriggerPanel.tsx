import { useWorkspaceStatusColumns } from "@/features/tickets/workspace-statuses";
import { useSources } from "@/features/settings/sources/use-sources";
import { useId, type ReactNode } from "react";
import {
  Check,
  ChevronDown,
  Folder,
  HardDrive,
  Link2,
  Shapes,
  Tag,
  X,
} from "@/lib/icons";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuGroup,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import { SegmentedControl } from "@/components/ui/segmented-control";
import {
  LOCAL_SOURCE,
  dayName,
  OR,
  projectName,
  namedStatuses,
  sourceName,
  statusText,
  typeText,
} from "@/features/automations/automation-text";
import {
  WEEKDAYS,
  type AutomationCondition,
  type AutomationSchedule,
  type AutomationTrigger,
} from "@/features/automations/client";
import { useWholeNumber } from "@/features/automations/whole-number";
import type { CardNames } from "./flow-cards";
import type { WorkflowSetup } from "@/lib/api/ticket-types";
import { ticketTypeChoices } from "@/features/tickets/ticket-type-choices";
import type { Project } from "@/lib/api/client";
import { ticketStatuses } from "@/lib/statuses";

/* What the trigger's panel holds: the trigger's own values, then its conditions. */

/**
 * Kinds use their names. Workspace and private statuses use their IDs.
 */
function StatusItems({
  statuses,
}: {
  statuses: ReturnType<typeof namedStatuses>;
}) {
  return (
    <>
      {ticketStatuses.map((status) => (
        <DropdownMenuRadioItem key={status} value={status}>
          <StatusIcon status={status} decorative />
          {status}
        </DropdownMenuRadioItem>
      ))}
      <NamedStatusGroups
        statuses={statuses}
        item={({ id, kind, color, label }) => (
          <DropdownMenuRadioItem key={id} value={id}>
            <StatusIcon status={kind} color={color} decorative />
            {label}
          </DropdownMenuRadioItem>
        )}
      />
    </>
  );
}

/** Workspace and Project choices each carry their own menu heading. */
export function NamedStatusGroups({
  statuses,
  item,
}: {
  statuses: ReturnType<typeof namedStatuses>;
  item: (status: ReturnType<typeof namedStatuses>[number]) => ReactNode;
}) {
  const groups = new Map<string, typeof statuses>();
  for (const status of statuses) {
    const group = groups.get(status.group);
    if (group) group.push(status);
    else groups.set(status.group, [status]);
  }
  return [...groups].map(([group, choices]) => {
    return (
      <DropdownMenuGroup key={group} aria-label={group}>
        <DropdownMenuSeparator />
        <DropdownMenuLabel>{group}</DropdownMenuLabel>
        {choices.map(item)}
      </DropdownMenuGroup>
    );
  });
}

/** A value chosen from a menu. `name` is the control's name with its value. */
export function Pick({
  name,
  text,
  menu,
  children,
}: {
  name: string;
  text: string;
  /** What the menu is called. */
  menu: string;
  children: ReactNode;
}) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="outline"
          className="w-full justify-start"
          aria-label={name}
        >
          <span className="flow-pick-text">{text}</span>
          <ChevronDown aria-hidden />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" aria-label={menu}>
        {children}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

function typeChoices(workflow?: WorkflowSetup) {
  return ticketTypeChoices(workflow?.ticket_types ?? []).filter(
    (choice) => !choice.synthetic,
  );
}

export function TypeTargetPick({
  label,
  value,
  workflow,
  onChange,
}: {
  label: string;
  value: string | null;
  workflow?: WorkflowSetup | undefined;
  onChange: (id: string) => void;
}) {
  const text = typeText(value, workflow);
  const choices = typeChoices(workflow);
  return (
    <Pick name={`${label}: ${text}`} text={text} menu={label}>
      <DropdownMenuRadioGroup value={value ?? ""} onValueChange={onChange}>
        {choices.map((choice) => (
          <DropdownMenuRadioItem key={choice.value} value={choice.value}>
            {choice.icon}
            {choice.label}
          </DropdownMenuRadioItem>
        ))}
      </DropdownMenuRadioGroup>
      {choices.length === 0 && (
        <DropdownMenuItem disabled>No ticket types to choose</DropdownMenuItem>
      )}
    </Pick>
  );
}

function TypeConditionPick({
  selected,
  workflow,
  onChange,
}: {
  selected: string[];
  workflow?: WorkflowSetup | undefined;
  onChange: (types: string[]) => void;
}) {
  const choices = typeChoices(workflow);
  const picked = selected.length
    ? OR.format(selected.map((id) => typeText(id, workflow)))
    : "";
  const held = selected.filter(
    (id) => !choices.some((choice) => choice.value === id),
  );
  return (
    <Pick
      name={picked ? `Ticket type is: ${picked}` : "Ticket type is"}
      text={picked || "Choose ticket types"}
      menu="Ticket type is"
    >
      {!choices.length && !held.length && (
        <DropdownMenuItem disabled>No ticket types to choose</DropdownMenuItem>
      )}
      {choices.map((choice) => (
        <DropdownMenuCheckboxItem
          key={choice.value}
          onSelect={(event) => event.preventDefault()}
          checked={selected.includes(choice.value)}
          onCheckedChange={(checked) =>
            onChange(
              checked
                ? [...selected, choice.value]
                : selected.filter((id) => id !== choice.value),
            )
          }
        >
          {choice.icon}
          {choice.label}
        </DropdownMenuCheckboxItem>
      ))}
      {held.map((id) => (
        <DropdownMenuCheckboxItem
          key={id}
          checked
          onSelect={(event) => event.preventDefault()}
          onCheckedChange={() =>
            onChange(selected.filter((type) => type !== id))
          }
        >
          <X aria-hidden="true" />
          {typeText(id, workflow)}
        </DropdownMenuCheckboxItem>
      ))}
    </Pick>
  );
}

function TagField({
  tag,
  note,
  onChange,
}: {
  tag: string;
  note: string;
  onChange: (tag: string) => void;
}) {
  const id = useId();
  return (
    <div className="flow-panel-section">
      <label htmlFor={id}>Tag</label>
      <Input
        id={id}
        placeholder="e.g. ready-for-triage"
        value={tag}
        // Tags are stored in lower case; show the tag as it will match.
        onChange={(event) => onChange(event.target.value.toLowerCase())}
      />
      <p className="flow-panel-note">{note}</p>
    </div>
  );
}

/** Each way to repeat as it is when first chosen. */
const NEW_SCHEDULES: {
  [Kind in AutomationSchedule["kind"]]: Extract<
    AutomationSchedule,
    { kind: Kind }
  >;
} = {
  every_hours: { kind: "every_hours", hours: 6 },
  weekly: { kind: "weekly", time: "09:00", weekdays: ["mon"] },
};

/** The most hours between two runs, a week, as the core allows (`automations.rs`). */
const MOST_HOURS = 168;

/** "Every N hours": saved when it is finished, and a range said while it is not. */
function HoursInput({
  id,
  hours,
  onChange,
}: {
  id: string;
  hours: number;
  onChange: (hours: number) => void;
}) {
  const noteId = useId();
  const field = useWholeNumber({
    value: hours,
    most: MOST_HOURS,
    onCommit: onChange,
  });
  return (
    <>
      <div className="flow-inline">
        <Input
          {...field.inputProps}
          id={id}
          aria-label="Hours"
          aria-invalid={field.invalid || undefined}
          aria-describedby={field.invalid ? noteId : undefined}
        />
        <span>{hours === 1 ? "hour" : "hours"}</span>
      </div>
      {field.invalid && (
        <p id={noteId} role="alert" className="flow-panel-note">
          Every 1 to {MOST_HOURS} hours. For longer, use At set times.
        </p>
      )}
    </>
  );
}

/**
 * When a schedule runs: every few hours, or at a time on chosen weekdays, in
 * this computer's time. There is nothing finer to set.
 */
function ScheduleFields({
  schedule,
  onChange,
}: {
  schedule: AutomationSchedule;
  onChange: (schedule: AutomationSchedule) => void;
}) {
  const id = useId();
  return (
    <>
      <div className="flow-panel-section">
        <span aria-hidden="true">Repeat</span>
        <div>
          <SegmentedControl
            aria-label="Repeat"
            value={schedule.kind}
            onValueChange={(kind) => onChange(NEW_SCHEDULES[kind])}
            options={[
              { value: "every_hours", label: "Every few hours" },
              { value: "weekly", label: "At set times" },
            ]}
          />
        </div>
      </div>
      {schedule.kind === "every_hours" ? (
        <div className="flow-panel-section">
          <label htmlFor={id}>Every</label>
          <HoursInput
            id={id}
            hours={schedule.hours}
            onChange={(hours) => onChange({ ...schedule, hours })}
          />
        </div>
      ) : (
        <div className="flow-panel-section">
          <label htmlFor={id}>Time</label>
          <Input
            id={id}
            type="time"
            value={schedule.time}
            onChange={(event) =>
              onChange({ ...schedule, time: event.target.value })
            }
          />
          <div className="flow-days" role="group" aria-label="Days">
            {WEEKDAYS.map((day) => {
              const chosen = schedule.weekdays.includes(day);
              return (
                <Button
                  key={day}
                  variant={chosen ? "default" : "outline"}
                  size="icon-sm"
                  aria-pressed={chosen}
                  aria-label={dayName(day)}
                  onClick={() =>
                    onChange({
                      ...schedule,
                      // Kept in the order of the week.
                      weekdays: WEEKDAYS.filter((item) =>
                        item === day
                          ? !chosen
                          : schedule.weekdays.includes(item),
                      ),
                    })
                  }
                >
                  {dayName(day).slice(0, 2)}
                </Button>
              );
            })}
          </div>
        </div>
      )}
      <p className="flow-panel-note">
        If ticketd is closed then, it runs once when ticketd next starts.
      </p>
    </>
  );
}

/** To and From of a status trigger. */
function StatusTriggerFields({
  trigger,
  projects,
  conditions,
  onChange,
  names,
}: {
  names?: CardNames | undefined;
  trigger: Extract<AutomationTrigger, { kind: "status_changed" }>;
  projects: Project[];
  conditions: AutomationCondition[];
  onChange: (trigger: AutomationTrigger) => void;
}) {
  const workspaceStatuses = useWorkspaceStatusColumns();
  const statuses = namedStatuses(projects, conditions, workspaceStatuses);
  /** The trigger with this side set to what a radio value stands for. */
  const set = (side: "to" | "from", value: string) => {
    const own = statuses.find((status) => status.id === value);
    const next = {
      ...trigger,
      [side]:
        own?.kind ?? ticketStatuses.find((status) => status === value) ?? null,
    };
    delete next[`${side}_project_status`];
    if (own) next[`${side}_project_status`] = own.id;
    onChange(next);
  };
  const text = (side: "to" | "from") => {
    const kind = trigger[side];
    return (
      kind &&
      statusText(
        kind,
        trigger[`${side}_project_status`],
        projects,
        workspaceStatuses,
        names?.deletedStatuses,
      )
    );
  };
  return (
    <>
      <div className="flow-panel-section">
        <span aria-hidden="true">To</span>
        <Pick
          name={`To: ${text("to") ?? "choose a status"}`}
          text={text("to") ?? "Choose a status"}
          menu="To"
        >
          {/* Radio items, so the menu says which one is chosen. */}
          <DropdownMenuRadioGroup
            value={trigger.to_project_status ?? trigger.to ?? ""}
            onValueChange={(value) => set("to", value)}
          >
            <StatusItems statuses={statuses} />
          </DropdownMenuRadioGroup>
        </Pick>
      </div>
      <div className="flow-panel-section flow-panel-next">
        <span aria-hidden="true">From</span>
        <Pick
          name={`From: ${text("from") ?? "Any status"}`}
          text={text("from") ?? "Any status"}
          menu="From"
        >
          {/* "" is Any status: a radio value cannot be null. */}
          <DropdownMenuRadioGroup
            value={trigger.from_project_status ?? trigger.from ?? ""}
            onValueChange={(value) => set("from", value)}
          >
            <StatusItems statuses={statuses} />
            <DropdownMenuSeparator />
            <DropdownMenuRadioItem value="">
              <X aria-hidden="true" />
              Any status
            </DropdownMenuRadioItem>
          </DropdownMenuRadioGroup>
        </Pick>
      </div>
    </>
  );
}

/** The values a trigger of this kind takes; some take none. */
export function TriggerFields({
  names,
  trigger,
  projects = [],
  conditions = [],
  onChange,
}: {
  names?: CardNames | undefined;
  trigger: AutomationTrigger;
  projects?: Project[];
  conditions?: AutomationCondition[];
  onChange: (trigger: AutomationTrigger) => void;
}) {
  switch (trigger.kind) {
    case "tag_added":
      return (
        <TagField
          tag={trigger.tag}
          note="Starts when this tag is added to a ticket, or a ticket is created with it."
          onChange={(tag) => onChange({ ...trigger, tag })}
        />
      );
    case "tag_removed":
      return (
        <TagField
          tag={trigger.tag}
          note="Starts when this tag is removed from a ticket."
          onChange={(tag) => onChange({ ...trigger, tag })}
        />
      );
    case "status_changed":
      return (
        <StatusTriggerFields
          trigger={trigger}
          names={names}
          projects={projects}
          conditions={conditions}
          onChange={onChange}
        />
      );
    case "ticket_updated":
      return (
        <p className="flow-panel-note">
          Starts when a ticket&apos;s title, description, project or Plan
          changes.
        </p>
      );
    case "activity_created":
      return (
        <p className="flow-panel-note">
          Starts when an update is posted on a ticket.
        </p>
      );
    case "agent_assigned":
      return (
        <p className="flow-panel-note">
          Starts when you or a command on this computer assigns an Agent to a
          ticket. Not for Assign and start, or an assignment that arrives
          through sync.
        </p>
      );
    case "ticket_type_changed":
      return (
        <div className="flow-panel-section">
          <span aria-hidden="true">To</span>
          <TypeTargetPick
            label="To"
            value={trigger.to}
            workflow={names?.workflow}
            onChange={(to) => onChange({ ...trigger, to })}
          />
        </div>
      );
    case "schedule":
      return (
        <ScheduleFields
          schedule={trigger.schedule}
          onChange={(schedule) => onChange({ ...trigger, schedule })}
        />
      );
    case "by_hand":
      return (
        <p className="flow-panel-note">
          Starts only when you press Run now. It runs without a ticket, so its
          agent works from its instructions alone.
        </p>
      );
    default:
      return null;
  }
}

/** The condition kinds, as the Add condition menu offers them. */
const ADDABLE: {
  label: string;
  note: string;
  blank: AutomationCondition;
}[] = [
  {
    label: "Project",
    note: "Is one of the projects you choose",
    blank: { kind: "project", any_of: [] },
  },
  {
    label: "Source",
    note: "Is one of the sources you choose",
    blank: { kind: "source", any_of: [] },
  },
  {
    label: "Ticket type",
    note: "Is one of the ticket types you choose",
    blank: { kind: "ticket_type", any_of: [] },
  },
  {
    label: "Tags",
    note: "Has, or does not have, a tag",
    blank: { kind: "tag", tag: "", has: true },
  },
];

/**
 * The conditions that narrow a trigger, one row each. A ticket has one project
 * and one source, so each of those is one row naming several; tags take a row
 * per tag.
 */
export function ConditionRows({
  workflow,
  conditions,
  projects,
  onChange,
}: {
  workflow?: WorkflowSetup | undefined;
  conditions: AutomationCondition[];
  projects: Project[];
  onChange: (conditions: AutomationCondition[]) => void;
}) {
  const { entries: sources } = useSources();
  const providers = [...new Set(sources.map(({ source }) => source.provider))];
  const sourceNote = OR.format([
    ...providers.map((provider) => sourceName(provider, sources)),
    "Local",
  ]);
  const set = (index: number, condition: AutomationCondition) =>
    onChange(conditions.map((item, at) => (at === index ? condition : item)));
  return (
    <div className="flow-panel-section">
      <h4>Only when</h4>
      {conditions.map((condition, index) => {
        const sourceOptions =
          condition.kind === "source"
            ? [...new Set([...providers, LOCAL_SOURCE, ...condition.any_of])]
            : [];
        const has =
          condition.kind === "tag" && (condition.has ? "has" : "does not have");
        // The projects or the source it names; nothing until one is chosen.
        const value =
          condition.kind !== "tag" && condition.any_of.length > 0
            ? OR.format(
                condition.any_of.map((item) =>
                  condition.kind === "project"
                    ? projectName(item, projects)
                    : condition.kind === "ticket_type"
                      ? typeText(item, workflow)
                      : sourceName(item, sources),
                ),
              )
            : null;
        const label =
          condition.kind === "tag"
            ? "Tag"
            : condition.kind === "project"
              ? "Project"
              : condition.kind === "ticket_type"
                ? "Ticket type"
                : "Source";
        const words =
          condition.kind === "tag"
            ? `Tag ${has} ${condition.tag}`.trim()
            : value
              ? `${label} is ${value}`
              : label;
        return (
          // Rows have no identity of their own, and none is reordered.
          <div key={index} className="flow-condition">
            <strong>{label}</strong>
            <div className="flow-condition-value">
              {condition.kind === "tag" ? (
                <>
                  <Pick name={`Tag: ${has}`} text={has || ""} menu="Tag">
                    {[true, false].map((has) => (
                      <DropdownMenuItem
                        key={String(has)}
                        onSelect={() => set(index, { ...condition, has })}
                      >
                        {has ? (
                          <Check aria-hidden="true" />
                        ) : (
                          <X aria-hidden="true" />
                        )}
                        {has ? "has" : "does not have"}
                      </DropdownMenuItem>
                    ))}
                  </Pick>
                  <Input
                    aria-label="Condition tag"
                    placeholder="e.g. bug"
                    value={condition.tag}
                    onChange={(event) =>
                      set(index, {
                        ...condition,
                        tag: event.target.value.toLowerCase(),
                      })
                    }
                  />
                </>
              ) : condition.kind === "ticket_type" ? (
                <TypeConditionPick
                  selected={condition.any_of}
                  workflow={workflow}
                  onChange={(any_of) => set(index, { ...condition, any_of })}
                />
              ) : condition.kind === "project" ? (
                <Pick
                  name={value ? `Project is: ${value}` : "Project is"}
                  text={value ? `is ${value}` : "Choose projects"}
                  menu="Project is"
                >
                  {!projects.some(
                    (project) =>
                      !project.archived ||
                      condition.any_of.includes(project.id),
                  ) && (
                    <DropdownMenuItem disabled>
                      No projects to choose
                    </DropdownMenuItem>
                  )}
                  {projects
                    .filter(
                      (project) =>
                        !project.archived ||
                        condition.any_of.includes(project.id),
                    )
                    .map((project) => (
                      <DropdownMenuCheckboxItem
                        key={project.id}
                        // Open for the next pick: one condition names several.
                        onSelect={(event) => event.preventDefault()}
                        checked={condition.any_of.includes(project.id)}
                        onCheckedChange={(checked) =>
                          set(index, {
                            ...condition,
                            any_of: checked
                              ? [...condition.any_of, project.id]
                              : condition.any_of.filter(
                                  (id) => id !== project.id,
                                ),
                          })
                        }
                      >
                        <Folder aria-hidden="true" />
                        {projectName(project.id, projects)}
                      </DropdownMenuCheckboxItem>
                    ))}
                </Pick>
              ) : (
                <Pick
                  name={value ? `Source is: ${value}` : "Source is"}
                  text={value ? `is ${value}` : "Choose sources"}
                  menu="Source is"
                >
                  {/* One of several, like the projects. */}
                  {sourceOptions.map((source) => (
                    <DropdownMenuCheckboxItem
                      key={source}
                      // Open for the next pick: one condition names several.
                      onSelect={(event) => event.preventDefault()}
                      checked={condition.any_of.includes(source)}
                      onCheckedChange={(checked) =>
                        set(index, {
                          ...condition,
                          // Kept in the order the menu lists them.
                          any_of: sourceOptions.filter((item) =>
                            item === source
                              ? checked
                              : condition.any_of.includes(item),
                          ),
                        })
                      }
                    >
                      {source === LOCAL_SOURCE ? (
                        <HardDrive aria-hidden="true" />
                      ) : (
                        <Link2 aria-hidden="true" />
                      )}
                      {sourceName(source, sources)}
                    </DropdownMenuCheckboxItem>
                  ))}
                </Pick>
              )}
            </div>
            <IconButton
              label={`Remove condition: ${words}`}
              onClick={() =>
                onChange(conditions.filter((_, at) => at !== index))
              }
            >
              <X aria-hidden />
            </IconButton>
          </div>
        );
      })}
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button variant="outline" size="sm" className="self-start">
            Add condition
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent
          align="start"
          className="w-70"
          aria-label="Add condition"
        >
          {ADDABLE.filter(
            ({ blank }) =>
              blank.kind !== "ticket_type" || workflow?.ticket_types.length,
          ).map(({ label, note, blank }) => {
            const taken =
              blank.kind !== "tag" &&
              conditions.some((item) => item.kind === blank.kind);
            const Icon =
              blank.kind === "project"
                ? Folder
                : blank.kind === "source"
                  ? Link2
                  : blank.kind === "ticket_type"
                    ? Shapes
                    : Tag;
            return (
              <DropdownMenuItem
                key={label}
                className="items-start whitespace-normal"
                // Not `disabled`, which the arrow keys skip: it stays in reach
                // and says why it is unavailable.
                {...(taken
                  ? {
                      "aria-disabled": true,
                      // Drawn as a disabled item is.
                      "data-disabled": "",
                      onSelect: (event: Event) => event.preventDefault(),
                    }
                  : { onSelect: () => onChange([...conditions, blank]) })}
              >
                <Icon aria-hidden="true" className="mt-0.5" />
                <span className="flow-menu-item-text">
                  {label}
                  <small>
                    {taken
                      ? "Already a condition"
                      : blank.kind === "source"
                        ? sourceNote
                        : note}
                  </small>
                </span>
              </DropdownMenuItem>
            );
          })}
        </DropdownMenuContent>
      </DropdownMenu>
      {conditions.length > 0 && (
        <p className="flow-panel-note">All conditions must match.</p>
      )}
    </div>
  );
}
