import { AgentConnectors } from "./AgentConnectors";
import { useHarnessCatalogState } from "@/features/chats/harness-catalog";
import {
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { Check, Trash2 } from "@/lib/icons";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Alert,
  AlertActions,
  AlertDescription,
  AlertTitle,
} from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { ChoiceTile, ChoiceTiles } from "@/components/ui/choice-tiles";
import { DialogShell } from "@/components/ui/dialog-shell";
import {
  FailureAlert,
  FailureCaption,
  FailureState,
} from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import { SheetFooter } from "@/components/ui/sheet";
import { StatusDot } from "@/components/ui/status-dot";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { Tooltip } from "@/components/ui/tooltip";
import { WaitingGate } from "@/components/ui/waiting";
import { useWaitingDelay } from "@/lib/waiting";
import {
  automationAgentSettingsSchema,
  type AutomationAgent,
  type AutomationAgentSettings,
} from "@/features/automations/client";
import {
  harnessStanding,
  useHarnessStatus,
} from "@/features/automations/use-harnesses";
import { useWholeNumber } from "@/features/automations/whole-number";
import {
  SettingsList,
  SettingsListFooter,
} from "@/features/settings/layout/SettingsList";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import "@/features/settings/layout/settings-layout.css";

type Tools = AutomationAgentSettings["tools"];

/**
 * One line of the agent editor: what it is, a note that gives way first, and
 * its control. `children` go underneath, across the row.
 */
function ToolRow({
  title,
  description,
  control,
  children,
}: {
  title: string;
  description: string;
  control?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className="auto-agent-tool">
      <span className="auto-agent-tool-title">{title}</span>
      <span className="auto-agent-tool-desc">{description}</span>
      <span className="auto-agent-tool-control">{control}</span>
      {children && <div className="auto-agent-tool-more">{children}</div>}
    </div>
  );
}

const TOOLS: {
  key: Exclude<keyof Tools, "allowed_commands" | "any_command">;
  title: string;
  description: string;
}[] = [
  {
    key: "read_files",
    title: "Read files",
    description: "Only in the step’s folder",
  },
  {
    key: "edit_files",
    title: "Edit files",
    // Claude Code changes only a file it has read, so this lets it read too.
    description: "Only in the step’s folder; it can also read files there",
  },
  {
    key: "run_commands",
    title: "Run commands",
    description:
      "Any command, or only the ones you list; commands are not kept to the step’s folder",
  },
  {
    key: "use_web",
    title: "Use the web",
    description: "Search and fetch pages",
  },
];

/** The largest limits the core accepts (`automation_agents.rs`), offered as each field's range. */
const MOST_TURNS = 500;
const MOST_MINUTES = 240;

/**
 * A limit row: a whole number from 1 to `most`, saved when it is finished and
 * said under the field while what is typed is not one.
 */
function LimitRow({
  title,
  description,
  most,
  value,
  disabled,
  onSave,
}: {
  title: string;
  description: string;
  most: number;
  value: number;
  disabled?: boolean;
  onSave: (value: number) => void;
}) {
  const noteId = useId();
  const field = useWholeNumber({ value, most, onCommit: onSave });
  const invalid = !disabled && field.invalid;
  return (
    <ToolRow
      title={title}
      description={description}
      control={
        <Input
          {...field.inputProps}
          className="h-8 w-18"
          aria-label={title}
          aria-invalid={invalid || undefined}
          aria-describedby={invalid ? noteId : undefined}
          disabled={disabled}
        />
      }
    >
      {invalid && (
        <p
          id={noteId}
          role="alert"
          className="auto-agent-hint auto-agent-hint-error"
        >
          A whole number from 1 to {most}. Until then, {value} is kept.
        </p>
      )}
    </ToolRow>
  );
}

/** What is edited and sent back on a save: the agent without its id. */
const settingsOf = (agent: AutomationAgentSettings): AutomationAgentSettings =>
  automationAgentSettingsSchema.parse(agent);

/**
 * One Automation agent, saved as it is edited in a pane or on Save in a sheet.
 * Mount it with the agent's id as `key`. It keeps the settings being edited and
 * takes an agent changed elsewhere (Workspace sync, another window) unless that
 * would lose a change of its own that was not saved; then it asks.
 */
