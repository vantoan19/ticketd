import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import { ticketTypeChoices } from "./ticket-type-choices";
import { useTicketTypeChange } from "./use-ticket-type-change";
import { TodayMenuItem } from "@/features/today/TodayMenuItem";
import { Fragment, useContext } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useMenuParts } from "@/components/ui/menu-parts";
import type { SubmitDuplicateOutcome } from "@/lib/api/outcome-decisions";
import { useTicketCommands } from "@/app/use-ticket-commands";
import { useChatAboutTicket } from "@/features/chats/use-ticket-chats";
import { ContextGraphNavigation } from "@/features/documents/navigation";
import type { BrowseTicket, Project } from "@/lib/api/client";
import type { PublicationPreview } from "@/lib/api/sources";
import {
  TicketCommandContext,
  type TicketCommandScope,
} from "@/lib/ticket-command-actions";
import { shortcutLabel } from "@/lib/shortcuts";
import { StatusIcon } from "./StatusIcon";
import type { BoardColumnSpec } from "./board-columns";
import { TagChoiceIcon } from "./TagChoiceIcon";
import { useTicketChanged } from "./open-ticket";
import { reminderPresets } from "./reminder-presets";
import { useFollow } from "./use-follow";
import {
  publicationReason,
  usePublicationPreview,
  usePublishTarget,
} from "./use-publication-preview";
import { useTicketTrash } from "./use-ticket-trash";
import {
  contextCommand,
  useCopyFromMenu,
  type PlanChoice,
} from "./ticket-actions-support";

// The rows below are shared by the ticket's ⋯ menu and its right-click menu:
// one label, icon, key and reason for each, whichever menu draws them.

export function OpenInGraphRow({ onSelect }: { onSelect: () => void }) {
  const { Item } = useMenuParts();
  return (
    <Item onSelect={onSelect}>
      <DesktopIcon name="Network" size="inherit" />
      Open in graph
    </Item>
  );
}

export function ChatAboutRow({ onSelect }: { onSelect: () => void }) {
  const { Item } = useMenuParts();
  return (
    <Item onSelect={onSelect}>
      <DesktopIcon name="MessageSquare" size="inherit" />
      Chat about this ticket
    </Item>
  );
}

export function NewDesignItem({ onSelect }: { onSelect: () => void }) {
  const { Item } = useMenuParts();
  return (
    <Item onSelect={onSelect}>
      <DesktopIcon name="PenTool" size="inherit" />
      New Design
    </Item>
  );
}

/** A publish that cannot go ahead says why under its label. */
export function PublishRow({
  providerName,
  preview,
  onSelect,
}: {
  providerName: string;
  preview: PublicationPreview | null;
  onSelect: () => void;
}) {
  const { Item } = useMenuParts();
  const refused =
    preview !== null &&
    preview.eligibility.kind !== "eligible" &&
    preview.eligibility.reason !== "internal_attachments";
  return (
    <Item
      disabled={!preview || refused}
      onSelect={onSelect}
      {...(refused && { reason: publicationReason(preview) })}
    >
      <DesktopIcon name="Upload" size="inherit" />
      Publish to {providerName}…
    </Item>
  );
}

export function CopyReferenceRow({ onSelect }: { onSelect: () => void }) {
  const { Item, Shortcut } = useMenuParts();
  return (
    <Item aria-label="Copy reference" onSelect={onSelect}>
      <DesktopIcon name="Copy" size="inherit" />
      Copy reference
      <Shortcut>{shortcutLabel("ticket-copy-reference")}</Shortcut>
    </Item>
  );
}

export function CopyForAgentRow({
  onSelect,
  command,
}: {
  onSelect: () => void;
  /** The command the row copies, shown under the label where there is room. */
  command?: string;
}) {
  const { Item } = useMenuParts();
  return (
    <Item
      aria-label="Copy for an agent"
      {...(command && {
        "aria-description": command,
        className: "items-start",
      })}
      onSelect={onSelect}
    >
      <DesktopIcon name="Terminal" size="inherit" />
      {command ? (
        <span className="flex min-w-0 flex-col">
          Copy for an agent
          <span className="wrap-anywhere font-mono text-ui leading-5 text-muted-foreground">
            {command}
          </span>
        </span>
      ) : (
        "Copy for an agent"
      )}
    </Item>
  );
}

