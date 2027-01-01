import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import { tagVocabularyForCollection } from "@/lib/api/ticket-tag-groups";
import "./bulk-controls.css";
import { useEffect, useRef, useState } from "react";
import {
  Check,
  CheckSquare,
  ChevronDown,
  Circle,
  Folder,
  Layers,
  ListChecks,
  MoreHorizontal,
  Shapes,
  Tag,
  Unlink,
  X,
} from "@/lib/icons";
import { m } from "motion/react";
import { CrossfadeText, Presence } from "@/components/ui/motion";
import {
  blur,
  enterTransition,
  exitTransition,
  spring,
} from "@/lib/motion-tokens";
import { Tooltip } from "@/components/ui/tooltip";
import { Button } from "@/components/ui/button";
import { FailureDetails } from "@/components/ui/failure-alert";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { IconButton } from "@/components/ui/icon-button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";
import { LazyBulkTagDialog } from "@/features/tickets/LazyPickers";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { bulkStatusOptions } from "./bulk-status-options";
import { useWorkspaceStatusColumns } from "./workspace-statuses";
import {
  useSelectedTickets,
  type BulkEdit,
} from "@/features/tickets/useBulkEdit";
import type { TicketWorkspace } from "@/features/tickets/useTicketWorkspace";
import type { BrowseTicket } from "@/lib/api/client";
import { describeFailure } from "@/lib/api/describe-failure";
import { skip, ticketTagVocabularyRead, useRead } from "@/lib/workspace-reads";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import {
  ticketTypeChoices,
  bulkTicketTypeMessage,
} from "./ticket-type-choices";
import { useStatusLine } from "@/components/ui/use-status-line";

/** The bar rises 12px from a soft blur, and sinks and fades faster on leaving. */
const BAR_RISE = 12;
function barMotion() {
  return {
    initial: {
      opacity: 0,
      y: BAR_RISE,
      filter: `blur(${blur("in")}px)`,
    },
    animate: {
      opacity: 1,
      y: 0,
      filter: "blur(0px)",
      transition: { default: enterTransition(), y: spring("smooth") },
    },
    exit: {
      opacity: 0,
      y: BAR_RISE,
      filter: `blur(${blur("out")}px)`,
      transition: exitTransition(),
    },
  };
}

const tickets = (count: number) =>
  `${count} ${count === 1 ? "ticket" : "tickets"}`;

/**
 * The bulk action bar (S4): it floats 8px above the bottom of the list, on the
 * popover surface with the menu shadow, so the rows never move. "3 selected ·
 * Status · Project · Plan · Tags · More · ×". More holds selection actions. Its outcome takes the same
 * place in the pane's status line: "Set 3 tickets to Done", or the failure
 * with Retry; focus goes back to the list. Nothing shows at zero selected.
 */
