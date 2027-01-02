/**
 * The panels beside a draft's Workflow that are not a step: a field, what Agents
 * read first, an Agent it brings, its tags and a type's name and look.
 */
import { useState, type ReactNode } from "react";
import { RadioGroup } from "radix-ui";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { AgentFace } from "@/features/agents/AgentFace";
import { StepPanel } from "@/features/automations/StepPanel";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { TagIconPicker } from "@/features/settings/tags/TagIconPicker";
import { FIELD_ICONS } from "@/features/tickets/field-look";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import { FieldPlacement, Options } from "@/features/workflow/FieldSettings";
import { moved } from "@/features/workflow/drag";
import { isChoice } from "@/features/workflow/field-types";
import {
  ticketTagColors,
  type TicketTagColor,
} from "@/lib/api/ticket-tag-groups";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { DraftMarkdown, DraftText } from "./DraftText";
import {
  editorAgents,
  EVERY_TICKET,
  removeAgent,
  removeField,
  removeType,
  renameAgent,
  renameField,
  renameOption,
  renameTag,
  renameType,
  same,
  type Draft,
  type DraftAgent,
  type DraftField,
  type DraftInstruction,
  type DraftType,
  type DraftWorkflow,
} from "./draft-model";
import type { DraftEditing } from "./use-draft";

type PanelProps = { editing: DraftEditing; onClose: () => void };

const colorName = (color: string) =>
  color.charAt(0).toUpperCase() + color.slice(1);

/** Refuses a name another part of the same list already has. */
const taken =
  (list: readonly { id: string; name: string }[], self: string, kind: string) =>
  (name: string) =>
    list.some((one) => one.id !== self && same(one.name, name))
      ? `Another ${kind} already has this name.`
      : null;

function PanelEnd({
  label,
  onRemove,
}: {
  label: string;
  onRemove: () => void;
}) {
  return (
    <div className="flow-panel-section wf-panel-end">
      <Button variant="ghost" size="compact" onClick={onRemove}>
        <DesktopIcon name="Trash2" data-icon="inline-start" />
        {label}
      </Button>
    </div>
  );
}

function Panel({
  title,
  icon,
  onClose,
  onRemove,
  children,
}: {
  title: string;
  icon: ReactNode;
  onClose: () => void;
  /** Taking the part out of the template, kept in the head's menu. */
  onRemove?: () => void;
  children: ReactNode;
}) {
  return (
    <StepPanel
      title={title}
      icon={icon}
      onClose={onClose}
      actions={
        onRemove && (
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <IconButton label="More">
                <DesktopIcon name="Ellipsis" size="inherit" />
              </IconButton>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuItem onSelect={onRemove}>
                <DesktopIcon name="Trash2" size={14} />
                Remove from the template
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        )
      }
    >
      {children}
    </StepPanel>
  );
}

/** Changes one part, found again in the draft being changed. */
const part = <T extends { id: string }>(
  list: readonly T[],
  id: string,
): T | undefined => list.find((one) => one.id === id);

