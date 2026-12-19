import { useFollow } from "./use-follow";
import { TicketAgentHeader } from "./TicketAgent";
import { formatDateTime, relativeDateTime } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import { Tooltip } from "@/components/ui/tooltip";
import {
  useContext,
  useEffect,
  useEffectEvent,
  useRef,
  useState,
  type RefObject,
} from "react";
import {
  Bell,
  ChevronDown,
  ChevronUp,
  Download,
  Eye,
  EyeOff,
  FileText,
  History,
  Link2,
  Maximize2,
  Minimize2,
  MoreHorizontal,
  X,
} from "lucide-react";
import { MainObjectHeaderControls } from "@/features/tabs/MainObjectWorkspace";
import { StatusIcon } from "./StatusIcon";
import { IconButton } from "@/components/ui/icon-button";
import {
  PaneHeader,
  ReturnCrumb,
  ShellLeading,
} from "@/components/ui/list-header";
import { CopyButton } from "@/components/ui/copy-button";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useCopy } from "@/components/ui/use-copy";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { PublishDialog } from "./PublishToSource";
import { useMarkdownExport } from "@/features/attachments/use-markdown-export";
import { ticketExportMarkdown } from "@/lib/api/portable-export";
import { TicketCommandContext } from "@/lib/ticket-command-actions";
import {
  ariaKeyShortcuts,
  matchesShortcut,
  shortcutLabel,
} from "@/lib/shortcuts";
import {
  usePublishTarget,
  usePublicationPreview,
} from "./use-publication-preview";
import { Duplicates } from "@/features/tickets/Duplicates";
import { RecordHistory } from "@/features/sync-review/RecordHistory";
import { SourceLink } from "@/features/tickets/SourceLink";
import {
  externalSource,
  sourceLocation,
  sourceReference,
} from "@/features/tickets/ticket-source";
import { useChatAboutTicket } from "@/features/chats/use-ticket-chats";
import { type Project, type Ticket } from "@/lib/api/client";
import type { TicketListPosition } from "./useTicketWorkspace";
import { useTicketTrash } from "./use-ticket-trash";
import {
  ChatAboutRow,
  CopyForAgentRow,
  CopyReferenceRow,
  OpenInGraphRow,
  PublishRow,
  TrashRow,
} from "./ticket-actions";
import { contextCommand } from "./ticket-actions-support";
import { useTicketChanged } from "./open-ticket";
import "./ticket-detail.css";
import "./ticket-header.css";

/**
 * The reference, list position, actions menu, and pane controls of a ticket.
 * It keeps one shape in every state: the position slot is reserved ("–" when
 * the ticket has no place in the list), Trash and Restore live in the menu and
 * the document's Trash notice, and outcomes go to the status line.
 */
