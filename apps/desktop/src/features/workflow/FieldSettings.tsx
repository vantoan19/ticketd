/** The panel of one field: its name, options, cards, ticket types, Projects and deletion. */
import {
  useEffect,
  useId,
  useRef,
  useState,
  type RefObject,
  type ReactNode,
} from "react";
import { RadioGroup } from "radix-ui";
import { Button } from "@/components/ui/button";
import { ConfirmPopover } from "@/components/ui/confirm-popover";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Switch } from "@/components/ui/switch";
import { ProjectIcon } from "@/features/projects/ProjectIcon";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import type { Project } from "@/lib/api/client";
import type {
  FieldEdit,
  FieldRemoval,
  OptionEdit,
  ProjectFieldDetail,
} from "@/lib/api/project-fields";
import {
  ticketTagColors,
  type TicketTagColor,
} from "@/lib/api/ticket-tag-groups";
import { plural } from "@/lib/format";
import { isChoice, placementNames, type PlacementType } from "./field-types";
import { TypeNames } from "./FieldLooks";
import { chooseOnClick } from "./choose-on-click";

/** A save that the core refused answers with its words. */
export type Saved = Promise<string | null>;

export function FieldSettings({
  field,
  project,
  projects,
  types,
  keptSample,
  isNew,
  confirmation,
  deleting,
  onDismissConfirmation,
  onRequestDelete,
  onPromote,
  onEdit,
  onDelete,
  onAddOption,
  onEditOption,
  onRemoveOption,
  onMoveOption,
  onUse,
}: {
  field: ProjectFieldDetail;
  project: Project | undefined;
  projects: readonly Project[];
  types: readonly PlacementType[];
  /** The sample ticket's reference, when it is one that keeps a value. */
  keptSample: string | null;
  isNew: boolean;
  confirmation: FieldRemoval | undefined;
  deleting: boolean;
  onDismissConfirmation: () => void;
  onRequestDelete: () => void;
  onPromote: () => Saved;
  onEdit: (edit: FieldEdit) => Saved;
  onDelete: () => void;
  onAddOption: (name: string, color: TicketTagColor) => Saved;
  onEditOption: (option: string, edit: OptionEdit) => Saved;
  onRemoveOption: (option: string) => void;
  onMoveOption?:
    | ((option: string, beside: string, direction: "before" | "after") => void)
    | undefined;
  /** Whether another Project uses this field too. */
  onUse: (other: Project, used: boolean) => void;
}) {
  const name = useRef<HTMLInputElement>(null);
  const trash = useRef<HTMLButtonElement>(null);
  const uses = (other: Project) =>
    other.id === project?.id ||
    !!other.fields?.some(({ id }) => id === field.id);
  const users = projects.filter(uses);
  const others = project ? users.filter(({ id }) => id !== project.id) : [];
  // After the panel itself has taken focus.
  useEffect(() => {
    if (!isNew) return;
    const id = setTimeout(() => {
      name.current?.focus();
      name.current?.select();
    });
    return () => clearTimeout(id);
  }, [isNew]);
  const tickets = confirmation?.tickets ?? field.tickets;
  const usage = `${plural(tickets, "ticket")} ${tickets === 1 ? "has" : "have"}`;

  return (
    <>
      <label className="flow-panel-section">
        <span>Name</span>
        <NameBox
          ref={name}
          value={field.name}
          onSave={(next) => onEdit({ name: next })}
        />
      </label>
      {isChoice(field.type) && (
        <Options
          field={field}
          shared={others.map((other) => other.name)}
          onAdd={onAddOption}
          onEdit={onEditOption}
          onRemove={onRemoveOption}
          onMove={onMoveOption}
        />
      )}
      <FieldPlacement
        field={field}
        types={types}
        keptSample={keptSample}
        onEdit={onEdit}
      />
      {project && isChoice(field.type) && (
        <div className="flow-panel-section wf-switch">
          <span>Used in</span>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button variant="ghost" size="sm" data-wf-used="">
                {users.length === 1
                  ? project.name
                  : plural(users.length, "Project")}
                <DesktopIcon name="ChevronDown" size={12} />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" aria-label="Used in">
              {projects
                .filter((other) => !other.archived || uses(other))
                .map((other) => (
                  <DropdownMenuCheckboxItem
                    key={other.id}
                    checked={uses(other)}
                    disabled={other.id === project.id || !!other.archived}
                    onSelect={(event) => event.preventDefault()}
                    onCheckedChange={(checked) => onUse(other, !!checked)}
                  >
                    <ProjectIcon
                      project={{ id: other.id, title: other.name }}
                      size={16}
                    />
                    {other.name}
                  </DropdownMenuCheckboxItem>
                ))}
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      )}
      {project && (
        <PromoteField
          key={field.id}
          field={field.name}
          project={project.name}
          onPromote={onPromote}
        />
      )}
      <div className="flow-panel-section wf-panel-end">
        <ConfirmPopover
          key={
            confirmation
              ? `${confirmation.name}:${confirmation.tickets}`
              : field.id
          }
          open={confirmation !== undefined}
          busy={deleting}
          onOpenChange={(open) => {
            if (!open) onDismissConfirmation();
          }}
          returnFocus={trash}
          title={`Delete ${confirmation?.name ?? field.name}?`}
          description={
            !project && field.type === "agent"
              ? `${usage} an assigned Agent across the Workspace, including Trash. Assignments stay. Undo restores the field.`
              : `${usage} a value. Undo brings the field and its values back.`
          }
          icon={<DesktopIcon name="Trash2" size={14} />}
          confirmLabel="Delete field"
          confirmVariant="destructive"
          onConfirm={onDelete}
          anchor={
            <Button
              ref={trash}
              variant="ghost"
              size="sm"
              onClick={onRequestDelete}
            >
              <DesktopIcon name="Trash2" data-icon="inline-start" />
              Delete field{(!project || field.tickets > 0) && "…"}
            </Button>
          }
        />
      </div>
    </>
  );
}