export function FieldView({
  editing,
  fieldId,
  onClose,
}: PanelProps & { fieldId: string }) {
  const { draft, edit } = editing;
  const field = part(draft.fields, fieldId);
  if (!field) return null;
  const change = (act: (field: DraftField, draft: Draft) => void) =>
    edit((next) => {
      const found = part(next.fields, fieldId);
      if (found) act(found, next);
    });
  const types = draft.types.map((type) => ({
    value: type.id,
    name: type.name,
    color: type.color,
    icon: type.icon
      ? { kind: "builtin" as const, glyph: type.icon }
      : (null as null),
  }));
  const asks = draft.types
    .filter((type) => type.fields?.some((name) => same(name, field.name)))
    .map(({ id }) => id);
  const done = async () => null;
  return (
    <Panel
      title={field.name}
      icon={<DesktopIcon name={FIELD_ICONS[field.type]} />}
      onClose={onClose}
    >
      <DraftText
        label="Name"
        required
        value={field.name}
        refuse={taken(draft.fields, field.id, "field")}
        onSave={(name) =>
          change((found, next) => renameField(next, found, name))
        }
      />
      {isChoice(field.type) && (
        <Options
          field={field}
          shared={[]}
          onAdd={(name, color) => {
            if (field.options.some((option) => same(option.name, name)))
              return Promise.resolve("This option is already there.");
            change((found) =>
              found.options.push({ id: crypto.randomUUID(), name, color }),
            );
            return done();
          }}
          onEdit={(option, entries) => {
            if (
              entries.name &&
              field.options.some(
                (one) => one.id !== option && same(one.name, entries.name!),
              )
            )
              return Promise.resolve("This option is already there.");
            change((found, next) => {
              const one = part(found.options, option);
              if (!one) return;
              if (entries.color) one.color = entries.color;
              if (entries.name) renameOption(next, found, one, entries.name);
            });
            return done();
          }}
          onRemove={(option) =>
            change((found) => {
              found.options = found.options.filter(({ id }) => id !== option);
            })
          }
          onMove={(option, beside) =>
            change((found) => {
              const from = found.options.findIndex(({ id }) => id === option);
              const to = found.options.findIndex(({ id }) => id === beside);
              if (from >= 0 && to >= 0)
                found.options = moved(found.options, from, to);
            })
          }
        />
      )}
      <FieldPlacement
        field={{
          id: field.id,
          name: field.name,
          type: field.type,
          options: field.options,
          on_cards: !!field.on_cards,
          types: asks,
          tickets: 0,
          kept: 0,
        }}
        types={types}
        keptSample={null}
        onEdit={({ onCards, types }) =>
          change((found, next) => {
            if (onCards !== undefined) found.on_cards = onCards;
            if (!types) return;
            for (const type of next.types) {
              const others = (type.fields ?? []).filter(
                (name) => !same(name, found.name),
              );
              type.fields = types.includes(type.id)
                ? [...others, found.name]
                : others;
            }
          })
        }
      />
      <PanelEnd
        label="Delete field"
        onRemove={() => {
          change((found, next) => removeField(next, found));
          onClose();
        }}
      />
    </Panel>
  );
}