export function AgentForm({
  agent,
  expanded,
  single,
  presentation = "pane",
  isNew = false,
  onExpand,
  onReturn,
  onClose,
  onSave,
  onDelete,
}: {
  agent: AutomationAgentSettings & { id?: string; used_by?: readonly string[] };
  expanded: boolean;
  single: boolean;
  /** `sheet` buffers edits behind an explicit F2 hairline footer (`[Cancel] [Save]`). */
  presentation?: "pane" | "sheet";
  /** A sheet for a new agent has no Delete action and keeps its draft fixed during creation. */
  isNew?: boolean;
  /** Omitted where the form has no list to expand from. */
  onExpand?: () => void;
  onReturn: () => void;
  onClose: () => void;
  /** Saves the settings and resolves to the agent as it is then stored. */
  onSave: (settings: AutomationAgentSettings) => Promise<AutomationAgent>;
  onDelete: () => void;
}) {
  const isSheet = presentation === "sheet";
  const fieldId = useId();
  const [draft, setDraft] = useState(() => settingsOf(agent));
  const draftRef = useRef(draft);
  useLayoutEffect(() => {
    draftRef.current = draft;
  }, [draft]);
  /** The command list as typed: one per line, blank lines and all. */
  const [commands, setCommands] = useState(
    agent.tools.allowed_commands.join("\n"),
  );
  /**
   * The settings as last received. The page passes the agent as the core last
   * said it is stored: read after a change, or the answer to a save.
   */
  const arrived = JSON.stringify(settingsOf(agent));
  /** What the draft was taken from or this form's last save that worked stored. */
  const [stored, setStored] = useState(arrived);
  /**
   * That, and every save of this form that worked since the draft was taken:
   * the page may pass on any of them, older ones too, and a change made
   * elsewhere is none of them.
   */
  const [own, setOwn] = useState([arrived]);
  const [seen, setSeen] = useState(arrived);
  /** Saves sent and not yet answered. */
  const [saving, setSaving] = useState(0);
  const creating = isNew && saving > 0;
  const sends = useRef(0);
  /** The last save failed: the draft holds a change that is not stored. */
  const [unsaved, setUnsaved] = useState(false);
  const [saveFailure, setSaveFailure] = useState<FailureDescription | null>(
    null,
  );
  const dirty = isSheet && JSON.stringify(draft) !== stored;
  const take = (settings: AutomationAgentSettings) => {
    setStored(JSON.stringify(settings));
    setOwn([JSON.stringify(settings)]);
    setDraft(settings);
    setCommands(settings.tools.allowed_commands.join("\n"));
    setUnsaved(false);
    setSaveFailure(null);
  };
  if (arrived !== seen) {
    setSeen(arrived);
    // With nothing of its own unsaved, the form takes it silently. While a
    // save is on its way, its answer says what is stored.
    if (saving === 0 && !unsaved && !dirty && arrived !== stored)
      take(settingsOf(agent));
  }
  // An unresolved incoming version stays visible in the sheet even if the
  // draft returns to its original values. A save could still overwrite it.
  const elsewhere =
    saving === 0 && (isSheet || unsaved) && !own.includes(arrived);
  const statusOf = useHarnessStatus();
  const catalogState = useHarnessCatalogState();
  const waitingCatalog = useWaitingDelay(
    catalogState.status === "idle" || catalogState.status === "loading",
  );
  const catalog = catalogState.entries;
  const [deleting, setDeleting] = useState(false);
  /** Returns focus to Delete when the confirmation closes. */
  const actions = useRef<HTMLButtonElement>(null);

  const save = (next: AutomationAgentSettings, closeAfter = false) => {
    if (isNew && !next.name.trim()) return;
    const sent = ++sends.current;
    setSaving((count) => count + 1);
    setSaveFailure(null);
    onSave(next).then(
      (saved) => {
        setSaving((count) => count - 1);
        const json = JSON.stringify(settingsOf(saved));
        setStored(json);
        // ponytail: kept only as far back as an answer can lag; drop the cap if a slower path appears.
        setOwn((current) => [...current.slice(-49), json]);
        // Only the latest save says whether the draft is stored.
        if (sent === sends.current) {
          setUnsaved(false);
          if (closeAfter && next === draftRef.current) onClose();
        }
      },
      (error: unknown) => {
        setSaving((count) => count - 1);
        if (sent !== sends.current) return;
        setUnsaved(true);
        if (isSheet) setSaveFailure(describeFailure(error, "save the agent"));
      },
    );
  };
  const change = (patch: Partial<AutomationAgentSettings>) => {
    const next = { ...draftRef.current, ...patch };
    draftRef.current = next;
    setDraft(next);
    if (!isSheet) save(next);
  };
  const changeTools = (patch: Partial<Tools>) =>
    change({ tools: { ...draft.tools, ...patch } });
  const harness = catalog.find((item) => item.id === draft.harness);
  const reach = harness?.unattended;
  const needsCommands = reach?.reads === "requires_commands";
  const canListCommands = reach?.commands === "allowlist_or_any";
  const commandsAreOffOrAny = reach?.commands === "off_or_any";
  const toolDescriptions: Partial<
    Record<(typeof TOOLS)[number]["key"], string>
  > = {
    ...(needsCommands && { read_files: "Needs Run commands" }),
    ...(reach?.edits_in_step_folder_only && {
      edit_files: "Only in the step’s folder",
    }),
    ...(commandsAreOffOrAny && { run_commands: "Any command" }),
  };
  const title = draft.name.trim() || "New agent";
  /** An Automation with a step that runs this agent: it cannot be deleted. */
  const usedBy = agent.used_by?.[0];
  const deleteReason =
    usedBy !== undefined
      ? `Used by ${usedBy.trim() || "New Automation"}. Change that step first.`
      : undefined;
  const deletionBlocked = !!deleteReason || (isSheet && saving > 0);
  const deleteAction = (
    <Tooltip content={deleteReason} fallbackSide={isSheet ? "top" : "bottom"}>
      <Button
        ref={actions}
        type="button"
        variant={isSheet ? "ghost-destructive" : "destructive"}
        size={isSheet ? "sm" : "compact"}
        aria-disabled={deletionBlocked || undefined}
        {...(deleteReason && { "aria-description": deleteReason })}
        onClick={() => {
          if (!deletionBlocked) setDeleting(true);
        }}
      >
        <DesktopIcon name="Trash2" data-icon="inline-start" />
        {isSheet ? "Delete" : "Delete…"}
      </Button>
    </Tooltip>
  );
  const harnessName = harness?.name ?? draft.harness;
  const standings = catalog
    .filter((item) => item.unattended !== null)
    .map((harness) => ({
      ...harness,
      standing: harnessStanding(statusOf(harness.id)),
    }));
  const missing = standings.filter((harness) => !harness.standing.usable);

  return (
    <section
      className="ticket-detail chat-pane"
      aria-labelledby={`${fieldId}-heading`}
    >
      <div className="detail-header">
        <div className="detail-title-group">
          {single && (
            <IconButton label="Back to Agents" onClick={onReturn}>
              <DesktopIcon name="ArrowLeft" />
            </IconButton>
          )}
          <h2
            id={`${fieldId}-heading`}
            className="chat-head-title"
            tabIndex={-1}
          >
            {title}
          </h2>
        </div>
        <div className="detail-actions">
          {!isSheet && deleteAction}
          {expanded ? (
            <IconButton label="Show beside the list" onClick={onReturn}>
              <DesktopIcon name="Minimize2" />
            </IconButton>
          ) : (
            !single &&
            onExpand && (
              <IconButton label="Expand agent" onClick={onExpand}>
                <DesktopIcon name="Maximize2" />
              </IconButton>
            )
          )}
          <IconButton label="Close agent" disabled={creating} onClick={onClose}>
            <DesktopIcon name="X" />
          </IconButton>
        </div>
      </div>
      <div className="auto-agent-form" inert={creating || undefined}>
        <div className="auto-agent-column">
          {saveFailure && !elsewhere && (
            <FailureAlert
              size="compact"
              failure={saveFailure}
              onRetry={() => save(draftRef.current, true)}
            />
          )}
          {elsewhere && (
            <Alert tone="attention">
              <AlertTitle>Changed somewhere else</AlertTitle>
              <AlertDescription>
                Changed elsewhere while your change was not saved.
              </AlertDescription>
              <AlertActions
                leading={
                  <Button
                    variant="ghost"
                    size="sm"
                    // The agent as received now is what is stored.
                    onClick={() => take(settingsOf(agent))}
                  >
                    Use that version
                  </Button>
                }
                trailing={
                  <Button
                    size="sm"
                    onClick={() => save(draftRef.current, isSheet)}
                  >
                    Keep mine
                  </Button>
                }
              />
            </Alert>
          )}
          <div className="auto-agent-field">
            <label className="auto-agent-label" htmlFor={`${fieldId}-name`}>
              Name
            </label>
            <Input
              id={`${fieldId}-name`}
              placeholder="e.g. Triage"
              autoFocus={isNew}
              required={isNew}
              // The core's AUTOMATION_NAME_LIMIT, as for an Automation's name.
              maxLength={120}
              value={draft.name}
              onChange={(event) => change({ name: event.target.value })}
            />
          </div>
          <div className="auto-agent-field">
            <span className="auto-agent-label" id={`${fieldId}-harness`}>
              Harness
            </span>
            {(catalogState.status === "idle" ||
              catalogState.status === "loading") && (
              <WaitingGate when={waitingCatalog}>
                <p role="status" className="auto-agent-hint">
                  Loading harness choices…
                </p>
              </WaitingGate>
            )}
            {catalogState.status === "failed" && (
              <FailureState
                size="inline"
                failure={{
                  ...describeFailure(
                    catalogState.error,
                    "load harness choices",
                  ),
                  sentence: "The agent keeps its current harness.",
                  action: "retry",
                }}
                onRetry={catalogState.retry}
              />
            )}
            {catalogState.status === "ready" && (
              <ChoiceTiles
                aria-labelledby={`${fieldId}-harness`}
                value={draft.harness}
                // A model names one harness's model, so it does not carry over.
                onValueChange={(harness) => {
                  if (harness === draft.harness) return;
                  const next = catalog.find(
                    (item) => item.id === harness,
                  )?.unattended;
                  const wouldWiden =
                    canListCommands &&
                    draft.tools.run_commands &&
                    !draft.tools.any_command &&
                    next?.commands === "off_or_any";
                  change({
                    harness,
                    model: null,
                    ...(wouldWiden && {
                      tools: { ...draft.tools, run_commands: false },
                    }),
                  });
                }}
              >
                {standings.map(({ id, name, standing }) => (
                  <ChoiceTile
                    key={id}
                    value={id}
                    title={name}
                    // The agent's own harness stays shown as chosen where it is missing.
                    disabled={!standing.usable && id !== draft.harness}
                    description={
                      <span className="auto-agent-standing">
                        <StatusDot tone={standing.tone} />
                        {standing.label}
                      </span>
                    }
                  />
                ))}
              </ChoiceTiles>
            )}
            {missing.map(({ id, name }) => (
              <p key={id} className="auto-agent-hint">
                {statusOf.reason(id) ??
                  `${name} cannot run on this computer. Install or update it, then open this again.`}
              </p>
            ))}
            {catalogState.status === "ready" && statusOf.failure && (
              <FailureCaption
                label={
                  statusOf.kept ? "Couldn't check again" : "Couldn't check"
                }
                failure={statusOf.failure}
                onRetry={() => void statusOf.retry()}
              />
            )}
          </div>
          <div className="auto-agent-field">
            <label className="auto-agent-label" htmlFor={`${fieldId}-model`}>
              Model
            </label>
            <Input
              id={`${fieldId}-model`}
              placeholder={`${harnessName} default`}
              value={draft.model ?? ""}
              onChange={(event) =>
                change({ model: event.target.value || null })
              }
            />
          </div>
          <div className="auto-agent-field">
            <label
              className="auto-agent-label"
              htmlFor={`${fieldId}-instructions`}
            >
              Instructions
              <small>The first message of every run, before the ticket</small>
            </label>
            <Textarea
              id={`${fieldId}-instructions`}
              className="min-h-42"
              placeholder="What should this agent do with a ticket? It reads the ticket with the ticketd command line and records its result there."
              value={draft.instructions}
              onChange={(event) => change({ instructions: event.target.value })}
            />
          </div>
          <div className="auto-agent-field">
            <span className="auto-agent-label">Allowed tools</span>
            <SettingsList>
              {TOOLS.map(({ key, title: tool, description }) => {
                return (
                  <ToolRow
                    key={key}
                    title={tool}
                    description={toolDescriptions[key] ?? description}
                    control={
                      <Switch
                        aria-label={tool}
                        size="compact"
                        checked={draft.tools[key]}
                        disabled={
                          key === "run_commands" &&
                          !draft.tools.run_commands &&
                          !reach
                        }
                        onCheckedChange={(on) =>
                          changeTools({
                            [key]: on,
                            // Persist the grant for devices that only see this save.
                            ...(key === "run_commands" &&
                              on &&
                              commandsAreOffOrAny && { any_command: true }),
                          })
                        }
                      />
                    }
                  >
                    {key === "run_commands" &&
                      canListCommands &&
                      draft.tools.run_commands && (
                        <>
                          {/* Chosen outright: an empty list never means "any". */}
                          <SegmentedControl
                            aria-label="Which commands"
                            value={draft.tools.any_command ? "any" : "listed"}
                            onValueChange={(which) =>
                              changeTools({ any_command: which === "any" })
                            }
                            options={[
                              { value: "listed", label: "Only these" },
                              { value: "any", label: "Any command" },
                            ]}
                          />
                          {!draft.tools.any_command && (
                            <Textarea
                              aria-label="Allowed commands"
                              placeholder="One command per line. With none listed, no command runs."
                              value={commands}
                              onChange={(event) => {
                                setCommands(event.target.value);
                                changeTools({
                                  allowed_commands: event.target.value
                                    .split("\n")
                                    .map((line) => line.trim())
                                    .filter(Boolean),
                                });
                              }}
                            />
                          )}
                        </>
                      )}
                  </ToolRow>
                );
              })}
              <ToolRow
                title="ticketd command line"
                description="Always allowed"
              />
              <SettingsListFooter>
                Anything else is denied. A step that needs approval fails; it
                never asks.
              </SettingsListFooter>
            </SettingsList>
            {reach?.tool_note && (
              <p className="auto-agent-hint">{reach.tool_note}</p>
            )}
          </div>
          {agent.id && !isSheet && (
            <AgentConnectors
              key={agent.id}
              agentId={agent.id}
              agentName={title}
            />
          )}
          <div className="auto-agent-field">
            <span className="auto-agent-label">
              Limits
              <small>A step that reaches one fails</small>
            </span>
            <SettingsList>
              {reach?.native_turn_limit && (
                <LimitRow
                  title="Turns"
                  description="How many turns one step may take"
                  most={MOST_TURNS}
                  value={draft.turn_limit}
                  onSave={(turn_limit) => change({ turn_limit })}
                />
              )}
              <LimitRow
                title="Minutes"
                description="How long one step may run"
                most={MOST_MINUTES}
                value={draft.time_limit_minutes}
                onSave={(time_limit_minutes) => change({ time_limit_minutes })}
              />
            </SettingsList>
          </div>
        </div>
      </div>
      {isSheet && (
        <SheetFooter
          leading={!isNew && deleteAction}
          trailing={
            <>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={creating}
                onClick={onClose}
              >
                Cancel
              </Button>
              <Button
                type="button"
                variant="default"
                size="sm"
                busy={saving > 0}
                disabled={elsewhere || (isNew && !draft.name.trim())}
                onClick={() => save(draftRef.current, true)}
              >
                <Check data-icon="inline-start" aria-hidden="true" />
                Save
              </Button>
            </>
          }
        />
      )}
      <DialogShell
        open={deleting}
        onOpenChange={setDeleting}
        size="sm"
        title="Delete agent?"
        primaryLabel="Delete"
        primaryIcon={<Trash2 />}
        primaryVariant="destructive"
        blockedReason={deleteReason ?? null}
        returnFocus={actions}
        onSubmit={() => {
          setDeleting(false);
          onDelete();
        }}
      >
        <p className="chat-dialog-text">
          {title} is removed from the Agents list. This cannot be undone.
        </p>
      </DialogShell>
    </section>
  );
}