function PromoteField({
  field,
  project,
  onPromote,
}: {
  field: string;
  project: string;
  onPromote: () => Saved;
}) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  async function promote() {
    if (busy) return;
    setBusy(true);
    const failure = await onPromote();
    setBusy(false);
    setError(failure);
    if (!failure) setOpen(false);
  }
  return (
    <div className="flow-panel-section">
      <Button
        variant="outline"
        size="sm"
        onClick={() => {
          setError(null);
          setOpen(true);
        }}
      >
        Make Workspace field…
      </Button>
      <small>Every ticket can use this field. Existing values stay.</small>
      {open && (
        <DialogShell
          open
          onOpenChange={setOpen}
          size="sm"
          title={`Make ${field} a Workspace field?`}
          initialFocus="cancel"
          primaryLabel="Make Workspace field"
          blockedReason={null}
          busy={busy}
          error={error}
          onSubmit={() => void promote()}
        >
          <p>
            Tickets without a Project can use this field too. The Workspace
            takes {project}’s settings. Other Projects keep their settings and
            all existing values stay.
          </p>
          <p>This change can’t be undone.</p>
        </DialogShell>
      )}
    </div>
  );
}

export function FieldPlacement({
  field,
  types,
  keptSample,
  onEdit,
}: {
  field: ProjectFieldDetail;
  types: readonly PlacementType[];
  keptSample: string | null;
  onEdit: (edit: Pick<FieldEdit, "onCards" | "types">) => void;
}) {
  const keptCount = Math.max(field.kept, keptSample ? 1 : 0);
  const rest = keptCount - (keptSample ? 1 : 0);
  const who = [keptSample, rest > 0 && plural(rest, "other ticket")]
    .filter(Boolean)
    .join(" and ");
  const only = field.types;
  return (
    <>
      <label className="flow-panel-section wf-switch">
        <span>Show on cards</span>
        <Switch
          size="compact"
          checked={field.on_cards}
          aria-label="Show on cards"
          onCheckedChange={(onCards) => void onEdit({ onCards })}
        />
      </label>
      {types.length > 0 && (
        <div className="flow-panel-section wf-switch">
          <span>Shows on</span>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button
                variant="ghost"
                size="sm"
                data-wf-used=""
                aria-label={`Shows on: ${placementNames(only, types).join(", ") || "All tickets"}`}
              >
                {only.length ? (
                  <TypeNames values={only} types={types} />
                ) : (
                  "All tickets"
                )}
                <DesktopIcon name="ChevronDown" size={12} />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" aria-label="Shows on">
              <DropdownMenuCheckboxItem
                checked={!only.length}
                onCheckedChange={() => void onEdit({ types: [] })}
              >
                <DesktopIcon name="ListTodo" size={14} />
                All tickets
              </DropdownMenuCheckboxItem>
              <DropdownMenuSeparator />
              <DropdownMenuLabel>Only on</DropdownMenuLabel>
              {types.map((type) => (
                <DropdownMenuCheckboxItem
                  key={type.value}
                  checked={only.includes(type.value)}
                  onCheckedChange={(checked) =>
                    void onEdit({
                      types: checked
                        ? [...only, type.value]
                        : only.filter((other) => other !== type.value),
                    })
                  }
                >
                  <TagChoiceIcon
                    color={type.color ?? "neutral"}
                    icon={type.icon ?? null}
                    size="small"
                  />
                  <span className="truncate">{type.name}</span>
                </DropdownMenuCheckboxItem>
              ))}
            </DropdownMenuContent>
          </DropdownMenu>
          {who && (
            <small>{`${who} ${keptCount === 1 ? "has a value and keeps it." : "have a value and keep it."}`}</small>
          )}
        </div>
      )}
    </>
  );
}