/** Move to Trash, last and destructive; Restore for a ticket already there. */
export function TrashRow({
  trashed,
  onSelect,
}: {
  trashed: boolean;
  onSelect: () => void;
}) {
  const { Item } = useMenuParts();
  return trashed ? (
    <Item onSelect={onSelect}>
      <DesktopIcon name="Undo2" size="inherit" />
      Restore
    </Item>
  ) : (
    <Item variant="destructive" onSelect={onSelect}>
      <DesktopIcon name="Trash2" size="inherit" />
      Move to Trash
    </Item>
  );
}

export type TicketActionsProps = {
  ticket: BrowseTicket;
  projects: Project[];
  plans: PlanChoice[];
  /** Opens the ticket; without it the menu leaves Open out. */
  onOpen?: () => void;
  /** The duplicate review outlives the menu, so the host draws it. */
  onDuplicate: (submit?: SubmitDuplicateOutcome) => void;
  /**
   * Changes the status the host's own way (the Board moves the card at once and
   * runs its duplicate review). Without it the palette's controller does.
   */
  onChooseStatus?: ((status: BoardColumnSpec) => void) | undefined;
  /** The publish dialog outlives the menu, so the host draws it. */
  onPublish: (provider: string) => void;
  /** Optional trash handler owned by the host so any confirmation dialog outlives the menu. */
  onTrash?: (() => void) | undefined;
};

/**
 * One ticket's quick-triage actions (a list row or a Board card), written once
 * for whichever menu draws them. Status, Project, Plan, Tags and Remind me run
 * the palette's command controller, so each change says what it did in the
 * pane's status line with Undo. Rows that need a dialog hand it to the host.
 */
