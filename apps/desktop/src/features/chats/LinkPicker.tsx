import { Tooltip } from "@/components/ui/tooltip";
import { memo, useContext, useId, useState } from "react";
import { FileText, Layers, Plus, X } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Reference } from "@/components/ui/reference";
import {
  DocumentNavigation,
  PlanNavigation,
  ProjectNavigation,
} from "@/features/documents/navigation";
import { ProjectIcon } from "@/features/projects/ProjectIcon";
import {
  AllTicketsNavigation,
  BesideTicket,
  TicketNavigation,
} from "@/features/tickets/navigation";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { LinkChipRows } from "@/features/chats/chat-menus";
import {
  linkedRecordMarkdown,
  useChatMenuActions,
} from "@/features/chats/chat-menu-actions";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import {
  isArchivedProjectRecord,
  useChatClient,
  type LinkedRecord,
} from "@/features/chats/client";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { archivedProjectHint } from "@/features/projects/project-assignment";
import { RecordPicker, type PickRecord } from "@/features/tickets/RecordPicker";

/**
 * The icon, reference and title of a linked record. A
 * ticket whose title is the Chat's own shows its reference alone: the header
 * already says the title. Chat snapshots retain unchanged linked records, so
 * a Step update can redraw the header without redrawing this label and icon.
 */
const RecordLabel = memo(function RecordLabel({
  record,
  chatTitle,
  ticketExtra,
}: {
  record: LinkedRecord;
  chatTitle?: string | undefined;
  ticketExtra?: number | undefined;
}) {
  if (record.kind === "project")
    return (
      <>
        <ProjectIcon project={record} />
        <span className="chat-chip-title">{record.title}</span>
      </>
    );
  if (record.kind === "plan")
    return (
      <>
        <Layers size={14} aria-hidden />
        <span className="chat-chip-title">{record.title}</span>
      </>
    );
  return record.kind === "ticket" ? (
    <>
      <StatusIcon
        status={record.status}
        own={record.project_status}
        size={14}
        decorative
      />
      <Reference>{record.reference}</Reference>
      {ticketExtra === undefined && record.title !== chatTitle && (
        <span className="chat-chip-title">{record.title}</span>
      )}
      {Boolean(ticketExtra) && <span aria-hidden="true">+{ticketExtra}</span>}
    </>
  ) : (
    <>
      <FileText size={14} aria-hidden />
      <span className="chat-chip-title">{record.title}</span>
    </>
  );
});

/** A linked record: opens it, with a small button to remove the link. */
export function RecordChip({
  record,
  backLabel,
  chatTitle,
  onRemove,
  beforeOpenTicket,
  onNavigate,
  headerTicket,
}: {
  record: LinkedRecord;
  /** Names where a Document reader returns to. */
  backLabel?: string;
  /** The Chat's title, which a ticket of the same title does not repeat. */
  chatTitle?: string;
  onRemove?: () => void;
  beforeOpenTicket?: (reference: string) => void;
  /** Called right before navigating away from a popover/chip so the opener can close cleanly. */
  onNavigate?: (() => void) | undefined;
  /** The first ticket in a Chat header. Additional links remain in Details. */
  headerTicket?: {
    extra: number;
    active: boolean;
    onDismiss: () => void;
  };
}) {
  const openTicket = useContext(TicketNavigation);
  const openDocument = useContext(DocumentNavigation);
  const openPlan = useContext(PlanNavigation);
  const openProject = useContext(ProjectNavigation);
  const beside = useContext(BesideTicket);
  const openInAll = useContext(AllTicketsNavigation);
  const menu = useChatMenuActions();
  const open = () => {
    switch (record.kind) {
      case "ticket":
        if (openTicket) {
          onNavigate?.();
          beforeOpenTicket?.(record.reference);
        }
        return openTicket?.(record.reference);
      case "project":
        if (openProject) onNavigate?.();
        return openProject?.(record.id);
      case "plan":
        if (openPlan) onNavigate?.();
        return openPlan?.(record.id);
      case "document":
        if (openDocument) onNavigate?.();
        return openDocument?.(record.id, backLabel);
    }
  };
  const canOpen =
    record.kind === "ticket"
      ? !!openTicket
      : record.kind === "project"
        ? !!openProject
        : record.kind === "plan"
          ? !!openPlan
          : !!openDocument;
  const name =
    record.kind === "ticket"
      ? `${record.reference} ${record.title}`
      : record.kind === "project"
        ? `the Project ${record.title}`
        : record.kind === "plan"
          ? `the Plan ${record.title}`
          : `the Document ${record.title}`;
  const headerDescriptionId = useId();
  const headerDescription =
    headerTicket && record.kind === "ticket"
      ? [
          record.project_status?.name ?? record.status,
          headerTicket.extra > 0
            ? `${headerTicket.extra} more in Details`
            : null,
        ]
          .filter(Boolean)
          .join(" · ")
      : undefined;
  return (
    <ContextMenuTarget
      label={`${record.kind === "ticket" ? record.reference : record.title} actions`}
      ring="chip"
      menu={() => (
        <LinkChipRows
          openLabel={
            record.kind === "ticket" && openInAll ? "Open beside Chat" : "Open"
          }
          reference={record.kind === "ticket" ? record.reference : undefined}
          markdown={linkedRecordMarkdown(record)}
          actions={menu}
          onOpen={canOpen ? open : undefined}
          onOpenInAll={
            record.kind === "ticket" && openInAll
              ? () => openInAll(record.reference)
              : undefined
          }
          onRemove={onRemove}
        />
      )}
    >
      <span
        className="chat-chip"
        data-header-ticket={headerTicket ? "" : undefined}
      >
        {record.kind === "project" && !openProject ? (
          <span className="chat-chip-label">
            <RecordLabel record={record} />
          </span>
        ) : (
          // The chip's own label, not a Button: the chip is the control's frame.
          <Tooltip
            content={headerDescription && `${name} · ${headerDescription}`}
            side="bottom"
          >
            <button
              type="button"
              aria-label={`Open ${name}`}
              aria-describedby={
                headerDescription ? headerDescriptionId : undefined
              }
              aria-pressed={headerTicket?.active}
              data-chat-ticket-toggle={
                headerTicket && record.kind === "ticket"
                  ? record.reference
                  : undefined
              }
              data-chat-ticket-link={
                record.kind === "ticket" ? record.reference : undefined
              }
              aria-current={
                record.kind === "ticket" && record.reference === beside
                  ? "true"
                  : undefined
              }
              onKeyDown={(event) => {
                if (event.key === "Delete" && onRemove) {
                  event.preventDefault();
                  onRemove();
                }
              }}
              onClick={headerTicket?.active ? headerTicket.onDismiss : open}
            >
              <RecordLabel
                record={record}
                chatTitle={chatTitle}
                ticketExtra={headerTicket?.extra}
              />
            </button>
          </Tooltip>
        )}
        {headerDescription && (
          <span id={headerDescriptionId} className="sr-only">
            {headerDescription}
          </span>
        )}
        {/* The chip's 14px remove mark; an IconButton (32px) does not fit inside it. */}
        {onRemove && (
          <button
            type="button"
            aria-label={`Remove the link to ${name}`}
            data-chat-link-remove=""
            onClick={onRemove}
          >
            <X size={14} aria-hidden />
          </button>
        )}
      </span>
    </ContextMenuTarget>
  );
}