export function BulkControls({
  bulk,
  visible,
  total,
  matchingReferences,
  projects,
  plans,
}: {
  bulk: BulkEdit;
  /**
   * Tickets currently listed, for Select all. They stand in for the Status and
   * Plan counts until the selection's own read answers.
   */
  visible: BrowseTicket[];
  /** Every ticket the search and filters match, listed or not. */
  total: number;
  /** Reads every matching reference, for "Select all 59 matching". */
  matchingReferences: () => Promise<string[]>;
  projects: TicketWorkspace["projects"];
  plans: TicketWorkspace["plans"];
}) {
  const [tagMode, setTagMode] = useState<"add" | "remove" | null>(null);
  const [tagDialogMounted, setTagDialogMounted] = useState(false);
  const openTagDialog = (mode: "add" | "remove") => {
    setTagDialogMounted(true);
    setTagMode(mode);
  };
  const { pending, failure, notice, noticeUndo, selection } = bulk;
  const statusLine = useStatusLine();
  const count = selection.length;
  const types = useWorkflowSetup(count > 0).value?.ticket_types ?? [];
  const { value: sharedVocabulary } = useRead(
    ticketTagVocabularyRead,
    count > 0 ? null : skip,
  );
  const vocabulary = tagVocabularyForCollection(sharedVocabulary, "tickets");
  // The bar stays drawn while it sinks away after the last ticket is cleared.
  const [leaving, setLeaving] = useState(false);
  const [hadSelection, setHadSelection] = useState(count > 0);
  if (count > 0 !== hadSelection) {
    setHadSelection(count > 0);
    setLeaving(count === 0);
  }
  // The menu that started a change is disabled, then gone, while it applies.
  // Say where focus goes next: Retry after a failure, the list heading after
  // success (the status line announces the outcome).
  const retry = useRef(bulk.retry);
  useEffect(() => {
    retry.current = bulk.retry;
  });
  useEffect(() => {
    if (!notice) return;
    statusLine.show({
      message: notice,
      ...(noticeUndo && { undo: noticeUndo(statusLine) }),
    });
    // Back to the list, at its tab stop, never to a ringed heading (B-03).
    (
      document.querySelector<HTMLElement>('.ticket-row[tabindex="0"]') ??
      document.getElementById("tickets-heading")
    )?.focus({ preventScroll: true });
  }, [notice, noticeUndo, statusLine]);
  // Esc clears the selection, unless a menu, dialog or text field has it.
  useEffect(() => {
    if (count === 0 || pending) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (event.isComposing) return;
      const target = event.target;
      if (
        target instanceof HTMLElement &&
        (target.isContentEditable ||
          target.closest(
            'input:not([type="checkbox"]), textarea, select, [role=combobox]',
          ))
      )
        return;
      if (document.querySelector('[role="menu"], [role="dialog"]')) return;
      bulk.clearSelection();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [count, pending, bulk]);
  // Every selected ticket as last read, listed or not; a listed one stands in
  // until the read of this selection answers.
  const asRead = useSelectedTickets(selection);
  const listed = new Map(visible.map((ticket) => [ticket.reference, ticket]));
  const selectedTickets = selection.flatMap((reference) => {
    const ticket = asRead?.[reference] ?? listed.get(reference);
    return ticket ? [ticket] : [];
  });
  const workflows = useWorkflowSetup(
    selectedTickets.some((ticket) => ticket.ticket_type),
  ).value?.workflows;
  const statuses = bulkStatusOptions(
    selectedTickets,
    count,
    projects,
    useWorkspaceStatusColumns(),
    workflows,
  );
  const activePlans = plans.filter((item) => !item.archived);
  const inPlan = (id: string) =>
    selectedTickets.filter((ticket) => ticket.plan_id === id).length;
  const canSelectMore = visible.some(
    (ticket) => !selection.includes(ticket.reference),
  );
  // After the whole listed page, the rest of the result (list B-02).
  const canSelectMatching = !canSelectMore && total > selection.length;
  const [selecting, setSelecting] = useState(false);
  const [trackedSelection, setTrackedSelection] = useState(selection);
  const [trackedFailure, setTrackedFailure] = useState(failure);
  if (trackedSelection !== selection || trackedFailure !== failure) {
    setTrackedSelection(selection);
    setTrackedFailure(failure);
    if (selecting) setSelecting(false);
  }
  const matchingRequest = useRef(0);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      matchingRequest.current += 1;
    };
  }, []);
  async function selectMatching() {
    const requestId = ++matchingRequest.current;
    const stillCurrent = bulk.captureSelectionGuard();
    setSelecting(true);
    try {
      const references = await matchingReferences();
      if (
        !mounted.current ||
        matchingRequest.current !== requestId ||
        !stillCurrent()
      )
        return;
      bulk.selectAll(references);
    } catch (reason) {
      if (
        !mounted.current ||
        matchingRequest.current !== requestId ||
        !stillCurrent()
      )
        return;
      statusLine.show({
        tone: "error",
        message: `Couldn't select every matching ticket. ${describeFailure(reason, "select tickets").sentence}`,
      });
    } finally {
      if (mounted.current && matchingRequest.current === requestId)
        setSelecting(false);
    }
  }
  const organize = (
    change: Parameters<BulkEdit["applyOrganization"]>[0],
    summary: string,
  ) => void bulk.applyOrganization(change, summary);

  return (
    <div
      id="bulk-controls"
      tabIndex={-1}
      className="bulk-controls"
      role="region"
      aria-label="Bulk edit"
      // Mounted while an outcome is still being posted; drawn only with a
      // selection, and while the bar sinks away.
      hidden={count === 0 && !pending && !(leaving && !failure)}
    >
      {failure ? (
        <Alert tone="error" size="compact" presentation="floating">
          <span className="bulk-count">{count} selected</span>
          <AlertDescription className="min-w-0 flex-1">
            {failure.description.title}. {failure.description.sentence}
          </AlertDescription>
          {failure.retryable && (
            <Button
              variant="ghost"
              size="compact"
              autoFocus
              onClick={() => void retry.current()}
            >
              Retry
            </Button>
          )}
          <FailureDetails
            variant="popover"
            details={failure.description.details}
          />
          <IconButton
            label="Clear selection"
            size="icon-compact"
            shortcut="Esc"
            autoFocus={!failure.retryable}
            onClick={bulk.clearSelection}
          >
            <X />
          </IconButton>
        </Alert>
      ) : (
        <Presence initial={false} onExitComplete={() => setLeaving(false)}>
          {count > 0 && (
            <m.div key="bar" className="bulk-bar" {...barMotion()}>
              <span className="bulk-count" aria-live="polite">
                <CrossfadeText>
                  {pending ? "Applying…" : `${count} selected`}
                </CrossfadeText>
              </span>
              <span
                data-slot="bar-divider"
                className="bulk-divider"
                aria-hidden="true"
              />
              <DropdownMenu>
                <Tooltip content="Status of selected tickets">
                  <DropdownMenuTrigger asChild>
                    <Button
                      variant="ghost"
                      size="compact-responsive"
                      disabled={pending}
                      aria-label="Status of selected tickets"
                    >
                      <Circle aria-hidden="true" />
                      <span className="bulk-control-label">Status</span>
                      <ChevronDown
                        data-icon="inline-end"
                        className="bulk-control-chevron"
                      />
                    </Button>
                  </DropdownMenuTrigger>
                </Tooltip>
                <DropdownMenuContent align="start" side="top">
                  <DropdownMenuLabel>
                    Set status for {tickets(count)}
                  </DropdownMenuLabel>
                  {statuses.choices.map((choice) => {
                    const here = statuses.having(choice);
                    const all = here === count;
                    return (
                      <DropdownMenuItem
                        key={choice.id}
                        onSelect={() =>
                          void bulk.applyStatus(
                            choice.kind,
                            `Set ${tickets(count)} to ${choice.name}`,
                            ...statuses.write(choice),
                          )
                        }
                      >
                        <StatusIcon status={choice.kind} decorative />
                        {choice.name}
                        {/* A check when every selected ticket has it; otherwise
                        how many do (list B-04). */}
                        {here > 0 && !all && (
                          <span className="bulk-menu-count">
                            {here} of {count}
                          </span>
                        )}
                        {all && (
                          <Check
                            className="bulk-status-check"
                            aria-hidden="true"
                          />
                        )}
                      </DropdownMenuItem>
                    );
                  })}
                  <DropdownMenuSeparator />
                  <p className="bulk-menu-caption">
                    Duplicate is set from a ticket’s review.
                  </p>
                </DropdownMenuContent>
              </DropdownMenu>
              {types.length > 0 && (
                <DropdownMenu>
                  <Tooltip content="Type of selected tickets">
                    <DropdownMenuTrigger asChild>
                      <Button
                        variant="ghost"
                        size="compact-responsive"
                        disabled={pending}
                        aria-label="Type of selected tickets"
                      >
                        <Shapes aria-hidden="true" />
                        <span className="bulk-control-label">Type</span>
                      </Button>
                    </DropdownMenuTrigger>
                  </Tooltip>
                  <DropdownMenuContent align="start" side="top">
                    <DropdownMenuLabel>
                      Set type for {tickets(count)}
                    </DropdownMenuLabel>
                    {ticketTypeChoices(types).map((choice) => (
                      <DropdownMenuItem
                        key={choice.value}
                        onSelect={() =>
                          void bulk.applyType(
                            choice.value || null,
                            bulkTicketTypeMessage(count, choice),
                          )
                        }
                      >
                        {choice.icon}
                        {choice.label}
                      </DropdownMenuItem>
                    ))}
                  </DropdownMenuContent>
                </DropdownMenu>
              )}
              <DropdownMenu>
                <Tooltip content="Project of selected tickets">
                  <DropdownMenuTrigger asChild>
                    <Button
                      variant="ghost"
                      size="compact-responsive"
                      disabled={pending}
                      aria-label="Project of selected tickets"
                    >
                      <Folder aria-hidden="true" />
                      <span className="bulk-control-label">Project</span>
                    </Button>
                  </DropdownMenuTrigger>
                </Tooltip>
                <DropdownMenuContent align="start" side="top">
                  {projects
                    .filter((project) => !project.archived)
                    .map((project) => (
                      <DropdownMenuItem
                        key={project.id}
                        onSelect={() =>
                          organize(
                            { project_id: project.id },
                            `Moved ${tickets(count)} to ${project.name}`,
                          )
                        }
                      >
                        <Folder aria-hidden="true" />
                        {project.name}
                      </DropdownMenuItem>
                    ))}
                  {projects.some((project) => !project.archived) && (
                    <DropdownMenuSeparator />
                  )}
                  <DropdownMenuItem
                    onSelect={() =>
                      organize(
                        { project_id: null },
                        `Removed ${tickets(count)} from their project`,
                      )
                    }
                  >
                    <X aria-hidden="true" />
                    No project
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
              <DropdownMenu>
                <Tooltip content="Plan of selected tickets">
                  <DropdownMenuTrigger asChild>
                    <Button
                      variant="ghost"
                      size="compact-responsive"
                      disabled={pending}
                      aria-label="Plan of selected tickets"
                    >
                      <Layers aria-hidden="true" />
                      <span className="bulk-control-label">Plan</span>
                    </Button>
                  </DropdownMenuTrigger>
                </Tooltip>
                <DropdownMenuContent align="start" side="top">
                  {activePlans.map((item) => (
                    <DropdownMenuItem
                      key={item.id}
                      onSelect={() =>
                        organize(
                          { plan_id: item.id },
                          `Added ${tickets(count)} to ${item.name}`,
                        )
                      }
                    >
                      <Layers aria-hidden="true" />
                      {item.name}{" "}
                      <span className="bulk-menu-count">
                        {inPlan(item.id)} of {count}
                      </span>
                    </DropdownMenuItem>
                  ))}
                  {activePlans.length > 0 && <DropdownMenuSeparator />}
                  <DropdownMenuItem
                    onSelect={() =>
                      organize(
                        { plan_id: null },
                        `Removed ${tickets(count)} from their Plan`,
                      )
                    }
                  >
                    <X aria-hidden="true" />
                    Remove from Plan
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
              <DropdownMenu>
                <Tooltip content="Tags of selected tickets">
                  <DropdownMenuTrigger asChild>
                    <Button
                      variant="ghost"
                      size="compact-responsive"
                      disabled={pending}
                      aria-label="Tags of selected tickets"
                    >
                      <Tag aria-hidden="true" />
                      <span className="bulk-control-label">Tags</span>
                    </Button>
                  </DropdownMenuTrigger>
                </Tooltip>
                <DropdownMenuContent align="start" side="top">
                  <DropdownMenuItem onSelect={() => openTagDialog("add")}>
                    <Tag aria-hidden="true" />
                    Add tag…
                  </DropdownMenuItem>
                  <DropdownMenuItem onSelect={() => openTagDialog("remove")}>
                    <X aria-hidden="true" />
                    Remove tag…
                  </DropdownMenuItem>
                  {vocabulary && vocabulary.groups.length > 0 && (
                    <DropdownMenuSeparator />
                  )}
                  {vocabulary?.groups.map((group) => {
                    const groupTags = vocabulary.tags.filter(
                      (tag) =>
                        tag.group_id === group.id && !tag.converted_to_type,
                    );
                    return (
                      <DropdownMenuSub key={group.id}>
                        <DropdownMenuSubTrigger>
                          <Shapes aria-hidden="true" />
                          {group.name}
                        </DropdownMenuSubTrigger>
                        <DropdownMenuSubContent>
                          {groupTags.map((tag) => (
                            <DropdownMenuItem
                              key={tag.id}
                              onSelect={() =>
                                organize(
                                  {
                                    set_tag_group: {
                                      group_id: group.id,
                                      tag_id: tag.id,
                                    },
                                  },
                                  `Set ${group.name} to ${tag.name} on ${tickets(count)}`,
                                )
                              }
                            >
                              <Tag aria-hidden="true" />
                              {tag.name}
                            </DropdownMenuItem>
                          ))}
                          {groupTags.length > 0 && <DropdownMenuSeparator />}
                          <DropdownMenuItem
                            onSelect={() =>
                              organize(
                                {
                                  set_tag_group: {
                                    group_id: group.id,
                                    tag_id: null,
                                  },
                                },
                                `Cleared ${group.name} on ${tickets(count)}`,
                              )
                            }
                          >
                            <X aria-hidden="true" />
                            No {group.name.toLowerCase()}
                          </DropdownMenuItem>
                        </DropdownMenuSubContent>
                      </DropdownMenuSub>
                    );
                  })}
                </DropdownMenuContent>
              </DropdownMenu>
              <DropdownMenu>
                <Tooltip content="More selected ticket actions">
                  <DropdownMenuTrigger asChild>
                    <Button
                      variant="ghost"
                      size="compact-responsive"
                      disabled={pending}
                      aria-label="More selected ticket actions"
                    >
                      <MoreHorizontal aria-hidden="true" />
                      <span className="bulk-control-label">More</span>
                    </Button>
                  </DropdownMenuTrigger>
                </Tooltip>
                <DropdownMenuContent align="end" side="top">
                  {canSelectMore && (
                    <DropdownMenuItem
                      aria-keyshortcuts={ariaKeyShortcuts("list-select-all")}
                      disabled={pending}
                      onSelect={() =>
                        bulk.selectAll(
                          visible.map((ticket) => ticket.reference),
                        )
                      }
                    >
                      <CheckSquare aria-hidden="true" />
                      Select all {visible.length}
                      <DropdownMenuShortcut>
                        {shortcutLabel("list-select-all")}
                      </DropdownMenuShortcut>
                    </DropdownMenuItem>
                  )}
                  {canSelectMatching && (
                    <DropdownMenuItem
                      disabled={pending || selecting}
                      onSelect={() => void selectMatching()}
                    >
                      <ListChecks aria-hidden="true" />
                      Select all {total} matching
                    </DropdownMenuItem>
                  )}
                  {(canSelectMore || canSelectMatching) && (
                    <DropdownMenuSeparator />
                  )}
                  <DropdownMenuItem
                    onSelect={() =>
                      organize(
                        { project_id: null },
                        `Removed ${tickets(count)} from their project`,
                      )
                    }
                  >
                    <Folder aria-hidden="true" />
                    No project
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    aria-label="Clear selection"
                    aria-keyshortcuts={ariaKeyShortcuts("list-clear-selection")}
                    onSelect={bulk.clearSelection}
                  >
                    <X aria-hidden="true" />
                    Clear selection
                    <DropdownMenuShortcut>
                      {shortcutLabel("list-clear-selection")}
                    </DropdownMenuShortcut>
                  </DropdownMenuItem>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    variant="destructive"
                    onSelect={() =>
                      organize(
                        { plan_id: null },
                        `Removed ${tickets(count)} from their Plan`,
                      )
                    }
                  >
                    <Unlink aria-hidden="true" />
                    Remove from Plan
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
              <span
                data-slot="bar-divider"
                className="bulk-divider"
                aria-hidden="true"
              />
              <IconButton
                label="Clear selection"
                size="icon-compact"
                shortcut="Esc"
                aria-keyshortcuts="Escape"
                disabled={pending}
                onClick={bulk.clearSelection}
              >
                <X aria-hidden="true" />
              </IconButton>
            </m.div>
          )}
        </Presence>
      )}
      {pending && (
        <p className="sr-only" role="status">
          Applying…
        </p>
      )}
      {tagDialogMounted && (
        <LazyBulkTagDialog
          open={tagMode !== null}
          onOpenChange={(open) => !open && setTagMode(null)}
          onExitComplete={() => setTagDialogMounted(false)}
          count={count}
          mode={tagMode ?? "add"}
          onApply={(mode, tag) =>
            organize(
              mode === "add" ? { add_tags: [tag] } : { remove_tags: [tag] },
              mode === "add"
                ? `Added tag “${tag}” to ${tickets(count)}`
                : `Removed tag “${tag}” from ${tickets(count)}`,
            )
          }
        />
      )}
    </div>
  );
}
