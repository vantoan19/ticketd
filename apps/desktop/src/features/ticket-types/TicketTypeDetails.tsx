import { ProjectTypeWorkflowSection } from "./ProjectTypeWorkflowPicker";
import { StepStrip } from "@/features/workflow/WorkflowDirectory";
import { statusesRead, visibleSteps } from "@/features/workflow/steps";
import { useWorkflowCounts } from "@/lib/workspace-reads/workflow-setup";
import "@/features/workflow/workflow.css";
import type { Project } from "@/lib/api/client";
import type {
  ProjectTypeChoice,
  WorkflowFollow,
} from "@/lib/api/workflow-contract";
import {
  EVERYDAY_WORKFLOW_ID,
  type Workflow as WorkflowDefinition,
} from "@/lib/api/workflow-contract";
import { useEffect, useId, useRef, useState } from "react";
import { RadioGroup } from "radix-ui";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { Tooltip } from "@/components/ui/tooltip";
import { agentsRead } from "@/features/agents/reads";
import { LazyMarkdownEditor } from "@/features/markdown/LazyMarkdownEditor";
import { Ellipsis, Shapes, Tag, Trash2 } from "@/features/settings/icons";
import { SettingsDrillIn } from "@/features/settings/layout/SettingsDrillIn";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { TagIconPicker } from "@/features/settings/tags/TagIconPicker";
import { FIELD_ICONS } from "@/features/tickets/field-look";
import { projectFieldsRead } from "@/features/workflow/fields-read";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { ticketTagColors } from "@/lib/api/ticket-tag-groups";
import type { TicketType, TypeEntries } from "@/lib/api/ticket-types";
import { useRead } from "@/lib/workspace-reads";

import "./ticket-type-details.css";

type Save = (entries: TypeEntries) => Promise<void>;
const noDefault = "none";

function colorName(color: string) {
  return color.charAt(0).toUpperCase() + color.slice(1);
}

function useSaveAction<T>(save: (value: T) => Promise<void>) {
  const pending = useRef(false);
  const [saving, setSaving] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  async function commit(value: T) {
    if (pending.current) return false;
    pending.current = true;
    setSaving(true);
    setFailure(null);
    try {
      await save(value);
      return true;
    } catch (reason) {
      setFailure(describeFailure(reason, "save the ticket type"));
      return false;
    } finally {
      pending.current = false;
      setSaving(false);
    }
  }
  return { commit, saving, failure };
}

function TypeText({
  label,
  caption,
  value,
  kind = "short",
  required = false,
  onSave,
}: {
  label: string;
  caption?: string;
  value: string;
  kind?: "short" | "instructions" | "markdown";
  required?: boolean;
  onSave: (text: string) => Promise<void>;
}) {
  const id = useId();
  const [draft, setDraft] = useState<string | null>(null);
  const [pendingMarkdown, setPendingMarkdown] = useState(false);
  const { commit, saving, failure } = useSaveAction(onSave);
  const input = draft ?? value;
  const text = kind === "short" ? input.trim() : input;
  const changed = text !== value;
  const valid = !required || !!text;
  // Back and Escape take the box away before it loses focus, so what was
  // typed and not yet saved is saved as it goes.
  const unsaved = useRef<string | null>(null);
  const saveLeft = useRef(onSave);
  useEffect(() => {
    saveLeft.current = onSave;
  });
  useEffect(
    () => () => {
      if (unsaved.current !== null)
        void saveLeft.current(unsaved.current).catch(() => {});
    },
    [],
  );
  const type = (next: string) => {
    const typed = kind === "short" ? next.trim() : next;
    unsaved.current = typed !== value && (!required || typed) ? typed : null;
    setDraft(next);
  };
  const save = async () => {
    if (!valid) return;
    unsaved.current = null;
    if (!changed || (await commit(text))) {
      setDraft((current) => (current === draft ? null : current));
    } else unsaved.current = text;
  };
  const textField = {
    id,
    value: input,
    required,
    "aria-invalid": !valid || undefined,
    onChange: (
      event: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>,
    ) => type(event.target.value),
    onBlur: () => {
      if (changed) void save();
    },
  };

  return (
    <SettingsRow
      variant="stacked"
      title={kind === "markdown" ? label : <label htmlFor={id}>{label}</label>}
      description={caption}
    >
      {kind === "markdown" ? (
        <div className="rounded-(--radius) bg-muted p-2">
          <LazyMarkdownEditor
            label={label}
            value={input}
            onChange={type}
            onPendingChange={setPendingMarkdown}
            chrome="compact"
            attachmentCaptureUnavailable="Add attachments after creating the ticket."
            placeholder="Write a starting description…"
            contentClassName="min-h-32"
          />
        </div>
      ) : kind === "instructions" ? (
        <Textarea {...textField} rows={4} />
      ) : (
        <Input
          {...textField}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              void save();
            }
          }}
        />
      )}
      {(failure || (kind === "markdown" && (changed || pendingMarkdown))) && (
        <div className="mt-2 flex justify-end">
          <Button
            size="sm"
            busy={saving}
            disabled={!valid || pendingMarkdown}
            onClick={() => void save()}
          >
            Save changes
          </Button>
        </div>
      )}
      {failure && <FailureAlert failure={failure} size="compact" />}
    </SettingsRow>
  );
}

