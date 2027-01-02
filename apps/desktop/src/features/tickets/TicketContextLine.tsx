import {
  useCallback,
  useContext,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ComponentProps,
  type KeyboardEvent,
  type ReactElement,
  type ReactNode,
} from "react";
import { Bell, Check, X } from "@/lib/icons";
import { TicketTagPill, TicketTagsOverflowPopover } from "./TicketTagPill";
import { useTicketTagDisplay } from "./ticket-tag-display";
import { tagGlyphIcon } from "@/features/settings/tags/tag-glyph-icon";
import { useNarrowPane } from "./useNarrowPane";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Kbd } from "@/components/ui/kbd";
import {
  Popover,
  PopoverBody,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import {
  PopoverFooter,
  PopoverFooterRow,
} from "@/components/ui/popover-footer";
import { StatusDot } from "@/components/ui/status-dot";
import { CrossfadeText } from "@/components/ui/motion";
import { ofTotal } from "@/lib/format";
import {
  ariaKeyShortcuts,
  matchesShortcut,
  shortcutLabel,
} from "@/lib/shortcuts";
import {
  ticketCommandActions,
  type TicketCommandScope,
} from "@/lib/ticket-command-actions";
import type { Project } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";
import { BlockerList } from "./BlockerList";
import { RailRow, TicketRailToggle } from "./RailSection";
import { WorkflowNavigation } from "@/features/workflow/navigation";
import {
  EVERYDAY_WORKFLOW_ID,
  NEEDS_INFO_STATUS_ID,
} from "@/lib/api/workflow-contract";
import { StatusIcon } from "./StatusIcon";
import { TicketCommandPicker } from "./TicketCommandPicker";
import { TicketTypeProperty } from "./TicketTypeProperty";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import { statusWord } from "@/lib/statuses";
import { LinkedChats } from "@/features/chats/LinkedChats";
import { useLinkedChats } from "@/features/chats/chat-contexts";
import type { AddableKind } from "./linked-work";
import { useOpenTicket } from "./open-ticket";
import { reminderSummary } from "./reminder-summary";
import {
  assignedName,
  openAgentPicker,
  stopPickingAgent,
  useAgentPicking,
} from "./agent-picking";
import { AgentPicker } from "./AgentPicker";
import { AssignedFace } from "./AssignedFace";
import { AgentStart } from "./AgentStart";
import {
  fieldRows,
  fieldWords,
  keptFields,
  withWorkspaceFields,
} from "./fields";
import { useWorkspaceFieldColumns } from "./workspace-fields";
import { TicketFieldValue } from "./TicketFieldValue";
import { orderBlockers, type LinkedWorkState } from "./useLinkedWork";
import {
  isPromoteClick,
  type RecordClickOptions,
} from "@/features/tabs/record-tab-navigation";

function addBlockerKey(event: KeyboardEvent, addBlocker: () => void) {
  if (
    event.defaultPrevented ||
    event.nativeEvent.isComposing ||
    event.repeat ||
    !matchesShortcut(event, "ticket-add-blocker")
  )
    return;
  event.preventDefault();
  event.stopPropagation();
  addBlocker();
}

/** The same blocker details and action can be opened from the context line or the card. */
export function TicketBlockersPopover({
  work,
  select,
  trigger,
  removable = false,
}: {
  work: LinkedWorkState;
  select: (reference: string, options?: RecordClickOptions) => void;
  trigger: ReactElement;
  removable?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const rows = orderBlockers(work);
  const unresolved = rows.filter((row) => row.unresolved).length;
  const readOnly = work.ticket.trashed;
  const addBlocker = () => {
    setOpen(false);
    work.openLink("blocked_by");
  };
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>{trigger}</PopoverTrigger>
      <PopoverContent
        align="start"
        aria-label="Blockers"
        variant="form-footer"
        data-blockers=""
        onKeyDown={(event) => {
          if (!readOnly) addBlockerKey(event, addBlocker);
        }}
      >
        <PopoverBody>
          <BlockerList rows={rows}>
            {(row) => (
              <>
                <RailRow
                  icon={
                    <StatusIcon
                      status={row.status}
                      own={row.project_status}
                      decorative
                    />
                  }
                  onClick={(event) => {
                    setOpen(false);
                    if (isPromoteClick(event)) {
                      select(row.reference, { promote: true });
                    } else {
                      select(row.reference);
                    }
                  }}
                >
                  <span>
                    {row.reference} {row.title}
                  </span>
                  {/* The icon shows the status; it is read out in words. */}
                  <span className="sr-only"> · {statusWord(row)}</span>
                  {row.trashed && (
                    <span className="text-muted-foreground"> · In Trash</span>
                  )}
                </RailRow>
                {removable && !readOnly && (
                  <IconButton
                    label={`Remove ${row.reference} from Blocked by`}
                    size="icon-compact"
                    disabled={work.pending}
                    onClick={() =>
                      void work.remove({ ...row, kind: "blocked_by" })
                    }
                  >
                    <X aria-hidden="true" />
                  </IconButton>
                )}
              </>
            )}
          </BlockerList>
          <p className="text-muted-foreground">
            {ofTotal(unresolved, rows.length)} still open
          </p>
        </PopoverBody>
        {!readOnly && (
          <PopoverFooter>
            <PopoverFooterRow
              onClick={addBlocker}
              aria-keyshortcuts={ariaKeyShortcuts("ticket-add-blocker")}
            >
              <span>Add a blocker</span>
              <Kbd aria-hidden="true">
                {shortcutLabel("ticket-add-blocker")}
              </Kbd>
            </PopoverFooterRow>
          </PopoverFooter>
        )}
      </PopoverContent>
    </Popover>
  );
}

/** One anchored entry point for menus sharing the same ticket property choices. */
function PropertyMenu({
  picker,
  trigger,
  open,
  onOpenChange,
  children,
  label,
  onKeyDown,
}: {
  picker: Pick<
    ComponentProps<typeof TicketCommandPicker>,
    "ticket" | "projects" | "plans" | "refresh"
  >;
  trigger: ReactElement;
  open: TicketCommandScope | null;
  onOpenChange: (scope: TicketCommandScope | null) => void;
  children: ReactNode;
  label: string;
  onKeyDown?: (event: KeyboardEvent) => void;
}) {
  const [menuOpen, setMenuOpen] = useState(false);
  return (
    <TicketCommandPicker
      {...picker}
      scope={open ?? "Project"}
      open={open !== null}
      onOpenChange={(visible) => {
        if (!visible) onOpenChange(null);
      }}
      anchorOnly
      trigger={
        <DropdownMenu open={menuOpen} onOpenChange={setMenuOpen}>
          <DropdownMenuTrigger asChild>{trigger}</DropdownMenuTrigger>
          <DropdownMenuContent
            aria-label={label}
            align="start"
            className="min-w-48"
            onCloseAutoFocus={(event) => {
              if (open) event.preventDefault();
            }}
            onKeyDown={(event) => {
              onKeyDown?.(event);
              if (event.defaultPrevented) setMenuOpen(false);
            }}
          >
            {children}
          </DropdownMenuContent>
        </DropdownMenu>
      }
    />
  );
}

function PropertyRow({
  label,
  rail,
  tone,
  field = false,
  children,
}: {
  label: string;
  rail: boolean;
  tone?: "muted" | undefined;
  /** A row the ticket's Project adds, or one that stands among them. */
  field?: boolean;
  children: ReactNode;
}) {
  return rail ? (
    <div
      className="ticket-rail-property"
      data-tone={tone}
      data-field={field ? "" : undefined}
    >
      <span className="ticket-rail-label" aria-hidden="true">
        {field ? <span>{label}</span> : label}
      </span>
      {children}
    </div>
  ) : (
    <span className="ticket-context-property">{children}</span>
  );
}

/** Follows the ticket's Chats by itself: an agent's step redraws this row, not the whole line. */
function ChatsRow({
  ticket,
  folder,
  rail,
}: {
  ticket: ComponentProps<typeof LinkedChats>["ticket"];
  folder: string | null;
  rail: boolean;
}) {
  const linked = useLinkedChats({ kind: "ticket", id: ticket.id });
  const count = linked.list?.chats.length ?? 0;
  if (count === 0 && !linked.list?.error) return null;
  const { id, reference, title, status, trashed } = ticket;
  const chats = (
    <LinkedChats
      ticket={{ id, reference, title, status, trashed }}
      folder={folder}
      chip
      hideEmpty
      linked={linked}
    />
  );
  return (
    <PropertyRow label="Chats" rail={rail} tone={rail ? "muted" : undefined}>
      {count > 0 ? (
        <span className="ticket-rail-chat-row">
          <span className="ticket-rail-chat-icon">
            <DesktopIcon name="MessageSquare" size={14} />
          </span>
          {chats}
        </span>
      ) : (
        chats
      )}
    </PropertyRow>
  );
}

export function TicketContextLine({
  projects,
  plans,
  work,
  select,
  onOpenSubtickets,
  rail = false,
  subtickets,
  addTriggerRef,
  additionalActions,
  openPlan,
}: {
  projects: Project[];
  plans: Plan[];
  work: LinkedWorkState;
  select: (reference: string, options?: RecordClickOptions) => void;
  onOpenSubtickets: () => void;
  rail?: boolean;
  subtickets?: ReactNode;
  addTriggerRef?: (button: HTMLButtonElement | null) => void;
  additionalActions?: ReactNode;
  /**
   * In a Tab the Plan is a link that opens the Plan beside the ticket; the
   * Chats line sits under the properties instead of in them.
   */
  openPlan?:
    ((planId: string, options?: RecordClickOptions) => void) | undefined;
}) {
  const { record: ticket, changed } = useOpenTicket();
  const reminder = useOpenTicket("reminder");
  const rootRef = useRef<HTMLDivElement>(null);
  const addButton = useRef<HTMLButtonElement>(null);
  const bindAddButton = useCallback(
    (button: HTMLButtonElement | null) => {
      addButton.current = button;
      addTriggerRef?.(button);
    },
    [addTriggerRef],
  );
  const paneRef = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    paneRef.current =
      rootRef.current?.closest<HTMLElement>(".ticket-detail") ??
      rootRef.current;
  }, []);
  const compactStrip = useNarrowPane(paneRef, 481, false);
  const visibleTagLimit = rail ? 4 : compactStrip ? 2 : 3;
  const [addProperty, setAddProperty] = useState<TicketCommandScope | null>(
    null,
  );
  const [assignment, setAssignment] = useState<TicketCommandScope | null>(null);
  const [propertiesOpen, setPropertiesOpen] = useState(true);
  const propertiesId = useId();
  const readOnly = ticket.trashed;
  const workflowSetup = useWorkflowSetup().value;
  const ticketTypes = workflowSetup?.ticket_types ?? [];
  const openWorkflow = useContext(WorkflowNavigation);
  const picker = { ticket, projects, plans, refresh: changed };
  const picking = useAgentPicking();
  const [allFields, setAllFields] = useState(false);
  const [keptOpen, setKeptOpen] = useState(false);
  const project = projects.find(({ id }) => id === ticket.project_id);
  const plan = plans.find(({ id }) => id === ticket.plan_id);
  const projectName = project
    ? `${project.name}${project.archived ? " (archived)" : ""}`
    : ticket.project_id;
  const planName = plan
    ? `${plan.name}${plan.archived ? " (archived)" : ""}`
    : ticket.plan_id;
  const assignmentName = [projectName, planName].filter(Boolean).join(" / ");
  const projectFolder = project && !project.archived ? project.path : null;
  const blockers = orderBlockers(work);
  const unresolved = blockers.filter((row) => row.unresolved);
  const firstBlocker = unresolved[0] ?? (rail ? blockers[0] : undefined);
  const progress = work.current?.links?.children_progress;
  const { tagsFor } = useTicketTagDisplay(ticket.tags.length > 0);
  // The type has its own property; the other tags keep the Tags row.
  const tagged = tagsFor(ticket.tags);
  const types = tagged.filter((tag) => tag.group === "Type");
  const hasTicketTypes = ticketTypes.length > 0 || !!ticket.ticket_type;
  const otherTags = tagged
    .filter((tag) => hasTicketTypes || tag.group !== "Type")
    .map((tag) => tag.name);
  const chips: ReactElement[] = [];
  const addRow = (label: string, control: ReactElement, tone?: "muted") => {
    chips.push(
      <PropertyRow key={label} label={label} rail={rail} tone={tone}>
        {control}
      </PropertyRow>,
    );
  };

  addRow(
    "Status",
    <TicketCommandPicker
      {...picker}
      scope="Status"
      trigger={
        <RailRow
          icon={
            <StatusIcon
              status={ticket.status}
              own={ticket.project_status}
              decorative
            />
          }
          className={rail ? "ticket-rail-field" : undefined}
          aria-label={`Status: ${statusWord(ticket)}`}
          aria-keyshortcuts={ariaKeyShortcuts("ticket-status")}
          disabled={readOnly}
          readOnly={readOnly}
          title={`Change status (${shortcutLabel("ticket-status")})`}
          // Design v4: the status chip shows it opens a menu.
          {...((rail ? !readOnly : openPlan) && {
            trailing: rail ? (
              <DesktopIcon name="ChevronDown" size={12} />
            ) : (
              <span className="ticket-context-chevron" aria-hidden="true">
                <DesktopIcon name="ChevronDown" size={12} />
              </span>
            ),
          })}
        >
          <CrossfadeText>{statusWord(ticket)}</CrossfadeText>
        </RailRow>
      }
    />,
  );
  const place = ticket.place;
  if (place && openWorkflow) {
    addRow(
      "Workflow",
      <RailRow
        icon={<DesktopIcon name="Workflow" size={14} />}
        onClick={() => {
          const step =
            place.step.id === NEEDS_INFO_STATUS_ID
              ? place.returns_to?.id
              : place.step.id;
          if (ticket.project_id && place.workflow.id === ticket.project_id) {
            openWorkflow(ticket.project_id, step);
          } else {
            openWorkflow({
              destination: {
                id: place.workflow.id,
                ...(step && { step }),
                projectId:
                  place.workflow.id === EVERYDAY_WORKFLOW_ID
                    ? null
                    : ticket.project_id,
              },
            });
          }
        }}
      >
        {place.workflow.name}
      </RailRow>,
    );
  }
  if (hasTicketTypes) {
    addRow("Type", <TicketTypeProperty types={ticketTypes} rail={rail} />);
  } else if (types.length > 0) {
    addRow(
      "Type",
      <span className="ticket-type-value">
        {types.map((type) => (
          <span key={type.name}>
            {type.icon?.kind === "builtin" && (
              <DesktopIcon
                name={tagGlyphIcon(type.icon.glyph) ?? "Tag"}
                size={14}
              />
            )}
            {type.name}
          </span>
        ))}
      </span>,
    );
  }
  if (rail) {
    for (const [scope, name, glyph, shortcut] of [
      ["Project", projectName, "Folder", "ticket-project"],
      ["Plan", planName, "Layers", "ticket-plan"],
    ] as const) {
      if (!name) continue;
      // In Details the Plan is a reference: it opens beside the ticket as a
      // tab (⌘-click opens it as the page). Add property holds the move action.
      if (scope === "Plan" && openPlan && plan) {
        addRow(
          scope,
          <RailRow
            icon={<DesktopIcon name={glyph} size={14} />}
            aria-label={`Open Plan ${name}`}
            title={`Open Plan ${name}`}
            onClick={(event) =>
              event.metaKey || event.ctrlKey
                ? openPlan(plan.id, { promote: true, title: plan.name })
                : openPlan(plan.id)
            }
          >
            <CrossfadeText>{name}</CrossfadeText>
          </RailRow>,
          "muted",
        );
        continue;
      }
      addRow(
        scope,
        <TicketCommandPicker
          {...picker}
          scope={scope}
          trigger={
            <RailRow
              icon={<DesktopIcon name={glyph} size={14} />}
              className="ticket-rail-field"
              aria-label={`${scope}: ${name}`}
              aria-keyshortcuts={ariaKeyShortcuts(shortcut)}
              disabled={readOnly}
              readOnly={readOnly}
              trailing={
                !readOnly && <DesktopIcon name="ChevronDown" size={12} />
              }
            >
              <CrossfadeText>{name}</CrossfadeText>
            </RailRow>
          }
        />,
      );
    }
  } else if (openPlan && plan) {
    addRow(
      "Plan",
      <RailRow
        icon={<DesktopIcon name="Layers" size={14} />}
        aria-label={`Open Plan ${planName}`}
        title={`Open Plan ${planName}`}
        onClick={() => openPlan(plan.id)}
      >
        <CrossfadeText>{planName ?? plan.name}</CrossfadeText>
      </RailRow>,
    );
  } else if (assignmentName) {
    const scope = projectName ? "Project" : "Plan";
    const trigger = (
      <RailRow
        className="ticket-context-assignment"
        muted
        icon={
          projectName ? (
            <DesktopIcon name="Folder" size={14} />
          ) : (
            <DesktopIcon name="Layers" size={14} />
          )
        }
        aria-label={`${projectName && planName ? "Project / Plan" : scope}: ${assignmentName}`}
        aria-keyshortcuts={
          projectName && planName
            ? `${ariaKeyShortcuts("ticket-project")} ${ariaKeyShortcuts("ticket-plan")}`
            : ariaKeyShortcuts(
                scope === "Project" ? "ticket-project" : "ticket-plan",
              )
        }
        disabled={readOnly}
        readOnly={readOnly}
        title={assignmentName}
      >
        <CrossfadeText>{assignmentName}</CrossfadeText>
      </RailRow>
    );
    addRow(
      "Project / Plan",
      projectName && planName ? (
        <PropertyMenu
          picker={picker}
          trigger={trigger}
          label="Project and Plan"
          open={assignment}
          onOpenChange={setAssignment}
        >
          <DropdownMenuItem onSelect={() => setAssignment("Project")}>
            <DesktopIcon name="Folder" size={14} />
            Project
          </DropdownMenuItem>
          <DropdownMenuItem onSelect={() => setAssignment("Plan")}>
            <DesktopIcon name="Layers" size={14} />
            Plan
            <DropdownMenuShortcut aria-hidden="true">
              {shortcutLabel("ticket-plan")}
            </DropdownMenuShortcut>
          </DropdownMenuItem>
        </PropertyMenu>
      ) : (
        <TicketCommandPicker {...picker} scope={scope} trigger={trigger} />
      ),
    );
  }
  // The Project's fields follow Plan, and the Agent stands where its field does.
  // Without one, the Agent shows once assigned or while one is being picked.
  const assigned = ticket.assigned_agent;
  const openProperties = () => {
    if (rootRef.current) openAgentPicker(ticket.reference, rootRef.current);
  };
  const pickingAgent =
    !readOnly &&
    !!picking &&
    picking.reference === ticket.reference &&
    picking.anchor.dataset.agentRoot === propertiesId;
  const workspaceFields = useWorkspaceFieldColumns();
  const fields = withWorkspaceFields(
    workspaceFields,
    project?.fields,
    project?.name,
    project?.field_overrides,
  );
  const rows = fieldRows(fields, ticket, {
    rail,
    all: allFields,
    picking: pickingAgent,
  });
  const hasAgentField = fields.some(({ type }) => type === "agent");
  const agentRow = (label: string) => {
    const gone = assigned && !assigned.available;
    const agentPicker = (
      <AgentPicker
        ticket={ticket}
        refresh={changed}
        open={pickingAgent}
        onOpenChange={(open) => (open ? openProperties() : stopPickingAgent())}
        trigger={
          <RailRow
            className={rail ? "ticket-rail-field" : undefined}
            muted={!assigned || !!gone}
            icon={
              assigned ? (
                <AssignedFace agent={assigned} />
              ) : (
                <DesktopIcon name="Bot" size={14} />
              )
            }
            aria-label={`Agent: ${assigned ? assignedName(assigned) + (gone ? ", unavailable" : "") : "Empty"}`}
            aria-keyshortcuts={ariaKeyShortcuts("ticket-assign")}
            disabled={readOnly}
            readOnly={readOnly}
            trailing={
              rail && !readOnly && <DesktopIcon name="ChevronDown" size={12} />
            }
          >
            {assigned ? assignedName(assigned) : "Empty"}
            {gone && <span className="agent-unavailable"> · Unavailable</span>}
          </RailRow>
        }
      />
    );
    chips.push(
      <PropertyRow
        key="Agent"
        label={label}
        rail={rail}
        field={fields.length > 0}
      >
        {assigned && !gone && !readOnly ? (
          <span className="field-agent">
            {agentPicker}
            <AgentStart ticket={ticket} agent={assigned} rail={rail} />
          </span>
        ) : (
          agentPicker
        )}
      </PropertyRow>,
    );
  };
  for (const field of rows.shown) {
    if (field.type === "agent") agentRow(field.name);
    else
      chips.push(
        <PropertyRow
          key={`field:${field.id}`}
          label={field.name}
          rail={rail}
          field
        >
          <TicketFieldValue
            // A box left open on one ticket is not another's.
            key={`${ticket.id}:${field.id}`}
            ticket={ticket}
            field={field}
            rail={rail}
            refresh={changed}
          />
        </PropertyRow>,
      );
  }
  const agentShown = rows.shown.some(({ type }) => type === "agent");
  if (!agentShown && (pickingAgent || (assigned && !hasAgentField)))
    agentRow("Agent");
  // The lines that fold and unfold stand in rows of their own, like the fields.
  const foldRow =
    (key: string, open: boolean, toggle: () => void) =>
    (words: ReactNode, below?: ReactNode) => (
      <div key={key} className="ticket-rail-property" data-field="">
        <button
          type="button"
          className="field-more"
          aria-expanded={open}
          onClick={toggle}
        >
          <DesktopIcon name={open ? "ChevronDown" : "ChevronRight"} size={12} />
          {words}
        </button>
        {below}
      </div>
    );
  if (rail && (rows.hidden > 0 || allFields))
    chips.push(
      foldRow("empty-fields", allFields, () => setAllFields(!allFields))(
        allFields
          ? "Hide empty fields"
          : `${rows.hidden} empty ${rows.hidden === 1 ? "field" : "fields"}`,
      ),
    );
  if (!rail && rows.hidden > 0)
    addRow(
      "More fields",
      <RailRow
        muted
        aria-expanded={allFields}
        onClick={() => setAllFields(!allFields)}
      >
        {allFields
          ? "Fewer fields"
          : `+${rows.hidden} ${rows.hidden === 1 ? "field" : "fields"}`}
      </RailRow>,
    );
  const kept = keptFields(projects, ticket, fields, workspaceFields);
  if (rail && kept.values.length > 0)
    chips.push(
      foldRow("kept", keptOpen, () => setKeptOpen(!keptOpen))(
        `Kept from ${kept.from ?? "another Project"} · ${kept.values.length}`,
        keptOpen &&
          kept.values.map((value) => (
            <span key={value.id} className="field-kept">
              <span>{value.name}</span>
              <span>{fieldWords(value)}</span>
            </span>
          )),
      ),
    );
  const chatsRow = (
    <ChatsRow key="Chats" ticket={ticket} folder={projectFolder} rail={rail} />
  );
  if (rail) chips.push(chatsRow);
  if (firstBlocker) {
    // While something is open only that is worth a number; the rail still names
    // finished blockers once nothing is.
    const more = (unresolved.length || blockers.length) - 1;
    const blockerIcon =
      unresolved.length > 0 ? (
        <span className="ticket-rail-icon-slot" aria-hidden="true">
          <StatusDot tone="blocked" size={8} />
        </span>
      ) : rail ? (
        <span className="ticket-rail-icon-slot" aria-hidden="true">
          <Check aria-hidden="true" />
        </span>
      ) : undefined;
    addRow(
      "Blocked by",
      <TicketBlockersPopover
        removable={rail}
        work={work}
        select={select}
        trigger={
          <RailRow
            data-linked-work-blockers=""
            data-unresolved={unresolved.length > 0 ? "" : undefined}
            icon={blockerIcon}
            trailing={rail && <DesktopIcon name="ChevronDown" size={12} />}
            aria-label={
              rail
                ? `Blocked by ${firstBlocker.reference}${more > 0 ? ` +${more}` : ""}`
                : undefined
            }
          >
            {!rail && "Blocked by "}
            {firstBlocker.reference}
            {more > 0 && ` +${more}`}
          </RailRow>
        }
      />,
    );
  }
  if (rail && subtickets) {
    addRow("Subtickets", <>{subtickets}</>, "muted");
  } else if (!rail && progress?.total) {
    addRow(
      "Subtickets",
      <RailRow
        muted
        aria-label={`${ofTotal(progress.done, progress.total)} subtickets`}
        onClick={onOpenSubtickets}
        icon={
          <svg
            className="ticket-subtickets-ring"
            viewBox="0 0 16 16"
            aria-hidden="true"
          >
            <circle
              cx="8"
              cy="8"
              r="6"
              stroke="currentColor"
              strokeOpacity="0.2"
            />
            <circle
              cx="8"
              cy="8"
              r="6"
              stroke="currentColor"
              pathLength="1"
              strokeDasharray={`${progress.done / progress.total} 1`}
              transform="rotate(-90 8 8)"
            />
          </svg>
        }
      >
        {progress.done}/{progress.total}
      </RailRow>,
    );
  }
  if (!rail && !openPlan) chips.push(chatsRow);
  if (otherTags.length > 0) {
    const hiddenCount = Math.max(0, otherTags.length - visibleTagLimit);
    addRow(
      "Tags",
      <div className="ticket-tags-row">
        <TicketCommandPicker
          {...picker}
          scope="Tags"
          trigger={
            <RailRow
              aria-label={`Tags: ${otherTags.join(", ")}`}
              aria-keyshortcuts={ariaKeyShortcuts("ticket-tags")}
              disabled={readOnly}
              readOnly={readOnly}
              title={`Edit tags (${shortcutLabel("ticket-tags")})`}
            >
              <span className="ticket-context-tags">
                <ContextTagPills tags={otherTags} limit={visibleTagLimit} />
              </span>
            </RailRow>
          }
        />
        {hiddenCount > 0 && (
          <TicketTagsOverflowPopover
            tags={otherTags}
            hiddenCount={hiddenCount}
          />
        )}
      </div>,
    );
  }
  if (reminder.value && !readOnly) {
    const summary = reminderSummary(reminder.value);
    addRow(
      "Reminder",
      <TicketCommandPicker
        {...picker}
        scope="Reminder"
        trigger={
          <RailRow
            icon={<Bell aria-hidden="true" />}
            aria-label={
              summary === "Reminder due"
                ? "Manage reminder, due"
                : `Manage reminder, scheduled ${summary}`
            }
            aria-keyshortcuts={ariaKeyShortcuts("ticket-reminder")}
            title={`Remind me (${shortcutLabel("ticket-reminder")})`}
          >
            {summary}
          </RailRow>
        }
      />,
      "muted",
    );
  }
  const missing: TicketCommandScope[] = [];
  if (!projectName) missing.push("Project");
  const moveFromLinkedPlan = Boolean(openPlan && plan);
  if (!planName || moveFromLinkedPlan) missing.push("Plan");
  if (otherTags.length === 0) missing.push("Tags");
  if (!reminder.value) missing.push("Reminder");
  const linkActions: { kind: AddableKind; label: string }[] = [
    { kind: "blocked_by", label: "Blocked by…" },
    ...(!ticket.parent && !work.current?.links?.parent
      ? [{ kind: "parent" as const, label: "Parent…" }]
      : []),
    { kind: "subticket", label: "Subticket…" },
    { kind: "related", label: "Link a ticket…" },
  ];
  function openLink(kind: AddableKind) {
    work.openLink(kind, addButton.current ?? undefined);
  }
  const add = !readOnly && (
    <PropertyMenu
      picker={picker}
      trigger={
        rail ? (
          <IconButton
            ref={bindAddButton}
            label="Add property"
            size="icon-compact"
          >
            <DesktopIcon name="Plus" />
          </IconButton>
        ) : (
          <IconButton
            ref={bindAddButton}
            label="Add ticket property"
            size="icon-compact"
          >
            <DesktopIcon name="Plus" size="inherit" />
          </IconButton>
        )
      }
      open={addProperty}
      onOpenChange={setAddProperty}
      label="Add ticket property"
      onKeyDown={(event) => addBlockerKey(event, () => openLink("blocked_by"))}
    >
      {missing.map((scope) => {
        const shortcut = ticketCommandActions.find(
          (action) => action.scope === scope,
        )?.shortcut;
        const icon =
          scope === "Project"
            ? "Folder"
            : scope === "Plan"
              ? "Layers"
              : scope === "Tags"
                ? "Tag"
                : "Bell";
        return (
          <DropdownMenuItem key={scope} onSelect={() => setAddProperty(scope)}>
            <DesktopIcon name={icon} size={14} />
            {scope === "Plan" && moveFromLinkedPlan ? "Move to Plan…" : scope}
            {scope !== "Project" && shortcut && (
              <DropdownMenuShortcut aria-hidden="true">
                {shortcutLabel(shortcut)}
              </DropdownMenuShortcut>
            )}
          </DropdownMenuItem>
        );
      })}
      {!assigned && !agentShown && (
        // After the menu has closed, so that the picker keeps the focus.
        <DropdownMenuItem onSelect={() => setTimeout(openProperties)}>
          <DesktopIcon name="Bot" size={14} />
          Agent
          <DropdownMenuShortcut aria-hidden="true">
            {shortcutLabel("ticket-assign")}
          </DropdownMenuShortcut>
        </DropdownMenuItem>
      )}
      {(missing.length > 0 || (!assigned && !agentShown)) && (
        <DropdownMenuSeparator />
      )}
      {linkActions.map(({ kind, label }) => {
        const icon =
          kind === "blocked_by"
            ? "Ban"
            : kind === "parent"
              ? "CornerUpLeft"
              : kind === "subticket"
                ? "CornerDownRight"
                : "Link2";
        return (
          <DropdownMenuItem
            key={kind}
            onSelect={() => openLink(kind)}
            {...(kind === "blocked_by" && {
              "aria-keyshortcuts": ariaKeyShortcuts("ticket-add-blocker"),
            })}
          >
            <DesktopIcon name={icon} size={14} />
            {label}
            {kind === "blocked_by" && (
              <DropdownMenuShortcut aria-hidden="true">
                {shortcutLabel("ticket-add-blocker")}
              </DropdownMenuShortcut>
            )}
          </DropdownMenuItem>
        );
      })}
      {additionalActions && (
        <>
          <DropdownMenuSeparator />
          {additionalActions}
        </>
      )}
    </PropertyMenu>
  );
  return (
    <div
      ref={rootRef}
      className={rail ? "ticket-rail-properties" : "ticket-context-line"}
      data-agent-properties={readOnly ? undefined : ticket.reference}
      data-agent-root={propertiesId}
      role="group"
      aria-label="Ticket properties"
    >
      {rail && (
        <div className="ticket-rail-properties-header">
          <h2 className="ticket-rail-heading">
            <TicketRailToggle
              controls={propertiesId}
              expanded={propertiesOpen}
              onToggle={() => setPropertiesOpen((open) => !open)}
            >
              Properties
            </TicketRailToggle>
          </h2>
          {add && <span className="ticket-rail-add">{add}</span>}
        </div>
      )}
      {rail ? (
        <div
          id={propertiesId}
          className="ticket-rail-property-list"
          hidden={!propertiesOpen}
        >
          {chips}
        </div>
      ) : (
        chips
      )}
      {!rail && add && <span className="ticket-context-add">{add}</span>}
    </div>
  );
}

function ContextTagPills({
  tags,
  limit,
}: {
  tags: readonly string[];
  limit: number;
}) {
  const { tagsFor: display } = useTicketTagDisplay(true);
  return display(tags)
    .slice(0, limit)
    .map((tag) => <TicketTagPill key={tag.name} tag={tag} size="property" />);
}
