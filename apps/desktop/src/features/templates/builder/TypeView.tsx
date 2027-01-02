/** What a ticket of one type is made of in a template: an example, its way and who. */
import { Fragment, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectSeparator,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { AgentFace } from "@/features/agents/AgentFace";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import { FIELD_ICONS } from "@/features/tickets/field-look";
import {
  freeName as freeFieldName,
  TYPES,
  TYPE_LABELS,
} from "@/features/workflow/field-types";
import type { FieldType } from "@/lib/api/client";

import { DraftText } from "./DraftText";
import {
  addAgent,
  addInstruction,
  addWorkflow,
  editorAgents,
  EVERY_TICKET,
  renameType,
  same,
  type Draft,
  type DraftExample,
  type DraftField,
  type DraftType,
  type DraftWorkflow,
  type ExampleValue,
} from "./draft-model";
import type { DraftEditing } from "./use-draft";

/** What the panel beside the Workflow shows. */
export type Shown =
  | { kind: "type" }
  | { kind: "look" }
  | { kind: "tags" }
  | { kind: "field"; id: string }
  | { kind: "instruction"; id: string }
  | { kind: "agent"; id: string }
  | {
      kind: "step";
      id: string;
      outcome?: { id: string } | undefined;
      rename?: boolean;
    };

function Row({
  icon,
  name,
  says,
  onOpen,
}: {
  icon: ReactNode;
  name: string;
  says: string;
  onOpen: () => void;
}) {
  return (
    <li>
      <button type="button" onClick={onOpen}>
        {icon}
        <span>{name}</span>
        <small>{says}</small>
        <DesktopIcon name="ChevronRight" size={14} />
      </button>
    </li>
  );
}

function Add({ label, onAdd }: { label: string; onAdd: () => void }) {
  return (
    <span className="tpl-add">
      <Button variant="ghost" size="compact" onClick={onAdd}>
        <DesktopIcon name="Plus" data-icon="inline-start" />
        {label}
      </Button>
    </span>
  );
}

const exampleOf = (draft: Draft, type: DraftType) =>
  draft.examples.find((one) => one.type && same(one.type, type.name));

export function TypeView({
  editing,
  type,
  workflow,
  onShow,
}: {
  editing: DraftEditing;
  type: DraftType;
  workflow: DraftWorkflow | undefined;
  onShow: (shown: Shown) => void;
}) {
  const { draft, edit } = editing;
  const change = (act: (type: DraftType, draft: Draft) => void) =>
    edit((next) => {
      const found = next.types.find(({ id }) => id === type.id);
      if (found) act(found, next);
    });
  const example = exampleOf(draft, type);
  /** Changes the type's example ticket, making one for the first entry. */
  const changeExample = (act: (example: DraftExample) => void) =>
    change((found, next) => {
      let one = exampleOf(next, found);
      if (!one) {
        one = { type: found.name, title: "" };
        next.examples.push(one);
      }
      act(one);
    });
  const fields = (type.fields ?? []).flatMap(
    (name) => draft.fields.find((field) => same(field.name, name)) ?? [],
  );
  const others = draft.fields.filter((field) => !fields.includes(field));
  const start = workflow?.steps.find((step) => step.start);
  const instructions = draft.instructions.filter(
    ({ read_for = EVERY_TICKET }) =>
      read_for === EVERY_TICKET || same(read_for, type.name),
  );
  const agents = editorAgents(draft.agents);
  // The Agents of this type's Workflow, and any that no Workflow names yet.
  const named = (flows: readonly DraftWorkflow[], name: string) =>
    flows.some((flow) =>
      flow.steps.some(
        ({ who }) => typeof who === "object" && same(who.agent, name),
      ),
    );
  const listed = draft.agents
    .map((agent, at) => ({ agent, face: agents[at]! }))
    .filter(
      ({ agent }) =>
        (workflow && named([workflow], agent.name)) ||
        (!!type.agent && same(type.agent, agent.name)) ||
        !named(draft.workflows, agent.name),
    );

  function addField(kind: FieldType) {
    const id = crypto.randomUUID();
    change((found, next) => {
      const name = freeFieldName(
        TYPE_LABELS[kind],
        next.fields.map((field) => field.name),
      );
      next.fields.push({ id, name, type: kind, options: [] });
      found.fields = [...(found.fields ?? []), name];
    });
    onShow({ kind: "field", id });
  }

  return (
    <aside className="flow-panel" aria-label={type.name}>
      <div className="flow-panel-head">
        <h3>
          <TagChoiceIcon
            color={type.color ?? "neutral"}
            icon={type.icon ? { kind: "builtin", glyph: type.icon } : null}
            size="small"
          />
          <NameInput
            key={type.name}
            value={type.name}
            refuse={(name) =>
              draft.types.some(
                (one) => one.id !== type.id && same(one.name, name),
              )
            }
            onSave={(name) =>
              change((found, next) => renameType(next, found, name))
            }
          />
        </h3>
        <IconButton
          label={`Name and look of ${type.name}`}
          onClick={() => onShow({ kind: "look" })}
        >
          <DesktopIcon name="Ellipsis" />
        </IconButton>
      </div>

      <div className="flow-panel-section">
        <span>Example ticket</span>
        <DraftText
          hideLabel
          bare
          label="Example title"
          placeholder="Name an example ticket"
          value={example?.title ?? ""}
          onSave={(title) => changeExample((one) => (one.title = title))}
        />
        <div className="tpl-props">
          <span>Description</span>
          <Popover>
            <PopoverTrigger asChild>
              <Button variant="outline" size="compact">
                <span className="flow-pick-text">
                  {example?.ask || "Add a description"}
                </span>
              </Button>
            </PopoverTrigger>
            <PopoverContent align="end" className="w-90">
              <DraftText
                area
                hideLabel
                bare
                label="Description"
                value={example?.ask ?? ""}
                onSave={(ask) =>
                  changeExample((one) => {
                    if (ask) one.ask = ask;
                    else delete one.ask;
                  })
                }
              />
            </PopoverContent>
          </Popover>
          {start && (
            <>
              <span>Status</span>
              <span className="tpl-value">
                <StatusIcon
                  status={start.kind}
                  color={start.color}
                  decorative
                />
                {start.name}
              </span>
            </>
          )}
          {fields.map((field) => (
            <Fragment key={field.id}>
              <span>{field.name}</span>
              <FieldValue
                field={field}
                value={exampleValue(example, field)}
                onValue={(value) =>
                  changeExample((one) => {
                    const values = { ...one.fields };
                    const kept = Object.keys(values).find((key) =>
                      same(key, field.name),
                    );
                    if (kept) delete values[kept];
                    if (value !== undefined) values[field.name] = value;
                    one.fields = values;
                  })
                }
              />
              <IconButton
                label={`Edit the field ${field.name}`}
                size="icon-compact"
                onClick={() => onShow({ kind: "field", id: field.id })}
              >
                <DesktopIcon name="Pencil" size={14} />
              </IconButton>
            </Fragment>
          ))}
          <span>Tags</span>
          <Select
            value={example?.tags?.[0] ?? "-"}
            onValueChange={(name) =>
              changeExample((one) => {
                one.tags = name === "-" ? [] : [name];
              })
            }
          >
            <SelectTrigger size="sm" variant="filled" aria-label="Example tags">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="-">None</SelectItem>
              {draft.tags.map(({ id, name }) => (
                <SelectItem key={id} value={name}>
                  {name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <IconButton
            label="Edit tags"
            size="icon-compact"
            onClick={() => onShow({ kind: "tags" })}
          >
            <DesktopIcon name="Pencil" size={14} />
          </IconButton>
        </div>
        <DropdownMenu>
          <span className="tpl-add">
            <DropdownMenuTrigger asChild>
              <Button variant="ghost" size="compact">
                <DesktopIcon name="Plus" data-icon="inline-start" />
                Add a field
              </Button>
            </DropdownMenuTrigger>
          </span>
          <DropdownMenuContent align="start">
            {others.length > 0 && (
              <>
                <DropdownMenuLabel>In this template</DropdownMenuLabel>
                {others.map((field) => (
                  <DropdownMenuItem
                    key={field.id}
                    onSelect={() =>
                      change((found) => {
                        found.fields = [...(found.fields ?? []), field.name];
                      })
                    }
                  >
                    <DesktopIcon name={FIELD_ICONS[field.type]} size={14} />
                    {field.name}
                  </DropdownMenuItem>
                ))}
                <DropdownMenuSeparator />
              </>
            )}
            <DropdownMenuLabel>New field</DropdownMenuLabel>
            {TYPES.filter((kind) => kind !== "agent").map((kind) => (
              <DropdownMenuItem key={kind} onSelect={() => addField(kind)}>
                <DesktopIcon name={FIELD_ICONS[kind]} size={14} />
                {TYPE_LABELS[kind]}
              </DropdownMenuItem>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>
      </div>

      <div className="flow-panel-section">
        <div className="tpl-props">
          <span id="tpl-follows">Follows</span>
          <Select
            value={workflow?.name ?? ""}
            onValueChange={(name) =>
              change((found, next) => {
                found.workflow =
                  name === "\u0000new"
                    ? addWorkflow(next, `${found.name} workflow`).name
                    : name;
              })
            }
          >
            <SelectTrigger
              size="sm"
              variant="filled"
              aria-labelledby="tpl-follows"
            >
              <SelectValue placeholder="Choose a workflow" />
            </SelectTrigger>
            <SelectContent>
              {draft.workflows.map(({ id, name }) => (
                <SelectItem key={id} value={name}>
                  {name}
                </SelectItem>
              ))}
              <SelectSeparator />
              <SelectItem value={"\u0000new"}>New workflow</SelectItem>
            </SelectContent>
          </Select>
        </div>
        <p className="flow-panel-note">
          Automatic starts are off at first. You turn them on after adding it.
        </p>
      </div>

      <div className="flow-panel-section">
        <span>Instructions</span>
        <ul className="wfl-from">
          {instructions.map(({ id, name, read_for = EVERY_TICKET }) => (
            <Row
              key={id}
              icon={
                <DesktopIcon
                  name={name === "Agent guide" ? "BookOpen" : "FileText"}
                />
              }
              name={name}
              says={
                read_for === EVERY_TICKET ? "Every type" : `Only ${type.name}`
              }
              onOpen={() => onShow({ kind: "instruction", id })}
            />
          ))}
        </ul>
        <Add
          label="Add an instruction"
          onAdd={() => {
            const id = edit((next) => {
              const found = next.types.find((one) => one.id === type.id);
              return addInstruction(next, found).id;
            });
            onShow({ kind: "instruction", id });
          }}
        />
      </div>

      <div className="flow-panel-section">
        <span>Agents</span>
        <ul className="wfl-from">
          {listed.map(({ agent, face }) => (
            <Row
              key={agent.id}
              icon={<AgentFace agent={face} size={20} />}
              name={agent.name}
              says={agent.role}
              onOpen={() => onShow({ kind: "agent", id: agent.id })}
            />
          ))}
        </ul>
        {listed.length === 0 && (
          <Add
            label="Add an Agent"
            onAdd={() => {
              const id = edit((next) => addAgent(next).id);
              onShow({ kind: "agent", id });
            }}
          />
        )}
        {listed.length > 0 && (
          <p className="flow-panel-note">They can only read at first.</p>
        )}
      </div>
    </aside>
  );
}

/** The type's name, edited where the panel says it. */
function NameInput({
  value,
  refuse,
  onSave,
}: {
  value: string;
  refuse: (name: string) => boolean;
  onSave: (name: string) => void;
}) {
  return (
    <span className="tpl-type-name">
      <Input
        variant="inline"
        aria-label="Name of this type"
        defaultValue={value}
        onKeyDown={(event) => {
          if (event.key === "Enter") event.currentTarget.blur();
          if (event.key === "Escape") {
            event.currentTarget.value = value;
            event.currentTarget.blur();
          }
        }}
        onBlur={(event) => {
          const name = event.target.value.trim();
          if (name && name !== value && !refuse(name)) onSave(name);
          else event.target.value = value;
        }}
      />
    </span>
  );
}

const exampleValue = (
  example: DraftExample | undefined,
  field: DraftField,
): ExampleValue | undefined =>
  Object.entries(example?.fields ?? {}).find(([key]) =>
    same(key, field.name),
  )?.[1];

/** What the example ticket holds in one field. */
function FieldValue({
  field,
  value,
  onValue,
}: {
  field: DraftField;
  value: ExampleValue | undefined;
  onValue: (value: ExampleValue | undefined) => void;
}) {
  const label = `Example ${field.name}`;
  if (field.type === "single" || field.type === "multiple") {
    const chosen = Array.isArray(value) ? value[0] : value;
    return (
      <Select
        value={typeof chosen === "string" ? chosen : "-"}
        onValueChange={(name) =>
          onValue(
            name === "-"
              ? undefined
              : field.type === "multiple"
                ? [name]
                : name,
          )
        }
      >
        <SelectTrigger size="sm" variant="filled" aria-label={label}>
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem value="-">Empty</SelectItem>
          {field.options.map(({ id, name, color }) => (
            <SelectItem key={id} value={name}>
              <TagChoiceIcon color={color} size="small" />
              {name}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    );
  }
  if (field.type === "checkbox")
    return (
      <Select
        value={value === true ? "yes" : value === false ? "no" : "-"}
        onValueChange={(next) =>
          onValue(next === "-" ? undefined : next === "yes")
        }
      >
        <SelectTrigger size="sm" variant="filled" aria-label={label}>
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem value="-">Empty</SelectItem>
          <SelectItem value="yes">Yes</SelectItem>
          <SelectItem value="no">No</SelectItem>
        </SelectContent>
      </Select>
    );
  return (
    <Input
      key={String(value ?? "")}
      aria-label={label}
      type={field.type === "number" ? "number" : "text"}
      defaultValue={String(value ?? "")}
      onBlur={(event) => {
        const text = event.target.value.trim();
        const next =
          field.type === "number" && text ? Number(text) : text || undefined;
        if (next !== value) onValue(next);
      }}
    />
  );
}