const key = (record: { kind: string; id: string }) =>
  `${record.kind}:${record.id}`;

/**
 * Finds a record by name or reference to link; never
 * asks for an ID. The RecordPicker in a list popover: recent records under
 * "Recent" before anything is typed, an exact reference first.
 */
export function LinkPicker({
  linked,
  onPick,
  withLabel = false,
  open: openFromOutside,
  onOpenChange,
  anchorClassName,
}: {
  /**
   * Opened from elsewhere, where the picker is anchored: the Chat header
   * passes a box over the whole header, so the picker opens under it at its
   * end and never covers Expand or Close (CH-09).
   */
  anchorClassName?: string;
  linked: LinkedRecord[];
  onPick: (record: LinkedRecord) => void;
  /** New Chat shows the word beside the plus. */
  withLabel?: boolean;
  /**
   * Opened from elsewhere (the Chat actions menu): the picker then has no
   * button of its own and opens where it is placed.
   */
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}) {
  const client = useChatClient();
  const revision = useWorkspaceChange();
  const [ownOpen, setOwnOpen] = useState(false);
  const controlled = openFromOutside !== undefined;
  const open = openFromOutside ?? ownOpen;
  const setOpen = (next: boolean) =>
    controlled ? onOpenChange?.(next) : setOwnOpen(next);
  const exclude = linked.map(key);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      {controlled ? (
        <PopoverAnchor asChild>
          <span className={anchorClassName} />
        </PopoverAnchor>
      ) : (
        <PopoverTrigger asChild>
          {withLabel ? (
            <Button variant="ghost" size="xs" aria-label="Link a record">
              <Plus aria-hidden /> Link
            </Button>
          ) : (
            <IconButton label="Link a record">
              <Plus aria-hidden />
            </IconButton>
          )}
        </PopoverTrigger>
      )}
      <PopoverContent
        align={controlled ? "end" : "start"}
        variant="list"
        aria-label="Link a record"
      >
        <RecordPicker
          things="tickets, Documents, Plans and Projects"
          exclude={exclude}
          revision={revision}
          search={async (query) => {
            // The client puts a typed ticket reference first (chat CH-47).
            const foundRecords = await client.searchRecords(query);
            const records = foundRecords.filter(
              (record) => !isArchivedProjectRecord(record),
            );
            const archivedMatch =
              records.length === 0 &&
              foundRecords.find(isArchivedProjectRecord);
            return {
              groups: [
                {
                  ...(!query && { heading: "Recent" }),
                  records: records.map(
                    (record): PickRecord & { record: LinkedRecord } => ({
                      ...record,
                      key: key(record),
                      record,
                    }),
                  ),
                },
              ],
              ...(query &&
                archivedMatch && {
                  empty: (
                    <span className="text-xs">
                      {archivedProjectHint(archivedMatch.title)}
                    </span>
                  ),
                }),
            };
          }}
          onPick={({ record }) => {
            onPick(record);
            setOpen(false);
          }}
          empty={(query, hasMatches) =>
            hasMatches
              ? query
                ? "Everything with that name is already linked."
                : "Everything recent is already linked."
              : query
                ? "No record matches that name or reference."
                : "Type part of a name or a reference to find it."
          }
        />
      </PopoverContent>
    </Popover>
  );
}