export function InstructionView({
  editing,
  instructionId,
  onClose,
}: PanelProps & { instructionId: string }) {
  const { draft, edit } = editing;
  const instruction = part(draft.instructions, instructionId);
  if (!instruction) return null;
  const change = (act: (instruction: DraftInstruction) => void) =>
    edit((next) => {
      const found = part(next.instructions, instructionId);
      if (found) act(found);
    });
  const readFor = instruction.read_for ?? EVERY_TICKET;
  const readers = [EVERY_TICKET, ...draft.types.map(({ name }) => name)];
  return (
    <Panel
      title={instruction.name}
      icon={
        <DesktopIcon
          name={instruction.name === "Agent guide" ? "BookOpen" : "FileText"}
        />
      }
      onClose={onClose}
    >
      <DraftText
        label="Name"
        required
        value={instruction.name}
        refuse={taken(draft.instructions, instruction.id, "instruction")}
        onSave={(name) => change((found) => (found.name = name))}
        note={
          readFor === EVERY_TICKET
            ? "Agents read it before they work on any ticket. It is saved as a Document."
            : `Agents read it before they work on ${readFor} tickets.`
        }
      />
      <div className="flow-panel-section">
        <DraftMarkdown
          key={instruction.id}
          label="What they read"
          value={instruction.body}
          onSave={(body) => change((found) => (found.body = body))}
        />
        <div className="tpl-props">
          <span id="tpl-read-for">Read for</span>
          <Select
            value={readers.find((one) => same(one, readFor)) ?? readFor}
            onValueChange={(value) =>
              change((found) => (found.read_for = value))
            }
          >
            <SelectTrigger variant="filled" aria-labelledby="tpl-read-for">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {readers.map((name) => (
                <SelectItem key={name} value={name}>
                  {name === EVERY_TICKET ? "Every ticket" : `Only ${name}`}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
      </div>
      <PanelEnd
        label="Remove from the template"
        onRemove={() => {
          edit((next) => {
            next.instructions = next.instructions.filter(
              ({ id }) => id !== instructionId,
            );
          });
          onClose();
        }}
      />
    </Panel>
  );
}

export function AgentView({
  editing,
  agentId,
  workflow,
  onStep,
  onClose,
}: PanelProps & {
  agentId: string;
  /** The Workflow of the type being looked at. */
  workflow: DraftWorkflow | undefined;
  onStep: (step: string) => void;
}) {
  const { draft, edit } = editing;
  const catalog = useHarnessCatalog();
  const agent = part(draft.agents, agentId);
  if (!agent) return null;
  const change = (act: (agent: DraftAgent, draft: Draft) => void) =>
    edit((next) => {
      const found = part(next.agents, agentId);
      if (found) act(found, next);
    });
  const apps = catalog.some(({ id }) => id === agent.runs_with)
    ? catalog
    : [...catalog, { id: agent.runs_with, name: agent.runs_with }];
  const steps = (workflow?.steps ?? []).filter(
    (step) => typeof step.who === "object" && same(step.who.agent, agent.name),
  );
  const face = editorAgents([agent])[0]!;
  return (
    <Panel
      title={agent.name}
      icon={<AgentFace agent={face} size={20} />}
      onClose={onClose}
      onRemove={() => {
        change((found, next) => removeAgent(next, found));
        onClose();
      }}
    >
      <div className="flow-panel-section">
        <div className="tpl-props">
          <span>Name</span>
          <DraftText
            bare
            label="Name"
            required
            value={agent.name}
            refuse={taken(draft.agents, agent.id, "Agent")}
            onSave={(name) =>
              change((found, next) => renameAgent(next, found, name))
            }
          />
          <span>Role</span>
          <DraftText
            bare
            label="Role"
            value={agent.role}
            onSave={(role) => change((found) => (found.role = role))}
          />
          <span id="tpl-runs-with">Runs with</span>
          <Select
            value={agent.runs_with}
            onValueChange={(app) => change((found) => (found.runs_with = app))}
          >
            <SelectTrigger variant="filled" aria-labelledby="tpl-runs-with">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {apps.map(({ id, name }) => (
                <SelectItem key={id} value={id}>
                  <HarnessMark harness={id} name={name} decorative />
                  {name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <p className="flow-panel-note">
          {agent.name} can only read at first. You allow more once you use the
          template.
        </p>
      </div>
      <div className="flow-panel-section">
        <span>Instructions</span>
        <DraftMarkdown
          key={agent.id}
          label="Instructions"
          value={agent.instructions}
          onSave={(instructions) =>
            change((found) => (found.instructions = instructions))
          }
        />
      </div>
      {workflow && steps.length > 0 && (
        <div className="flow-panel-section tpl-end">
          <span>Its steps in {workflow.name}</span>
          <ul className="wfl-from">
            {steps.map((step) => (
              <li key={step.id}>
                <button type="button" onClick={() => onStep(step.id)}>
                  <StatusIcon
                    status={step.kind}
                    color={step.color}
                    decorative
                  />
                  <span>{step.name}</span>
                  <DesktopIcon name="ChevronRight" size={14} />
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}
    </Panel>
  );
}

export function TagsView({ editing, onClose }: PanelProps) {
  const { draft, edit } = editing;
  /** A group named here holds no tag yet, so the file does not have it. */
  const [added, setAdded] = useState<string[]>([]);
  const [naming, setNaming] = useState(false);
  const groups = [
    ...new Set([
      ...draft.tags.flatMap((tag) => (tag.one_of ? [tag.one_of] : [])),
      ...added,
    ]),
  ];
  const renameGroup = (from: string, to: string) => {
    if (!to || to === from || groups.some((one) => same(one, to))) return;
    setAdded((now) => now.map((one) => (one === from ? to : one)));
    edit((next) => {
      for (const tag of next.tags) if (tag.one_of === from) tag.one_of = to;
    });
  };
  const list = (group: string | undefined) => (
    <Options
      key={group ?? ""}
      heading={
        group ? (
          <span className="tpl-group-name">
            <Input
              key={group}
              variant="inline"
              aria-label={`Name of the group ${group}`}
              defaultValue={group}
              onKeyDown={(event) => {
                if (event.key === "Enter") event.currentTarget.blur();
              }}
              onBlur={(event) => renameGroup(group, event.target.value.trim())}
            />
          </span>
        ) : groups.length ? (
          "Other tags"
        ) : (
          "Tags"
        )
      }
      note={group && "A ticket can have one of these."}
      addLabel="Add tag"
      shared={[]}
      field={{
        options: draft.tags
          .filter((tag) => tag.one_of === group)
          .map((tag) => ({
            id: tag.id,
            name: tag.name,
            color: tag.color ?? "neutral",
          })),
      }}
      onAdd={(name, color) => {
        if (draft.tags.some((tag) => same(tag.name, name)))
          return Promise.resolve("Another tag already has this name.");
        edit((next) => {
          next.tags.push({
            id: crypto.randomUUID(),
            name,
            color,
            ...(group && { one_of: group }),
          });
        });
        return Promise.resolve(null);
      }}
      onEdit={(id, { name, color }) => {
        if (
          name &&
          draft.tags.some((tag) => tag.id !== id && same(tag.name, name))
        )
          return Promise.resolve("Another tag already has this name.");
        edit((next) => {
          const tag = part(next.tags, id);
          if (!tag) return;
          if (color) tag.color = color;
          if (name) renameTag(next, tag, name);
        });
        return Promise.resolve(null);
      }}
      onRemove={(id) =>
        edit((next) => {
          next.tags = next.tags.filter((tag) => tag.id !== id);
        })
      }
    />
  );
  return (
    <Panel title="Tags" icon={<DesktopIcon name="Tag" />} onClose={onClose}>
      {groups.map((group) => list(group))}
      {list(undefined)}
      <div className="flow-panel-section">
        {naming ? (
          <DraftText
            bare
            label="Group name"
            placeholder="Name this group"
            focus
            value=""
            onSave={(name) => {
              if (!name) return;
              setAdded((now) => [...now, name]);
              setNaming(false);
            }}
          />
        ) : (
          <span className="tpl-add">
            <Button
              variant="ghost"
              size="compact"
              onClick={() => setNaming(true)}
            >
              <DesktopIcon name="Plus" data-icon="inline-start" />
              Add a group
            </Button>
          </span>
        )}
        <p className="flow-panel-note">
          Tags are for every ticket, whatever its type.
        </p>
      </div>
    </Panel>
  );
}

export function LookView({
  editing,
  typeId,
  onClose,
  onRemoved,
}: PanelProps & { typeId: string; onRemoved: () => void }) {
  const { draft, edit } = editing;
  const type = part(draft.types, typeId);
  if (!type) return null;
  const change = (act: (type: DraftType, draft: Draft) => void) =>
    edit((next) => {
      const found = part(next.types, typeId);
      if (found) act(found, next);
    });
  const color: TicketTagColor = type.color ?? "neutral";
  const icon = type.icon
    ? { kind: "builtin" as const, glyph: type.icon }
    : null;
  return (
    <Panel
      title={type.name}
      icon={<TagChoiceIcon color={color} icon={icon} size="small" />}
      onClose={onClose}
    >
      <DraftText
        label="Name"
        required
        value={type.name}
        refuse={taken(draft.types, type.id, "type")}
        onSave={(name) =>
          change((found, next) => renameType(next, found, name))
        }
      />
      <div className="wf-who-row">
        <span className="text-muted-foreground">Icon</span>
        <TagIconPicker
          tag={{ color, icon }}
          disabled={false}
          busy={false}
          onPick={(glyph) =>
            change((found) => {
              if (glyph) found.icon = glyph;
              else delete found.icon;
            })
          }
        />
      </div>
      <div className="flow-panel-section">
        <span>Color</span>
        <RadioGroup.Root
          aria-label="Color"
          value={color}
          onValueChange={(value) =>
            change((found) => (found.color = value as TicketTagColor))
          }
          className="tpl-swatches"
        >
          {ticketTagColors.map((one) => (
            <RadioGroup.Item
              key={one}
              value={one}
              aria-label={colorName(one)}
              title={colorName(one)}
              className="tpl-swatch"
            >
              <TagChoiceIcon color={one} size="swatch" />
            </RadioGroup.Item>
          ))}
        </RadioGroup.Root>
      </div>
      <DraftText
        label="Description"
        value={type.about ?? ""}
        onSave={(about) => change((found) => (found.about = about))}
      />
      <DraftText
        area
        label="Description starts with"
        value={type.starting_description ?? ""}
        onSave={(text) =>
          change((found) => (found.starting_description = text))
        }
      />
      <div className="flow-panel-section">
        <span id="tpl-default-agent">Default Agent</span>
        <Select
          value={type.agent ?? "-"}
          onValueChange={(name) =>
            change((found) => {
              if (name === "-") delete found.agent;
              else found.agent = name;
            })
          }
        >
          <SelectTrigger variant="filled" aria-labelledby="tpl-default-agent">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="-">No default Agent</SelectItem>
            {draft.agents.map(({ id, name }) => (
              <SelectItem key={id} value={name}>
                {name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>
      <PanelEnd
        label="Remove this type"
        onRemove={() => {
          change((found, next) => removeType(next, found));
          onRemoved();
        }}
      />
    </Panel>
  );
}