export function TicketTypeDetails({
  type,
  onBack,
  onDelete,
  onTurnBack,
  moreButton,
  onSave,
  onSaveFields,
  onOpenWorkflow,
  workflows,
  onFollow,
  projects = [],
  follows = [],
  onFollowInProject,
}: {
  type: TicketType;
  onBack: () => void;
  onDelete: () => void;
  onTurnBack?: () => void;
  moreButton?: React.RefObject<HTMLButtonElement | null>;
  onSave: Save;
  onSaveFields: (ids: string[]) => Promise<void>;
  onOpenWorkflow?: (id: string) => void;
  workflows: readonly WorkflowDefinition[];
  onFollow: (workflow: string | null, name: string) => void;
  projects?: readonly Project[];
  follows?: readonly WorkflowFollow[];
  onFollowInProject?: (
    project: string,
    choice: ProjectTypeChoice | null,
    label: string,
  ) => void;
}) {
  const workflowId = type.workflow_id ?? EVERYDAY_WORKFLOW_ID;
  const workflow = workflows.find(({ id }) => id === workflowId);
  const choices = workflows.filter(
    ({ steps, id, project_id }) =>
      project_id === null &&
      (id === EVERYDAY_WORKFLOW_ID ||
        (steps.some(({ start }) => start) &&
          steps.some(({ kind }) => kind === "Done"))),
  );
  const agents = useRead(agentsRead, null);
  const statuses = useRead(statusesRead, null).value;
  const counts = useWorkflowCounts(null).value;
  const steps =
    workflow && workflowId !== EVERYDAY_WORKFLOW_ID
      ? workflow.steps.map((step) => ({
          ...step,
          tickets: counts?.steps[step.id] ?? 0,
        }))
      : statuses
        ? visibleSteps(statuses)
        : [];
  const look = useSaveAction(onSave);
  const fields = useRead(projectFieldsRead, null);
  const placements = useSaveAction(onSaveFields);
  const selectedFields =
    fields.value
      ?.filter((field) => field.types.includes(type.id))
      .map(({ id }) => id) ?? [];

  const defaultAgent = useSaveAction(onSave);
  const icon = type.icon
    ? { kind: "builtin" as const, glyph: type.icon }
    : null;
  const missingAgent =
    type.agent_id &&
    agents.value &&
    !agents.value.some(({ id }) => id === type.agent_id);

  return (
    <SettingsDrillIn
      parent="ticket-types"
      icon={Shapes}
      label={type.name}
      lede={type.about}
      iconContent={
        <TagChoiceIcon
          color={type.color}
          icon={icon}
          size="tile"
          glyphSize={20}
        />
      }
      scrollTitleIntoView
      onBack={onBack}
      endSlot={
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <IconButton
              ref={moreButton}
              label={`More for ${type.name}`}
              size="sm"
            >
              <Ellipsis />
            </IconButton>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            {!!type.took_tags?.length && onTurnBack && (
              <DropdownMenuItem onSelect={onTurnBack}>
                <Tag />
                Turn back into a tag…
              </DropdownMenuItem>
            )}
            <DropdownMenuItem variant="destructive" onSelect={onDelete}>
              <Trash2 />
              Delete type…
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      }
    >
      <ProjectTypeWorkflowSection
        projects={projects}
        follows={follows}
        workflows={workflows}
        workspaceWorkflow={workflow?.name ?? "Everyday"}
        onChange={onFollowInProject}
        onOpenWorkflow={onOpenWorkflow}
      >
        <SettingsRow
          title={workflow?.name ?? "Everyday"}
          description={
            <>
              {workflow?.about}
              <span className="ticket-type-steps">
                <StepStrip
                  name={workflow?.name ?? "Everyday"}
                  steps={steps}
                  counted
                />
              </span>
            </>
          }
          trailing={
            <>
              {onOpenWorkflow && (
                <Button
                  variant="ghost"
                  size="sm"
                  aria-label="Open Workflow"
                  onClick={() => onOpenWorkflow(workflowId)}
                >
                  Open
                </Button>
              )}
              {choices.length > 1 && (
                <Select
                  value={workflowId}
                  onValueChange={(id) => {
                    if (id === workflowId) return;
                    const selected = choices.find((choice) => choice.id === id);
                    if (selected)
                      onFollow(
                        id === EVERYDAY_WORKFLOW_ID ? null : id,
                        selected.name,
                      );
                  }}
                >
                  <SelectTrigger size="compact" aria-label="Follow workflow">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {choices.map(({ id, name }) => (
                      <SelectItem key={id} value={id}>
                        {name}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              )}
            </>
          }
        />
      </ProjectTypeWorkflowSection>

      <SettingsSection title={`New ${type.name} tickets`}>
        <SettingsList>
          <TypeText
            label="Description starts with"
            caption={`Fills in when you choose ${type.name} in New ticket. You can still write anything.`}
            kind="markdown"
            value={type.description}
            onSave={(description) => onSave({ description })}
          />
        </SettingsList>
      </SettingsSection>

      <SettingsSection title="Fields it asks for">
        {fields.failure && (
          <FailureAlert
            failure={fields.failure}
            onRetry={() => void fields.retry()}
            size="compact"
          />
        )}
        {placements.failure && (
          <FailureAlert failure={placements.failure} size="compact" />
        )}
        {fields.value &&
          (fields.value.length ? (
            <SettingsList>
              {fields.value.map((field) => (
                <SettingsRow
                  key={field.id}
                  tight
                  title={field.name}
                  leading={<DesktopIcon name={FIELD_ICONS[field.type]} />}
                  trailing={
                    <Switch
                      size="compact"
                      aria-label={`${type.name} has ${field.name}`}
                      checked={selectedFields.includes(field.id)}
                      disabled={placements.saving}
                      onCheckedChange={(checked) => {
                        const next = checked
                          ? [...selectedFields, field.id]
                          : selectedFields.filter((id) => id !== field.id);
                        void placements.commit(next);
                      }}
                    />
                  }
                />
              ))}
            </SettingsList>
          ) : (
            <p className="text-sm text-muted-foreground">
              There are no Workspace fields to choose.
            </p>
          ))}
      </SettingsSection>

      <SettingsSection title="Agents">
        <SettingsList>
          <SettingsRow
            title="Default Agent"
            description={`Assign an Agent to new ${type.name} tickets.`}
            trailing={
              <Select
                value={type.agent_id ?? noDefault}
                disabled={!agents.value || defaultAgent.saving}
                onValueChange={(id) =>
                  void defaultAgent.commit({
                    agent_id: id === noDefault ? null : id,
                  })
                }
              >
                <SelectTrigger aria-label="Default Agent" size="sm">
                  <SelectValue placeholder="No default Agent" />
                </SelectTrigger>
                <SelectContent align="end">
                  <SelectItem value={noDefault}>No default Agent</SelectItem>
                  {missingAgent && type.agent_id && (
                    <SelectItem value={type.agent_id} disabled>
                      Agent unavailable
                    </SelectItem>
                  )}
                  {agents.value?.map((agent) => (
                    <SelectItem value={agent.id} key={agent.id}>
                      {agent.name}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            }
          />
          {agents.failure && (
            <FailureAlert
              failure={agents.failure}
              onRetry={() => void agents.retry()}
              size="compact"
            />
          )}
          {defaultAgent.failure && (
            <FailureAlert failure={defaultAgent.failure} size="compact" />
          )}
          <TypeText
            label="How to work on it, and what to show you"
            caption={`Every Agent reads this before it works on ${type.name} tickets or checks them.`}
            kind="instructions"
            value={type.instructions}
            onSave={(instructions) => onSave({ instructions })}
          />
        </SettingsList>
      </SettingsSection>

      <SettingsSection title="Name and icon">
        <SettingsList>
          <TypeText
            label="Name"
            required
            value={type.name}
            onSave={(name) => onSave({ name })}
          />
          <SettingsRow
            title="Icon"
            trailing={
              <TagIconPicker
                tag={{ color: type.color, icon }}
                disabled={false}
                busy={look.saving}
                onPick={(glyph) => void look.commit({ icon: glyph ?? "" })}
              />
            }
          />
          <SettingsRow
            title="Color"
            description={colorName(type.color)}
            trailing={
              <RadioGroup.Root
                aria-label="Color"
                aria-disabled={look.saving || undefined}
                value={type.color}
                onValueChange={(value) => {
                  const color = ticketTagColors.find(
                    (option) => option === value,
                  );
                  if (color) void look.commit({ color });
                }}
                className="flex flex-wrap gap-1"
              >
                {ticketTagColors.map((color) => {
                  const label = colorName(color);
                  return (
                    <RadioGroup.Item
                      key={color}
                      value={color}
                      aria-label={label}
                      className="ticket-type-swatch size-7 shrink-0 rounded-full focus-visible:outline-2 focus-visible:outline-ring"
                    >
                      <Tooltip content={label}>
                        <span className="grid size-full place-items-center">
                          <TagChoiceIcon color={color} size="swatch" />
                        </span>
                      </Tooltip>
                    </RadioGroup.Item>
                  );
                })}
              </RadioGroup.Root>
            }
          />
          {look.failure && (
            <FailureAlert failure={look.failure} size="compact" />
          )}
          <TypeText
            label="Description"
            value={type.about}
            onSave={(about) => onSave({ about })}
          />
        </SettingsList>
      </SettingsSection>
    </SettingsDrillIn>
  );
}