/**
 * A name saved on Enter or on leaving. An outside change leaves what is being typed
 * alone, an empty box brings the old name back, and a refusal is said under it.
 */
function NameBox({
  ref,
  label,
  value,
  placeholder,
  onSave,
  onEnter,
  onEmpty,
}: {
  ref?: RefObject<HTMLInputElement | null>;
  /** Names an option's box, which has no visible label. */
  label?: string;
  value: string;
  placeholder?: string;
  onSave: (name: string) => Saved;
  onEnter?: () => void;
  onEmpty?: () => void;
}) {
  const id = useId();
  const [typed, setTyped] = useState<string | null>(null);
  const [refused, setRefused] = useState<string | null>(null);
  const saving = useRef<string | null>(null);
  async function commit() {
    const name = typed?.trim();
    if (name === undefined || saving.current === name) return;
    if (!name || name === value) {
      setTyped(null);
      setRefused(null);
      if (!name) onEmpty?.();
      return;
    }
    saving.current = name;
    const why = await onSave(name);
    saving.current = null;
    setRefused(why);
    if (!why) setTyped((now) => (now?.trim() === name ? null : now));
  }
  const input = (
    <Input
      ref={ref}
      {...(label && { variant: "inline" as const, "aria-label": label })}
      placeholder={placeholder}
      maxLength={80}
      value={typed ?? value}
      aria-invalid={refused ? true : undefined}
      aria-describedby={refused ? `${id}-why` : undefined}
      onChange={(event) => {
        setTyped(event.currentTarget.value);
        setRefused(null);
      }}
      onBlur={() => void commit()}
      onKeyDown={(event) => {
        if (event.key === "Enter" && !event.nativeEvent.isComposing) {
          event.preventDefault();
          void commit();
          onEnter?.();
        }
        if (
          event.key === "Escape" &&
          !event.nativeEvent.isComposing &&
          typed !== null
        ) {
          event.stopPropagation();
          setTyped(null);
          setRefused(null);
          onEmpty?.();
        }
      }}
    />
  );
  return (
    <>
      {input}
      {refused && (
        <span id={`${id}-why`} className="wf-refused" role="alert">
          {refused}
        </span>
      )}
    </>
  );
}