export function TicketActions({
  ticket,
  projects,
  plans,
  onOpen,
  onDuplicate,
  onChooseStatus,
  onPublish,
  onTrash,
}: TicketActionsProps) {
  const { Item, Sub, SubTrigger, SubContent, Separator, Shortcut } =
    useMenuParts();
  const openGraph = useContext(ContextGraphNavigation);
  const changed = useTicketChanged();
  const trash = useTicketTrash(changed);
  const copyFromMenu = useCopyFromMenu();
  const chatAbout = useChatAboutTicket(
    ticket,
    projects.find(
      (project) => project.id === ticket.project_id && !project.archived,
    )?.path ?? null,
  );
  const target = usePublishTarget(ticket);
  const preview = usePublicationPreview(ticket, target);
  const follow = useFollow(ticket.trashed ? null : ticket.reference, true);
  const { reference, trashed } = ticket;
  const choices = { ticket, projects, plans, onDuplicate, onChooseStatus };
  return (
    <>
      {onOpen && (
        <Item onSelect={onOpen}>
          <DesktopIcon name="ArrowUpRight" size="inherit" />
          Open
          <Shortcut>↵</Shortcut>
        </Item>
      )}
      {!trashed && openGraph && (
        <OpenInGraphRow
          onSelect={() => openGraph(reference, { dependencies: true })}
        />
      )}
      {(onOpen || (!trashed && openGraph)) && <Separator />}
      {!trashed && (
        <>
          <Sub>
            <SubTrigger aria-label="Status">
              <StatusIcon status={ticket.status} decorative />
              Status
              <Shortcut>{shortcutLabel("ticket-status")}</Shortcut>
            </SubTrigger>
            <SubContent indicators>
              <StatusChoices {...choices} />
            </SubContent>
          </Sub>
          <TicketTypeActions ticket={ticket} />
          <Sub>
            <SubTrigger aria-label="Project">
              <DesktopIcon name="Folder" size="inherit" />
              Project
              <Shortcut>{shortcutLabel("ticket-project")}</Shortcut>
            </SubTrigger>
            <SubContent indicators>
              <ProjectChoices {...choices} />
            </SubContent>
          </Sub>
          <Sub>
            <SubTrigger aria-label="Plan">
              <DesktopIcon name="Layers" size="inherit" />
              Plan
              <Shortcut>{shortcutLabel("ticket-plan")}</Shortcut>
            </SubTrigger>
            <SubContent indicators>
              <PlanChoices {...choices} />
            </SubContent>
          </Sub>
          <Sub>
            <SubTrigger aria-label="Tags">
              <DesktopIcon name="Tag" size="inherit" />
              Tags
              <Shortcut>{shortcutLabel("ticket-tags")}</Shortcut>
            </SubTrigger>
            <SubContent indicators>
              <TagChoices {...choices} />
            </SubContent>
          </Sub>
          <Sub>
            <SubTrigger aria-label="Remind me">
              <DesktopIcon name="Bell" size="inherit" />
              Remind me
              <Shortcut>{shortcutLabel("ticket-reminder")}</Shortcut>
            </SubTrigger>
            <SubContent>
              <ReminderChoices {...choices} />
            </SubContent>
          </Sub>
          <Separator />
        </>
      )}
      {!trashed && <TodayMenuItem kind="ticket" id={reference} />}
      {!trashed && (
        <Item disabled={follow.blocked} onSelect={() => void follow.toggle()}>
          {follow.following ? (
            <DesktopIcon name="EyeOff" size="inherit" />
          ) : (
            <DesktopIcon name="Eye" size="inherit" />
          )}
          {follow.following ? "Unfollow" : "Follow"}
        </Item>
      )}
      {chatAbout && <ChatAboutRow onSelect={chatAbout} />}
      {!ticket.source && target && (
        <PublishRow
          providerName={preview?.provider_name ?? target.name}
          preview={preview}
          onSelect={() => onPublish(target.provider)}
        />
      )}
      {(!trashed || chatAbout || (!ticket.source && target)) && <Separator />}
      <CopyReferenceRow
        onSelect={() => void copyFromMenu("Reference", reference)}
      />
      <CopyForAgentRow
        onSelect={() =>
          void copyFromMenu("Context command", contextCommand(reference))
        }
      />
      <Separator />
      <TrashRow
        trashed={trashed}
        onSelect={() => {
          if (onTrash) onTrash();
          else
            void trash.setTrashed(reference, !trashed, { title: ticket.title });
        }}
      />
    </>
  );
}

function TicketTypeActions({ ticket }: { ticket: BrowseTicket }) {
  const { Sub, SubTrigger, SubContent, RadioGroup, RadioItem } = useMenuParts();
  const types = useWorkflowSetup().value?.ticket_types ?? [];
  const { pending, blocked, choose } = useTicketTypeChange(ticket);
  if (types.length === 0 && !ticket.ticket_type) return null;
  const options = ticketTypeChoices(types);
  return (
    <Sub>
      <SubTrigger aria-label="Type">
        <DesktopIcon name="Shapes" size="inherit" />
        Type
      </SubTrigger>
      <SubContent indicators>
        <RadioGroup
          value={ticket.ticket_type?.id ?? ""}
          onValueChange={(value) => {
            const option = options.find((item) => item.value === value);
            if (option) choose(option.value, option.label);
          }}
        >
          {options.map((choice) => (
            <RadioItem
              key={choice.value}
              value={choice.value}
              disabled={pending || blocked}
            >
              {choice.icon}
              {choice.label}
            </RadioItem>
          ))}
        </RadioGroup>
      </SubContent>
    </Sub>
  );
}

type ChoiceProps = Pick<
  TicketActionsProps,
  "ticket" | "projects" | "plans" | "onDuplicate" | "onChooseStatus"
>;