export function TicketHeader({
  selected,
  ticket,
  embedded = false,
  expanded,
  peek = false,
  docked = false,
  onExpand,
  onReturn,
  onClose,
  onOpenGraph,
  position = null,
  outsideResults = false,
  onAdjacent,
  positionOnly = false,
  projects = [],
  returnLabel = "All tickets",
  backTo = returnLabel,
  scrolled = false,
  narrow = false,
  compact = narrow,
  headingId = "detail-heading",
  detailsOpen = false,
  detailsDocked = false,
  detailsId,
  detailsToggleRef,
  detailsAttention = false,
  onToggleDetails,
  tabsOpen = false,
  tabsRunningTerminal = false,
  onToggleTabs,
}: {
  /** DOM ID for this detail pane's heading so Open beside has its own aria-labelledby target. */
  headingId?: string;
  /** Embedded inside the Chat Artifact inspector: omit the duplicate close button. */
  embedded?: boolean;
  /** The name of the list the ticket was opened from, for the return crumb. */
  returnLabel?: string;
  /**
   * What the way back names where the ticket replaced a pane (narrow windows)
   * or filled the window: the list, the Flow or the Chat it was opened from.
   */
  backTo?: string;
  scrolled?: boolean;
  narrow?: boolean;
  /** At 480px or narrower, use the Back arrow and omit the scrolling title. */
  compact?: boolean;
  /** For the Project folder a Chat about the ticket is offered. */
  projects?: Project[];
  /** The selected ticket's place in the visible list, across pages. */
  position?: TicketListPosition | null;
  outsideResults?: boolean;
  /** Opens the ticket before (-1) or after (1) this one in the list. */
  onAdjacent?: (direction: 1 | -1) => void;
  /** Show the list position without Previous and Next (a ticket opened beside another). */
  positionOnly?: boolean;
  selected: string | null;
  ticket: Ticket | undefined;
  expanded: boolean;
  peek?: boolean;
  docked?: boolean;
  onExpand: () => void;
  onReturn: () => void;
  onClose: () => void;
  /** Opens the ticket's graph; without it the menu leaves the entry out. */
  onOpenGraph?: () => void;
  detailsOpen?: boolean | undefined;
  detailsDocked?: boolean | undefined;
  detailsId?: string | undefined;
  detailsToggleRef?: RefObject<HTMLButtonElement | null> | undefined;
  detailsAttention?: boolean | undefined;
  onToggleDetails?: (() => void) | undefined;
  tabsOpen?: boolean | undefined;
  tabsRunningTerminal?: boolean | undefined;
  onToggleTabs?: (() => void) | undefined;
}) {
  const now = useNow();
  const chatAbout = useChatAboutTicket(
    ticket,
    projects.find(
      (project) => project.id === ticket?.project_id && !project.archived,
    )?.path ?? null,
  );
  const target = usePublishTarget(ticket);
  const preview = usePublicationPreview(ticket, target);
  const [publishing, setPublishing] = useState(false);
  const { copy } = useCopy();
  const [duplicateOpen, setDuplicateOpen] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const actionsTrigger = useRef<HTMLButtonElement>(null);
  const afterMenuClose = useRef<(() => void) | null>(null);
  const openCommand = useContext(TicketCommandContext);
  const followReference = ticket && !ticket.trashed ? ticket.reference : null;
  const follow = useFollow(followReference, true);
  const openReminder = () => {
    if (followReference)
      openCommand?.(
        "Reminder",
        followReference,
        actionsTrigger.current ?? undefined,
      );
  };
  // H reminds only from the Inbox (see runHeaderShortcut): elsewhere the menu
  // row has no key, so a key beside it is never a promise the page breaks.
  const remindKey = returnLabel === "Inbox" && Boolean(openCommand);
  const runHeaderShortcut = useEffectEvent((event: KeyboardEvent) => {
    const target = event.target;
    const pane = actionsTrigger.current?.closest(".ticket-detail");
    if (
      event.defaultPrevented ||
      event.isComposing ||
      event.repeat ||
      !(target instanceof Element) ||
      !pane?.contains(target) ||
      pane.closest("[hidden], [inert]") ||
      target.closest(
        "input, textarea, select, [contenteditable]:not([contenteditable=false]), [role=textbox]",
      ) ||
      document.querySelector(
        "[role=dialog], [role=alertdialog], [role=menu], [role=listbox], [data-slot=popover-content]",
      )
    )
      return;
    if (matchesShortcut(event, "ticket-follow") && !follow.blocked) {
      event.preventDefault();
      void follow.toggle();
    } else if (remindKey && matchesShortcut(event, "ticket-reminder")) {
      event.preventDefault();
      openReminder();
    }
  });
  useEffect(() => {
    if (!followReference) return;
    const onKey = (event: KeyboardEvent) => runHeaderShortcut(event);
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [followReference]);
  /** A dialog opened from the menu hands focus back to the menu's trigger. */
  const returnToActions = () =>
    window.requestAnimationFrame(() => {
      const active = document.activeElement;
      if (!active || active === document.body || !active.isConnected)
        actionsTrigger.current?.focus();
    });
  const exporter = useMarkdownExport(
    { kind: "ticket", reference: ticket?.reference ?? "" },
    actionsTrigger,
  );
  const previousLabel =
    returnLabel === "Inbox" ? "Previous entry" : "Previous ticket";
  const nextLabel = returnLabel === "Inbox" ? "Next entry" : "Next ticket";
  // Previous/Next replace the ticket (and, at a page edge, the page), which
  // remounts this group. Remember which one the keyboard used and give it focus
  // back; at the end of the list that button is disabled, so focus moves to its
  // twin, or to the reference, never nowhere.
  const listPosition = useRef<HTMLDivElement>(null);
  const adjacentFocus = useRef<{
    direction: -1 | 1;
    from: string | null;
  } | null>(null);
  useEffect(() => {
    const wanted = adjacentFocus.current;
    // Wait for the neighboring ticket to be the loaded, selected one.
    if (!wanted || !ticket || selected === wanted.from) return;
    adjacentFocus.current = null;
    const button = (label: string) =>
      listPosition.current?.querySelector<HTMLButtonElement>(
        `button[aria-label="${label}"]:not(:disabled)`,
      );
    const next =
      wanted.direction === -1
        ? (button(previousLabel) ?? button(nextLabel))
        : (button(nextLabel) ?? button(previousLabel));
    if (next) next.focus();
    else document.getElementById(headingId)?.focus();
  }, [selected, ticket, position, previousLabel, nextLabel, headingId]);
  const statusLine = useStatusLine();
  const changed = useTicketChanged();
  const trash = useTicketTrash(changed);
  // An export that fails says so in the status line, like the menu's copies.
  const exportError = exporter.error;
  useEffect(() => {
    if (!exportError) return;
    statusLine.show({
      tone: "error",
      message: `${exportError.title}. ${exportError.sentence}`,
    });
  }, [exportError, statusLine]);
  /** A menu copy: the menu closes, so the status line says what happened. */
  async function copyFromMenu(label: string, text: string | Promise<string>) {
    const done = await copy(label, text);
    statusLine.show(
      done
        ? { message: `Copied ${label.toLowerCase()}` }
        : {
            tone: "error",
            message: `Couldn't copy the ${label.toLowerCase()}. Select it and copy it instead.`,
          },
    );
  }
  const group = position?.statusGroup ?? position;
  const groupStatus =
    returnLabel === "Inbox"
      ? null
      : (position?.statusGroup?.status ?? ticket?.status);
  const positionText = group
    ? `${group.index} of ${group.total}${groupStatus ? ` ${groupStatus.toLowerCase()}` : ""}`
    : "–";
  const positionReason = position
    ? undefined
    : outsideResults
      ? "Not in the current results"
      : "No position in the current list";
  // Design v4: a ticket opened on its own (from a Chat, a link or a list of
  // one) has no pager; a real list keeps Previous, Next and its position.
  const showPosition =
    (Boolean(onAdjacent) || positionOnly) &&
    !(
      onToggleDetails !== undefined &&
      ((position !== null && position.total <= 1) || backTo !== returnLabel)
    );
  const sourceURL = ticket?.source?.url;
  const agentCommand = contextCommand(ticket?.reference ?? "");
  const owner = ticket ? externalSource(ticket) : null;
  const issueReference = owner ? sourceReference(owner) : null;
  return (
    <>
      <PaneHeader
        title={selected ?? "Ticket details"}
        hideTitle
        variant="ticket"
        leading={
          <div
            className="detail-title-group"
            data-ticket-standalone={expanded || peek || undefined}
          >
            {selected && <ShellLeading navOnly />}

            {selected && peek && (
              <ReturnCrumb
                origin="Board"
                onReturn={onClose}
                iconOnly={compact}
              />
            )}
            {selected && expanded && !peek && (
              // The place it came from, by name (P14), not a hard-coded "All tickets".
              // Design v4 names the control "Back"; its accessible name and
              // tooltip still say where it goes.
              <ReturnCrumb
                origin="Back"
                label={`Back to ${backTo}`}
                separator={false}
                onReturn={onReturn}
                iconOnly={compact}
              />
            )}
            {selected && !expanded && !docked && !peek && (
              // Shown only where the ticket replaced a pane (styles.css): names
              // the list or origin the ticket belongs to ("← web-app / T-BI1").
              <span className="return-to-list">
                <ReturnCrumb
                  origin={backTo}
                  onReturn={onReturn}
                  iconOnly={compact}
                />
              </span>
            )}
            <div className="ticket-header-reference">
              <h2
                id={headingId}
                tabIndex={-1}
                className={selected ? "detail-reference" : "sr-only"}
              >
                {selected ?? "Ticket details"}
              </h2>
              {selected && (
                <span data-ticket-reference-copy="">
                  <CopyButton
                    label="Copy reference"
                    text={selected}
                    shortcutId="ticket-copy-reference"
                  />
                </span>
              )}
            </div>
            {scrolled && ticket && !compact && (
              <Tooltip content={ticket.title} overflowOnly>
                <span className="ticket-header-title">{ticket.title}</span>
              </Tooltip>
            )}
            {selected && <TicketAgentHeader reference={selected} />}
            {owner && issueReference && (
              <SourceLink
                url={owner.url}
                className="header-source-link"
                aria-label={`Open on ${owner.provider_name}: ${sourceLocation(owner)}`}
                title={sourceLocation(owner)}
              >
                {issueReference.place && (
                  <>
                    <span className="header-source-place">
                      {issueReference.place}
                    </span>{" "}
                  </>
                )}
                <span
                  className={
                    issueReference.place
                      ? "source-number"
                      : "header-source-place"
                  }
                >
                  {issueReference.label}
                </span>
              </SourceLink>
            )}
          </div>
        }
        actions={
          <>
            {selected && (
              <div className="ticket-personal-actions">
                {ticket && showPosition && (
                  <div
                    ref={listPosition}
                    className="list-position"
                    role="group"
                    aria-label="Position in the list"
                  >
                    <Tooltip content={positionReason ?? positionText}>
                      <span
                        className="list-position-text"
                        tabIndex={positionReason ? 0 : undefined}
                        aria-label={positionReason}
                      >
                        {group ? (
                          <>
                            <span
                              className="ticket-position-count"
                              aria-hidden="true"
                            >
                              {group.index} / {group.total}
                            </span>
                            <span className="sr-only">{positionText}</span>
                          </>
                        ) : (
                          "–"
                        )}
                      </span>
                    </Tooltip>
                    {onAdjacent && (
                      <>
                        <IconButton
                          label={previousLabel}
                          shortcut="K"
                          aria-keyshortcuts="K"
                          disabled={!position || position.index <= 1}
                          onClick={() => {
                            adjacentFocus.current = {
                              direction: -1,
                              from: selected,
                            };
                            onAdjacent(-1);
                          }}
                        >
                          <ChevronUp />
                        </IconButton>
                        <IconButton
                          label={nextLabel}
                          shortcut="J"
                          aria-keyshortcuts="J"
                          disabled={
                            !position || position.index >= position.total
                          }
                          onClick={() => {
                            adjacentFocus.current = {
                              direction: 1,
                              from: selected,
                            };
                            onAdjacent(1);
                          }}
                        >
                          <ChevronDown />
                        </IconButton>
                      </>
                    )}
                  </div>
                )}
                {ticket && showPosition && !compact && (
                  <span className="ticket-header-divider" aria-hidden="true" />
                )}
                {ticket && !ticket.trashed && (
                  <IconButton
                    size="icon-compact"
                    label={follow.following ? "Unfollow" : "Follow"}
                    aria-pressed={follow.following}
                    shortcut={shortcutLabel("ticket-follow")}
                    aria-keyshortcuts={ariaKeyShortcuts("ticket-follow")}
                    disabled={follow.blocked}
                    onClick={() => void follow.toggle()}
                  >
                    {follow.following ? (
                      <EyeOff aria-hidden="true" />
                    ) : (
                      <Eye aria-hidden="true" />
                    )}
                  </IconButton>
                )}
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <IconButton
                      size="icon-compact"
                      ref={actionsTrigger}
                      label="Ticket actions"
                      disabled={Boolean(ticket) && trash.pending}
                    >
                      <MoreHorizontal />
                    </IconButton>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent
                    align="end"
                    className={
                      ticket
                        ? "w-64 max-w-(--radix-dropdown-menu-content-available-width)"
                        : undefined
                    }
                    onCloseAutoFocus={(event) => {
                      const run = afterMenuClose.current;
                      if (run) {
                        afterMenuClose.current = null;
                        event.preventDefault();
                        run();
                      }
                    }}
                  >
                    {ticket && (
                      <>
                        {ticket.updated_at && (
                          <DropdownMenuLabel>
                            <Tooltip
                              content={formatDateTime(ticket.updated_at)}
                            >
                              <time dateTime={ticket.updated_at}>
                                Updated{" "}
                                {relativeDateTime(ticket.updated_at, now)}
                              </time>
                            </Tooltip>
                          </DropdownMenuLabel>
                        )}
                        {narrow && showPosition && (
                          <DropdownMenuLabel aria-label={positionReason}>
                            {positionText}
                            {positionReason && <> · {positionReason}</>}
                          </DropdownMenuLabel>
                        )}
                        <DropdownMenuGroup>
                          <CopyReferenceRow
                            onSelect={() =>
                              void copyFromMenu("Reference", ticket.reference)
                            }
                          />
                          {sourceURL && (
                            <DropdownMenuItem
                              onSelect={() =>
                                void copyFromMenu("Link", sourceURL)
                              }
                            >
                              <Link2 aria-hidden="true" />
                              Copy link
                            </DropdownMenuItem>
                          )}
                          <DropdownMenuItem
                            onSelect={() =>
                              void copyFromMenu(
                                "Markdown",
                                ticketExportMarkdown(ticket.reference),
                              )
                            }
                          >
                            <FileText aria-hidden="true" />
                            Copy as Markdown
                          </DropdownMenuItem>
                          <CopyForAgentRow
                            command={agentCommand}
                            onSelect={() =>
                              void copyFromMenu("Context command", agentCommand)
                            }
                          />
                        </DropdownMenuGroup>
                        <DropdownMenuSeparator />
                        {(!ticket.trashed || Boolean(chatAbout)) && (
                          <>
                            <DropdownMenuGroup>
                              {!ticket.trashed && (
                                <>
                                  <DropdownMenuItem
                                    className="items-start"
                                    aria-label={
                                      follow.following ? "Unfollow" : "Follow"
                                    }
                                    aria-keyshortcuts={ariaKeyShortcuts(
                                      "ticket-follow",
                                    )}
                                    aria-description="Updates and approvals reach your Inbox"
                                    disabled={follow.blocked}
                                    onSelect={() => void follow.toggle()}
                                  >
                                    {follow.following ? (
                                      <EyeOff aria-hidden="true" />
                                    ) : (
                                      <Eye aria-hidden="true" />
                                    )}
                                    <span className="flex min-w-0 flex-col">
                                      {follow.following ? "Unfollow" : "Follow"}
                                      <span className="text-xs/4 text-muted-foreground">
                                        Updates and approvals reach your Inbox
                                      </span>
                                    </span>
                                    <DropdownMenuShortcut>
                                      {shortcutLabel("ticket-follow")}
                                    </DropdownMenuShortcut>
                                  </DropdownMenuItem>
                                  <DropdownMenuItem
                                    aria-label="Remind me…"
                                    aria-keyshortcuts={
                                      remindKey
                                        ? ariaKeyShortcuts("ticket-reminder")
                                        : undefined
                                    }
                                    onSelect={openReminder}
                                  >
                                    <Bell aria-hidden="true" />
                                    Remind me…
                                    {remindKey && (
                                      <DropdownMenuShortcut>
                                        {shortcutLabel("ticket-reminder")}
                                      </DropdownMenuShortcut>
                                    )}
                                  </DropdownMenuItem>
                                </>
                              )}
                              {chatAbout && (
                                <ChatAboutRow onSelect={chatAbout} />
                              )}
                            </DropdownMenuGroup>
                            <DropdownMenuSeparator />
                          </>
                        )}
                        <DropdownMenuGroup>
                          {!ticket.trashed && onOpenGraph && (
                            <OpenInGraphRow onSelect={onOpenGraph} />
                          )}
                          <DropdownMenuItem
                            onSelect={() => setHistoryOpen(true)}
                          >
                            <History aria-hidden="true" />
                            History…
                          </DropdownMenuItem>
                          <DropdownMenuItem
                            disabled={exporter.busy}
                            onSelect={() => void exporter.run()}
                          >
                            <Download aria-hidden="true" />
                            Export Markdown with files…
                          </DropdownMenuItem>
                          {/* Only once a source that publishes is set up: without one
                    there is nothing to publish to, so nothing is offered. */}
                          {!ticket.source && target && (
                            <PublishRow
                              providerName={
                                preview?.provider_name ?? target.name
                              }
                              preview={preview}
                              onSelect={() => setPublishing(true)}
                            />
                          )}
                          {!ticket.trashed && (
                            <DropdownMenuItem
                              onSelect={() => setDuplicateOpen(true)}
                            >
                              <StatusIcon
                                status="Duplicate"
                                decorative
                                size={14}
                              />
                              Mark as duplicate…
                            </DropdownMenuItem>
                          )}
                        </DropdownMenuGroup>
                        <DropdownMenuSeparator />
                      </>
                    )}
                    <DropdownMenuGroup>
                      {expanded ? (
                        <DropdownMenuItem
                          onSelect={() => {
                            afterMenuClose.current = () => {};
                            onReturn();
                          }}
                        >
                          <Minimize2 aria-hidden="true" />
                          Show beside the list
                        </DropdownMenuItem>
                      ) : (
                        <DropdownMenuItem
                          onSelect={() => {
                            afterMenuClose.current = () => {
                              document.getElementById(headingId)?.focus();
                            };
                            onExpand();
                          }}
                        >
                          <Maximize2 aria-hidden="true" />
                          Expand ticket
                        </DropdownMenuItem>
                      )}
                      {!embedded && (
                        <DropdownMenuItem
                          aria-keyshortcuts="Escape"
                          onSelect={() => {
                            afterMenuClose.current = () => {};
                            onClose();
                          }}
                        >
                          <X aria-hidden="true" />
                          Close ticket details
                          <DropdownMenuShortcut>Esc</DropdownMenuShortcut>
                        </DropdownMenuItem>
                      )}
                    </DropdownMenuGroup>
                    {ticket && (
                      <>
                        <DropdownMenuSeparator />
                        <DropdownMenuGroup>
                          <TrashRow
                            trashed={ticket.trashed}
                            onSelect={() =>
                              void trash.setTrashed(
                                ticket.reference,
                                !ticket.trashed,
                                { title: ticket.title },
                              )
                            }
                          />
                        </DropdownMenuGroup>
                      </>
                    )}
                  </DropdownMenuContent>
                </DropdownMenu>
                {ticket && exporter.ui}
                {selected && !embedded && onToggleDetails && onToggleTabs && (
                  <MainObjectHeaderControls
                    detailsLabel="Ticket details"
                    detailsOpen={detailsOpen}
                    detailsDocked={detailsDocked}
                    detailsId={detailsId}
                    detailsToggleRef={detailsToggleRef}
                    detailsAttention={detailsAttention}
                    onToggleDetails={onToggleDetails}
                    tabsOpen={tabsOpen}
                    tabsRunningTerminal={tabsRunningTerminal}
                    onToggleTabs={onToggleTabs}
                  />
                )}
              </div>
            )}
          </>
        }
      />
      {ticket && publishing && target && (
        <PublishDialog
          ticket={ticket}
          provider={target.provider}
          refresh={changed}
          onOpenChange={(open) => {
            setPublishing(open);
            if (!open) returnToActions();
          }}
        />
      )}
      {ticket && historyOpen && (
        <RecordHistory
          kind="ticket"
          id={ticket.id}
          subtitle={`${ticket.reference} · ${ticket.title}`}
          onClose={() => {
            setHistoryOpen(false);
            returnToActions();
          }}
          onRestored={() => void changed()}
        />
      )}
      {ticket && duplicateOpen && (
        <Duplicates
          ticket={ticket}
          refresh={changed}
          open
          onOpenChange={setDuplicateOpen}
          title={`Mark ${ticket.reference} as a duplicate`}
          description={`${ticket.reference} keeps its description and history and becomes Duplicate. Review what points at it.`}
          returnFocus={actionsTrigger}
        />
      )}
    </>
  );
}