export function Options({
  field,
  shared,
  onAdd,
  onEdit,
  onRemove,
  onMove,
  heading = "Options",
  addLabel = "Add option",
  note,
}: {
  /** A line under the heading, about the whole list. */
  note?: ReactNode;
  /** What the list is called, where it lists something else than options. */
  heading?: ReactNode;
  addLabel?: string;
  field: Pick<ProjectFieldDetail, "options">;
  /** The names of the other Projects that use these options. */
  shared: string[];
  onAdd: (name: string, color: TicketTagColor) => Saved;
  onEdit: (option: string, edit: OptionEdit) => Saved;
  onRemove: (option: string) => void;
  onMove?:
    | ((option: string, beside: string, direction: "before" | "after") => void)
    | undefined;
}) {
  /** An option that has no name yet; it is not saved. */
  const [draft, setDraft] = useState<{
    key: number;
    color: TicketTagColor;
  } | null>(null);
  const made = useRef(0);
  const next = () =>
    ticketTagColors[(field.options.length + 1) % ticketTagColors.length]!;
  const last = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (draft) last.current?.focus();
  }, [draft]);
  const open = () => setDraft({ key: (made.current += 1), color: next() });
  return (
    <div className="flow-panel-section">
      <span>{heading}</span>
      {note && <p className="flow-panel-note">{note}</p>}
      {shared.length > 0 && (
        <p className="flow-panel-note">
          Shared with {new Intl.ListFormat("en").format(shared)}. Changes to its
          options apply there too.
        </p>
      )}
      <div className="wf-options">
        {field.options.map((option, index) => (
          <div key={option.id} className="wf-option">
            <Swatch
              color={option.color}
              name={option.name}
              onColor={(color) => void onEdit(option.id, { color })}
            />
            <NameBox
              label={`Option ${index + 1}`}
              value={option.name}
              onSave={(name) => onEdit(option.id, { name })}
              onEnter={open}
            />
            {onMove ? (
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <IconButton
                    label={`Actions for ${option.name}`}
                    size="icon-compact"
                  >
                    <DesktopIcon name="Ellipsis" size={14} />
                  </IconButton>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuItem
                    disabled={index === 0}
                    onSelect={() =>
                      onMove(option.id, field.options[index - 1]!.id, "before")
                    }
                  >
                    Move up
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    disabled={index === field.options.length - 1}
                    onSelect={() =>
                      onMove(option.id, field.options[index + 1]!.id, "after")
                    }
                  >
                    Move down
                  </DropdownMenuItem>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem onSelect={() => onRemove(option.id)}>
                    Delete option
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            ) : (
              <IconButton
                label={`Remove ${option.name}`}
                size="icon-compact"
                onClick={() => onRemove(option.id)}
              >
                <DesktopIcon name="X" size={14} />
              </IconButton>
            )}
          </div>
        ))}
        {draft && (
          <div key={`new-${draft.key}`} className="wf-option">
            <Swatch
              color={draft.color}
              name=""
              onColor={(color) => setDraft({ ...draft, color })}
            />
            <NameBox
              ref={last}
              label={`Option ${field.options.length + 1}`}
              placeholder="Name this option"
              value=""
              onSave={async (name) => {
                const why = await onAdd(name, draft.color);
                if (!why)
                  setDraft((now) => (now?.key === draft.key ? null : now));
                return why;
              }}
              onEmpty={() => setDraft(null)}
            />
            <IconButton
              label="Remove option"
              size="icon-compact"
              onClick={() => setDraft(null)}
            >
              <DesktopIcon name="X" size={14} />
            </IconButton>
          </div>
        )}
        <button type="button" className="wf-option-add" onClick={open}>
          <DesktopIcon name="Plus" size={14} />
          {addLabel}
        </button>
      </div>
    </div>
  );
}

function Swatch({
  color,
  name,
  onColor,
}: {
  color: TicketTagColor;
  name: string;
  onColor: (color: TicketTagColor) => void;
}) {
  const [open, setOpen] = useState(false);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <button
          type="button"
          className="wf-option-color"
          aria-label={`Color of ${name || "option"}`}
        >
          <TagChoiceIcon color={color} size="swatch" />
        </button>
      </PopoverTrigger>
      <PopoverContent align="start" variant="list" aria-label="Color">
        <RadioGroup.Root
          aria-label="Color"
          value={color}
          onValueChange={(next) => {
            onColor(next as TicketTagColor);
            setOpen(false);
          }}
          className="wf-swatches"
        >
          {ticketTagColors.map((item) => (
            <RadioGroup.Item
              key={item}
              value={item}
              onFocus={chooseOnClick}
              aria-label={item}
              title={item[0]!.toUpperCase() + item.slice(1)}
              className="wf-swatch"
            >
              <TagChoiceIcon color={item} size="swatch" />
            </RadioGroup.Item>
          ))}
        </RadioGroup.Root>
      </PopoverContent>
    </Popover>
  );
}