/** The palette's command controller for one scope, mounted while its submenu is open. */
function useChoices(scope: TicketCommandScope, props: ChoiceProps) {
  const changed = useTicketChanged();
  return useTicketCommands({
    reference: props.ticket.reference,
    initialTicket: props.ticket,
    open: true,
    scope,
    query: "",
    projects: props.projects,
    plans: props.plans,
    keepTagPickerOpen: true,
    close: () => undefined,
    refresh: changed,
  });
}

const duplicateStatus: BoardColumnSpec = {
  id: "Duplicate",
  kind: "Duplicate",
  name: "Duplicate",
};

function StatusChoices(props: ChoiceProps) {
  const { RadioGroup, RadioItem, Separator, Item, Label, Meta } =
    useMenuParts();
  const openCommand = useContext(TicketCommandContext);
  const commands = useChoices("Status", props);
  const { ticket } = props;
  const leavingDuplicate = ticket.status === "Duplicate" && ticket.duplicate_of;
  const selected = ticket.project_status?.id ?? ticket.status;
  const next = commands.options.flatMap((option) =>
    option.way ? [{ ...option, way: option.way }] : [],
  );
  return (
    <>
      {next.length > 0 && (
        <>
          <Label>Next</Label>
          {next.map((option) => (
            <Item
              key={option.value}
              disabled={commands.blocked || commands.pending}
              onSelect={() => {
                const duplicate = commands.prepareDuplicateOutcome(
                  option.value,
                );
                if (duplicate) props.onDuplicate(duplicate);
                else void commands.apply(option.value);
              }}
            >
              <StatusIcon status={option.way.to.kind} decorative />
              {option.label}
              {option.meta && <Meta>{option.meta}</Meta>}
            </Item>
          ))}
          <Separator />
          <Label>Other statuses</Label>
        </>
      )}
      <RadioGroup
        value={selected}
        onValueChange={(value) => {
          const item = commands.options.find(
            (option) => option.value === value,
          );
          if (item?.status && props.onChooseStatus)
            props.onChooseStatus(item.status);
          // Leaving Duplicate asks first; the picker owns that confirmation.
          else if (leavingDuplicate && value !== selected)
            openCommand?.("Status", ticket.reference);
          else void commands.apply(value);
        }}
      >
        {commands.options
          .filter(
            (option) =>
              !option.way &&
              (option.value !== "Duplicate" || ticket.status === "Duplicate"),
          )
          .map((option) => (
            <RadioItem
              key={option.value}
              value={option.value}
              disabled={commands.blocked || !!option.disabled}
            >
              <StatusIcon status={option.status!.kind} decorative />
              {option.label}
            </RadioItem>
          ))}
      </RadioGroup>
      {commands.options.some((option) => option.value === "Duplicate") && (
        <>
          <Separator />
          <Item
            disabled={commands.blocked}
            onSelect={() =>
              props.onChooseStatus
                ? props.onChooseStatus(duplicateStatus)
                : props.onDuplicate()
            }
          >
            <StatusIcon status="Duplicate" decorative />
            {ticket.status === "Duplicate"
              ? "Change canonical ticket…"
              : "Mark as duplicate…"}
          </Item>
        </>
      )}
    </>
  );
}

function ProjectChoices(props: ChoiceProps) {
  const { RadioGroup, RadioItem, Separator } = useMenuParts();
  const commands = useChoices("Project", props);
  const none = commands.options.find((option) => option.value === "");
  return (
    <RadioGroup
      value={props.ticket.project_id ?? ""}
      onValueChange={(value) => void commands.apply(value)}
    >
      {commands.options
        .filter((option) => option.value !== "")
        .map((option) => (
          <RadioItem
            key={option.value}
            value={option.value}
            disabled={commands.blocked}
          >
            <DesktopIcon name="Folder" size="inherit" />
            {option.label}
          </RadioItem>
        ))}
      {none && (
        <>
          <Separator />
          <RadioItem value="" disabled={commands.blocked}>
            <DesktopIcon name="X" size="inherit" />
            {none.label}
          </RadioItem>
        </>
      )}
    </RadioGroup>
  );
}

function PlanChoices(props: ChoiceProps) {
  const { RadioGroup, RadioItem, Separator } = useMenuParts();
  const commands = useChoices("Plan", props);
  const none = commands.options.find((option) => option.value === "");
  return (
    <RadioGroup
      value={props.ticket.plan_id ?? ""}
      onValueChange={(value) => void commands.apply(value)}
    >
      {commands.options
        .filter((option) => option.value !== "")
        .map((option) => (
          <RadioItem
            key={option.value}
            value={option.value}
            disabled={commands.blocked}
          >
            <DesktopIcon name="Layers" size="inherit" />
            {option.label}
          </RadioItem>
        ))}
      {none && (
        <>
          <Separator />
          <RadioItem value="" disabled={commands.blocked}>
            <DesktopIcon name="X" size="inherit" />
            {none.label}
          </RadioItem>
        </>
      )}
    </RadioGroup>
  );
}

/**
 * A tag group (Ticket type) holds one value, so it is a radio choice; the
 * Workspace's other tags toggle, and the menu stays open while they do.
 */
function TagChoices(props: ChoiceProps) {
  const { RadioGroup, RadioItem, CheckboxItem, Label, Separator, Item } =
    useMenuParts();
  const openCommand = useContext(TicketCommandContext);
  const commands = useChoices("Tags", props);
  return (
    <>
      {commands.optionGroups.map((group, index) => {
        const single = group.options.every(
          (option) => option.change?.kind === "group",
        );
        return (
          <Fragment key={group.heading ?? "tags"}>
            {index > 0 && <Separator />}
            {group.heading && <Label>{group.heading}</Label>}
            {single ? (
              <RadioGroup
                value={
                  group.options.find((option) => option.selected)?.value ?? ""
                }
                onValueChange={(value) => void commands.apply(value)}
              >
                {group.options.map((option) => (
                  <RadioItem
                    key={option.value}
                    value={option.value}
                    disabled={commands.blocked}
                  >
                    <TagChoiceIcon
                      empty={option.value.startsWith("empty:")}
                      color={option.color ?? "neutral"}
                      icon={option.artwork ?? null}
                    />
                    {option.label}
                  </RadioItem>
                ))}
              </RadioGroup>
            ) : (
              group.options.map((option) => (
                <CheckboxItem
                  key={option.value}
                  checked={Boolean(option.selected)}
                  disabled={commands.blocked}
                  onCheckedChange={() => void commands.apply(option.value)}
                >
                  <TagChoiceIcon
                    color={option.color ?? "neutral"}
                    icon={option.artwork ?? null}
                  />
                  {option.label}
                </CheckboxItem>
              ))
            )}
          </Fragment>
        );
      })}
      {openCommand && (
        <>
          {commands.optionGroups.length > 0 && <Separator />}
          <Item onSelect={() => openCommand("Tags", props.ticket.reference)}>
            <DesktopIcon name="Search" size="inherit" />
            All tags…
          </Item>
        </>
      )}
    </>
  );
}

function ReminderChoices(props: ChoiceProps) {
  const { Item, Meta, Separator } = useMenuParts();
  const openCommand = useContext(TicketCommandContext);
  const commands = useChoices("Reminder", props);
  const presets = reminderPresets(new Date());
  return (
    <>
      {presets.map((preset) => (
        <Item
          key={preset.key}
          disabled={commands.pending || commands.blocked}
          onSelect={() => void commands.apply(preset.key)}
        >
          {preset.icon}
          {preset.label}
          <Meta>{preset.meta}</Meta>
        </Item>
      ))}
      {openCommand && (
        <>
          <Separator />
          <Item
            onSelect={() => openCommand("Reminder", props.ticket.reference)}
          >
            <DesktopIcon name="CalendarClock" size="inherit" />
            Custom…
          </Item>
        </>
      )}
      {commands.due && (
        <Item
          disabled={commands.pending || commands.blocked}
          onSelect={() => void commands.apply("dismiss")}
        >
          <DesktopIcon name="BellOff" size="inherit" />
          Dismiss reminder
        </Item>
      )}
    </>
  );
}
