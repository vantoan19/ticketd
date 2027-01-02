import { LinkedArtifacts } from "@/features/artifacts/organize/LinkedArtifacts";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { ChevronDown, ChevronUp } from "@/lib/icons";
import { Alert, AlertActions, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Disclosure } from "@/components/ui/disclosure";
import { FailureState } from "@/components/ui/failure-alert";
import "./notices.css";
import "./TicketDetails.css";
import {
  Fragment,
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useCallback,
  useState,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { ReadingPlaceContext } from "./reading-place";
import { DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { Evidence } from "@/features/tickets/Evidence";
import type { MentionTarget } from "@/features/tickets/Backlinks";
import { TicketOrigins } from "@/features/discussions/TicketOrigins";
import { RailPlacement } from "@/features/tickets/rail-placement";
import { TicketClosingLine, TicketParentLine } from "./TicketPageLines";
import { TicketContextLine, TicketBlockersPopover } from "./TicketContextLine";
import {
  LinkedWork,
  LinkedWorkDialogs,
  type LinkedWorkHandle,
  type LinkedWorkRowFocus,
} from "@/features/tickets/LinkedWork";
import {
  TicketFiles,
  type FileAddRequest,
} from "@/features/tickets/TicketFiles";
import { useLinkedWork, orderBlockers } from "@/features/tickets/useLinkedWork";
import { Activity } from "@/features/tickets/Activity";
import { SourceConversation } from "@/features/tickets/SourceConversation";
import {
  DiscussionColumn,
  DiscussionSlot,
} from "@/features/discussions/header-slot";
import { useTicketDiscussions } from "@/features/discussions/use-ticket-discussions";
import { TicketDescription } from "./TicketDescription";
import { TicketOutline } from "./TicketOutline";
import { TicketPeek } from "./TicketPeek";
import { ReadOnlyTitle, SourceDescription } from "./ReadOnlySource";
import { SourceUnavailableNotice } from "@/features/tickets/SourceUnavailableNotice";
import { NeedsReviewNotice } from "@/features/sync-review/NeedsReviewNotice";
import {
  RunNotices,
  TicketRunsSection,
} from "@/features/automations/TicketRuns";
import { useTicketRuns } from "@/features/automations/use-ticket-runs";
import { PublicationNotice } from "@/features/tickets/PublishToSource";
import {
  externalSource,
  unavailableNotice,
} from "@/features/tickets/ticket-source";
import { TicketEditor } from "@/features/tickets/TicketEditor";
import { useTicketTrash } from "@/features/tickets/use-ticket-trash";
import type { Project } from "@/lib/api/client";
import { invoke } from "@/lib/api/bridge-failure";
import { useOpenTicket } from "./open-ticket";
import { showsDecisionCardInPlan } from "./ticket-outcomes";
import { useStepState } from "./step-state";
import { TicketDecisionCard, type DecisionFocus } from "./TicketDecisionCard";
import {
  useTicketReviewDecision,
  type ReadReviewQueue,
} from "./use-ticket-review-decision";
import { useTicketSeenTime } from "./ticket-seen-time";
import { revealTicketDescription } from "./description-navigation";
import { StatusDot } from "@/components/ui/status-dot";
import { noun, plural } from "@/lib/format";
import { useLatchedWorkspaceChange } from "@/lib/workspace-change";
import { useVisible } from "@/lib/workspace-reads";
import type { Plan } from "@/lib/api/plans";
import type { LatestUpdate } from "@/lib/api/progress";
import type { RecordClickOptions } from "@/features/tabs/record-tab-navigation";
import { TicketTabLinked } from "@/features/tabs/TicketTabLinked";
import { TicketTabChatLine } from "@/features/tabs/TicketTabChatLine";
import { onTicketUpdate } from "./activity-composer-request";

type NoteTarget = { id: string; key: number };

/** The ticket document with its properties and linked work. */
export function TicketPage({
  active,
  openFromPeek,
  rail: paneRail = false,
  suppressDecisionCard = false,
  swap = false,
  leaving = false,
  reading = active && !leaving,
  readReviewQueue,
  projects,
  plans,
  select,
  noteTarget,
  mention,
  onMention,
  tabPlan,
}: {
  /** Only the selected ticket reads its links, evidence, and backlinks. */
  active: boolean;
  openFromPeek?: (() => void) | undefined;
  rail?: boolean;
  /** True while an active Inbox triage review card handles decision controls. */
  suppressDecisionCard?: boolean;
  /** Shown after another open ticket: its document fades up once that one has left. */
  swap?: boolean;
  /** Not the open ticket any more, kept on screen for one exit while it fades out. */
  leaving?: boolean;
  reading?: boolean;
  readReviewQueue?: ReadReviewQueue | undefined;
  projects: Project[];
  plans: Plan[];
  select: (reference: string | null, options?: RecordClickOptions) => void;
  noteTarget: NoteTarget | null;
  /** The description mention being followed, once the ticket has been fetched. */
  mention: (MentionTarget & { key: number }) | null;
  onMention: (target: MentionTarget) => void;
  /** Set in a Tab: the Plan opens beside the ticket and the Chat is a line. */
  tabPlan?: ((planId: string) => void) | undefined;
}) {
  // A known saved list copy (`opening`) reserves geometry until the fresh
  // read of the record settles.
  const {
    record: ticket,
    opening,
    fresh,
    changed,
    failure,
    retry,
  } = useOpenTicket();
  // Readers not yet on the Open Ticket (the source's conversation, rendered
  // Markdown, the editor's conflict check) follow the Workspace's change while shown.
  const visible = useVisible();
  const followRevision = active && visible;
  const revision = useLatchedWorkspaceChange(followRevision);
  const seenTime = useTicketSeenTime(ticket.id, reading);
  const finished =
    ticket.status === "Done" ||
    ticket.status === "Canceled" ||
    ticket.status === "Duplicate";
  useEffect(() => {
    if (reading && visible && finished) {
      void invoke("record_ticket_opened", {
        reference: ticket.reference,
      }).catch(() => {});
    }
  }, [reading, visible, finished, ticket.reference]);
  const [representedUpdate, setRepresentedUpdate] =
    useState<LatestUpdate | null>(null);
  const [updateTarget, setUpdateTarget] = useState<NoteTarget | null>(null);
  const peeking = Boolean(openFromPeek);
  const discussionSlot = useContext(DiscussionSlot);
  const discussionColumn = useContext(DiscussionColumn);
  // Full height beside the page, under its own header.
  const panelColumn = peeking ? null : discussionColumn;
  const [previewActivity, setPreviewActivity] = useState<
    "unopened" | "open" | "closed"
  >("unopened");
  const activityOpen = previewActivity === "open";
  const [composer, setComposer] = useState({ peeking, requested: false });
  if (composer.peeking !== peeking || (!active && composer.requested))
    setComposer({
      peeking,
      requested: active && !peeking && composer.requested,
    });
  useEffect(() => {
    if (!openFromPeek || !active || leaving || ticket.trashed || activityOpen)
      return;
    return onTicketUpdate(ticket.reference, () => {
      setComposer({ peeking: true, requested: true });
      openFromPeek();
    });
  }, [
    active,
    activityOpen,
    leaving,
    openFromPeek,
    ticket.reference,
    ticket.trashed,
  ]);
  const work = useLinkedWork();
  const trash = useTicketTrash(changed);
  const [evidenceRequest, setEvidenceRequest] = useState(0);
  const [showEvidenceRequest, setShowEvidenceRequest] = useState(0);
  const showEvidenceOnExpand = useRef(false);
  useLayoutEffect(() => {
    if (openFromPeek || !showEvidenceOnExpand.current) return;
    showEvidenceOnExpand.current = false;
    setShowEvidenceRequest((count) => count + 1);
  }, [openFromPeek]);
  const [fileAddRequest, setFileAddRequest] = useState<FileAddRequest | null>(
    null,
  );
  const [addTrigger, setAddTrigger] = useState<HTMLButtonElement | null>(null);
  const ticketRuns = useTicketRuns(ticket.reference, active);
  // The step's card already says why its own run stopped and starts it again.
  const stepState = useStepState(ticket, active);
  const onStepCard =
    stepState?.standing.kind === "stopped" ? stepState.run : undefined;
  const noticeRuns = ticketRuns.runs.filter((run) => run.id !== onStepCard);
  // Pages stay mounted while hidden and the shared scrollers keep their
  // offset, so showing a ticket starts its document at the top.
  const page = useRef<HTMLDivElement>(null);
  const readingColumn = useRef<HTMLDivElement>(null);
  const [column, setColumn] = useState<HTMLDivElement | null>(null);
  const attachColumn = useCallback((node: HTMLDivElement | null) => {
    readingColumn.current = node;
    setColumn(node);
  }, []);
  const openUpdate = useCallback(
    (id: string) => {
      setUpdateTarget({ id, key: Date.now() });
      openFromPeek?.();
    },
    [openFromPeek],
  );
  const discussions = useTicketDiscussions({
    // A peek is the list's preview; comments belong to the full page in view.
    ticketId: active && !openFromPeek ? ticket.id : null,
    title: ticket.title,
    reloadKey: ticket.updated_at ?? "",
    column,
    readOnly: ticket.trashed,
    active: active && visible,
    onReturnToUpdate: openUpdate,
    onOpenTicket: select,
  });
  // A discussion beside the page takes the rail's place, so a pane it narrows
  // does not move the properties up into the page.
  const rail = paneRail || Boolean(panelColumn && discussions.panel);
  const refreshTrigger = useRef<HTMLButtonElement | null>(null);
  useLayoutEffect(() => {
    if (failure && active && !leaving) return;
    const trigger = refreshTrigger.current;
    refreshTrigger.current = null;
    if (
      active &&
      !leaving &&
      trigger &&
      document.activeElement === document.body
    ) {
      page.current
        ?.closest(".ticket-detail")
        ?.querySelector<HTMLElement>(".detail-reference")
        ?.focus({ preventScroll: true });
    }
  }, [active, failure, leaving]);
  const place = useContext(ReadingPlaceContext);
  useLayoutEffect(() => {
    const content = page.current;
    if (!active || !reading || !content) return;
    for (const node of [
      content.parentElement,
      content,
      content.querySelector(".detail-document"),
    ]) {
      if (node) node.scrollTop = 0;
    }
    // Back where a recalled place left the reader, else at the top.
    if (content.parentElement)
      content.parentElement.scrollTop = place?.of(ticket.reference) ?? 0;
  }, [active, reading, place, ticket.reference]);
  const source = externalSource(ticket);
  // The source owns the title and description, so they are read, never edited.
  const contentLocked = Boolean(source?.content_locked);
  const [conflictState, setConflictState] = useState<{
    id: string;
    present: boolean;
  }>({ id: ticket.id, present: false });
  const hasConflict =
    active && conflictState.id === ticket.id && conflictState.present;
  const [noticesState, setNoticesState] = useState<{
    id: string;
    open: boolean;
  }>({ id: ticket.id, open: false });
  const noticesExpanded = noticesState.id === ticket.id && noticesState.open;
  const unavailable = active && source ? unavailableNotice(source) : null;
  const hasUnresolvedPublication =
    active && ticket.publication?.state === "unresolved";
  const waitingRuns = active ? noticeRuns.filter((run) => run.needs_you) : [];
  const activeNotices: Array<{ key: string; label: string }> = [
    ...(hasConflict ? [{ key: "conflict", label: "Sync conflict" }] : []),
    ...(hasUnresolvedPublication
      ? [{ key: "publication", label: "Publish outcome unknown" }]
      : []),
    ...(unavailable ? [{ key: "unavailable", label: unavailable.title }] : []),
    ...waitingRuns.map((run) => ({
      key: `run:${run.id}`,
      label: run.automation_name.trim() || "Automation run",
    })),
    ...(ticket.trashed ? [{ key: "trash", label: "In Trash" }] : []),
  ];
  const totalNotices = activeNotices.length;
  const foldNotices = totalNotices >= 2;
  const primaryNoticeKey = activeNotices[0]?.key;
  const hiddenNotices =
    foldNotices && !noticesExpanded ? activeNotices.slice(1) : [];
  const hiddenPreview =
    hiddenNotices
      .slice(0, 2)
      .map((item) => item.label)
      .join(", ") + (hiddenNotices.length > 2 ? "…" : "");
  const conflictHidden =
    foldNotices && !noticesExpanded && primaryNoticeKey !== "conflict";
  const publicationHidden =
    foldNotices && !noticesExpanded && primaryNoticeKey !== "publication";
  const unavailableHidden =
    foldNotices && !noticesExpanded && primaryNoticeKey !== "unavailable";
  const visibleRunsCount =
    !foldNotices || noticesExpanded
      ? waitingRuns.length
      : primaryNoticeKey?.startsWith("run:")
        ? 1
        : 0;
  const trashVisible =
    ticket.trashed &&
    (!foldNotices || noticesExpanded || primaryNoticeKey === "trash");
  const linked = useRef<HTMLDivElement>(null);
  const [subticketSection, setSubticketSection] =
    useState<HTMLDivElement | null>(null);
  const linkedWork = useRef<LinkedWorkHandle>(null);
  const linkedFocus = useRef<
    (LinkedWorkRowFocus & { element: HTMLElement }) | null
  >(null);
  const propertyFocus = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    if (!active || leaving || !page.current) return;
    const property = propertyFocus.current;
    if (property && !property.isConnected) {
      propertyFocus.current = null;
      if (document.activeElement === document.body) {
        const buttons = Array.from(
          page.current.querySelectorAll<HTMLButtonElement>(
            '[aria-label="Ticket properties"] button:not([disabled])',
          ),
        );
        const label = property.getAttribute("aria-label");
        const match = buttons.find((button) =>
          label
            ? button.getAttribute("aria-label") === label
            : button.textContent === property.textContent,
        );
        (match ?? buttons[0])?.focus({ preventScroll: true });
      }
    }
    const focus = linkedFocus.current;
    if (focus && !focus.element.isConnected) {
      linkedFocus.current = null;
      linkedWork.current?.restoreRowFocus(focus, page.current);
    }
  }, [active, leaving, rail]);
  const parentRow = work.rows.find((row) => row.kind === "parent");
  const parent = work.current?.links ? parentRow : ticket.parent;
  const files = active && (
    <TicketFiles
      key={ticket.reference}
      onOpenUpdate={openUpdate}
      canEditDescription={!peeking && !contentLocked}
      wide={rail || peeking}
      addRequest={fileAddRequest}
      hideEmpty
      addTrigger={addTrigger}
      compact={Boolean(tabPlan)}
    />
  );
  const runs = active && !peeking && (
    <TicketRunsSection runs={ticketRuns.runs} />
  );
  const blockerCount = orderBlockers(work).filter(
    (row) => row.unresolved,
  ).length;
  const properties = (subtickets?: ReactNode, forceInline?: boolean) => (
    <TicketContextLine
      rail={forceInline ? false : rail}
      openPlan={tabPlan}
      subtickets={subtickets}
      projects={projects}
      plans={plans}
      work={work}
      select={select}
      addTriggerRef={setAddTrigger}
      additionalActions={
        <>
          <DropdownMenuItem
            onSelect={() => setEvidenceRequest((count) => count + 1)}
          >
            <DesktopIcon name="CheckCheck" size={14} />
            Evidence…
          </DropdownMenuItem>
          <DropdownMenuItem
            onSelect={() =>
              setFileAddRequest({ kind: "file", key: Date.now() })
            }
          >
            <DesktopIcon name="Paperclip" size={14} />
            File…
          </DropdownMenuItem>
          <DropdownMenuItem
            onSelect={() =>
              setFileAddRequest({ kind: "document", key: Date.now() })
            }
          >
            <DesktopIcon name="FileText" size={14} />
            Document…
          </DropdownMenuItem>
        </>
      }
      onOpenSubtickets={() => {
        linkedWork.current?.openSubtickets();
        const heading =
          linked.current?.querySelector<HTMLElement>(".subtickets h2");
        heading?.focus({ preventScroll: true });
        (heading ?? linked.current)?.scrollIntoView({ block: "start" });
      }}
    />
  );
  const reviewDecision = useTicketReviewDecision(
    active && !leaving,
    readReviewQueue,
  );
  // Expanding the peek remounts the card even when its decision is pending.
  const decisionFocusRef = useRef<DecisionFocus | null>(null);
  useLayoutEffect(() => {
    if (!active || leaving) return;
    const follow = (event: FocusEvent) => {
      const origin = decisionFocusRef.current;
      if (!origin || origin.moved || event.target === origin.element) return;
      // Expanding the peek focuses this pane's non-tabbable reference heading
      // while the outgoing board can still be mounted during its transition.
      const heading = page.current
        ?.closest(".ticket-detail")
        ?.querySelector("#detail-heading");
      if (heading && event.target === heading) {
        origin.element = heading;
      } else {
        origin.moved = true;
      }
    };
    document.addEventListener("focusin", follow);
    return () => {
      document.removeEventListener("focusin", follow);
      decisionFocusRef.current = null;
    };
  }, [active, leaving]);
  // Beside the rail, what the ticket waits for is said above its description.
  const firstBlocker = orderBlockers(work).find((row) => row.unresolved);
  const waitStrip = rail && !peeking && !ticket.trashed && firstBlocker && (
    <TicketBlockersPopover
      work={work}
      select={select}
      trigger={
        <button type="button" className="ticket-wait">
          <DesktopIcon name="Hourglass" />
          <span className="ticket-wait-text">
            <strong>Blocked by {firstBlocker.reference}</strong>
            <span>{firstBlocker.title}</span>
          </span>
          <DesktopIcon name="ChevronRight" />
        </button>
      }
    />
  );
  const tabQuiet =
    Boolean(tabPlan) &&
    !showsDecisionCardInPlan(ticket, reviewDecision.hasReviewDecision);
  const decisionCard =
    suppressDecisionCard || tabQuiet ? null : (
      <TicketDecisionCard
        active={active && !leaving}
        peeking={peeking}
        seenTime={seenTime}
        onRepresentedUpdate={setRepresentedUpdate}
        reviewDecision={reviewDecision}
        decisionFocusRef={decisionFocusRef}
        blockers={
          blockerCount > 0 ? (
            <TicketBlockersPopover
              work={work}
              select={select}
              trigger={
                <Button
                  variant="ghost"
                  size="compact"
                  aria-label={`${plural(blockerCount, "blocker")} still open`}
                >
                  <StatusDot tone="blocked" size={6} />
                  <span className="ticket-blocker-text">
                    {plural(blockerCount, "blocker")}
                  </span>
                </Button>
              }
            />
          ) : null
        }
        doneFallback={<TicketClosingLine />}
        onOpenUpdate={openUpdate}
        onEvidence={() => {
          if (openFromPeek) {
            showEvidenceOnExpand.current = true;
            openFromPeek();
          } else setShowEvidenceRequest((count) => count + 1);
        }}
        select={select}
        onAcceptance={() => revealTicketDescription(ticket.id, "acceptance")}
      />
    );
  // Kept background pages and hidden screens unmount live Chat subscribers
  // (TicketContextLine's ChatsRow / TicketAgent and TicketTabChatLine).
  const shown = (active || leaving) && visible;
  const context = (
    <>
      {!rail && shown && properties()}
      {!rail && tabPlan && !ticket.trashed && shown && (
        <TicketTabChatLine ticketId={ticket.id} reference={ticket.reference} />
      )}
      {decisionCard}
    </>
  );
  const notices = (
    <div className="ticket-notices">
      {active && (
        <NeedsReviewNotice
          kind="ticket"
          id={ticket.id}
          primary={primaryNoticeKey === "conflict"}
          hidden={conflictHidden}
          onPresenceChange={(present) =>
            setConflictState({ id: ticket.id, present })
          }
        />
      )}
      {active && (
        <PublicationNotice
          ticket={ticket}
          refresh={changed}
          primary={primaryNoticeKey === "publication"}
          hidden={publicationHidden}
        />
      )}
      {active && (
        <SourceUnavailableNotice
          ticket={ticket}
          refresh={changed}
          primary={primaryNoticeKey === "unavailable"}
          hidden={unavailableHidden}
        />
      )}
      {active && (
        <RunNotices
          {...ticketRuns}
          runs={noticeRuns}
          primary={primaryNoticeKey?.startsWith("run:") ?? false}
          visibleCount={visibleRunsCount}
        />
      )}
      {trashVisible && (
        <Alert role="status" data-trash-notice="">
          <AlertDescription>In Trash. Relationships are kept.</AlertDescription>
          <AlertActions
            trailing={
              <Button
                size="compact"
                variant={primaryNoticeKey === "trash" ? "default" : "paper"}
                disabled={trash.pending}
                onClick={() => void trash.setTrashed(ticket.reference, false)}
              >
                <DesktopIcon name="RotateCcw" size={14} />
                Restore
              </Button>
            }
          />
        </Alert>
      )}
      {foldNotices && (
        <button
          type="button"
          className="ticket-notices-fold"
          aria-expanded={noticesExpanded}
          onClick={() =>
            setNoticesState({ id: ticket.id, open: !noticesExpanded })
          }
        >
          <span className="ticket-notices-fold-lead">
            {noticesExpanded ? (
              <ChevronUp aria-hidden="true" />
            ) : (
              <ChevronDown aria-hidden="true" />
            )}
            <span className="truncate">
              {noticesExpanded
                ? "Collapse extra notices"
                : `+${hiddenNotices.length} more ${noun(hiddenNotices.length, "notice")} · ${hiddenPreview}`}
            </span>
          </span>{" "}
          <span className="ticket-notices-fold-total">
            {totalNotices} total
          </span>
        </button>
      )}
    </div>
  );
  const parentLine = parent && (
    <TicketParentLine
      parent={parent}
      select={select}
      {...(!rail &&
        parentRow &&
        !ticket.trashed &&
        !work.pending && { onRemove: () => void work.remove(parentRow) })}
    />
  );
  const evidence = active && !tabPlan && (
    <Evidence
      trashed={ticket.trashed}
      folded
      addRequest={evidenceRequest}
      showRequest={showEvidenceRequest}
      addTrigger={addTrigger}
    />
  );
  const linkedColumn = (
    <RailPlacement value="column">
      <div ref={linked} className="detail-connected">
        {active && tabPlan ? (
          <TicketTabLinked count={work.rows.length}>
            <LinkedWork
              ref={linkedWork}
              work={work}
              select={select}
              onMention={onMention}
              inlineSubtickets
            />
          </TicketTabLinked>
        ) : (
          active && (
            <LinkedWork
              ref={linkedWork}
              work={work}
              select={select}
              onMention={onMention}
              inlineSubtickets={!openFromPeek}
            />
          )
        )}
        {peeking && evidence}
      </div>
    </RailPlacement>
  );
  const beforeTitle = (
    <>
      {active && failure && (
        <FailureState
          size="inline"
          failure={failure}
          onRetry={(event) => {
            refreshTrigger.current = event.currentTarget;
            retry();
          }}
        />
      )}
      {notices}
      {parentLine}
    </>
  );
  const activity =
    !peeking || previewActivity !== "unopened" ? (
      <Activity
        reference={ticket.reference}
        ticketId={ticket.id}
        target={
          updateTarget && (!noteTarget || updateTarget.key > noteTarget.key)
            ? updateTarget
            : noteTarget
        }
        projects={projects}
        plans={plans}
        active={active && (!peeking || activityOpen)}
        trashed={ticket.trashed}
        select={select}
        defaultView={tabPlan ? "all" : "updates"}
        composeOnOpen={composer.requested}
        latestNoteId={ticket.latest_update?.activity_id}
        representedUpdate={
          suppressDecisionCard || tabQuiet ? null : representedUpdate
        }
        seenTime={seenTime}
        sourceName={source?.provider_name}
        onComment={ticket.trashed || peeking ? undefined : discussions.comment}
      />
    ) : null;
  const sections = {
    linked:
      !peeking && rail ? (
        <div ref={setSubticketSection} className="detail-connected" />
      ) : (
        linkedColumn
      ),
    evidence: !peeking && evidence,
    files: (
      <RailPlacement value="column">
        <div className="detail-connected">
          {active && !peeking && (
            <TicketOrigins
              reference={ticket.reference}
              revision={revision}
              onOpenTicket={select}
            />
          )}
          {runs}
          {files}
          {active && (
            <LinkedArtifacts
              owner={{ kind: "ticket", record: ticket.reference }}
            />
          )}
        </div>
      </RailPlacement>
    ),
    source: !peeking && active && ticket.source && (
      <SourceConversation
        source={ticket.source}
        reference={ticket.reference}
        revision={revision}
        select={select}
      />
    ),
    activity: peeking ? (
      <div className="ticket-peek-activity">
        <Disclosure
          aria-label={activityOpen ? "Hide activity" : "Show activity"}
          label={
            <>
              <span className="ticket-peek-activity-name">Activity</span>
              <span>{activityOpen ? "Hide activity" : "Show activity"}</span>
            </>
          }
          open={activityOpen}
          onOpenChange={(open) => setPreviewActivity(open ? "open" : "closed")}
          closeOnEscape
        >
          {activity}
        </Disclosure>
      </div>
    ) : (
      activity
    ),
  };
  return (
    <div
      ref={page}
      className="detail-content"
      hidden={!active && !leaving}
      inert={opening || leaving}
      aria-busy={opening}
      data-swap={swap || undefined}
      data-fresh={fresh || undefined}
      data-leaving={leaving || undefined}
      data-trashed={(!peeking && ticket.trashed) || undefined}
      data-rail={
        (!peeking && rail && !(panelColumn && discussions.panel)) || undefined
      }
      onFocusCapture={(event) => {
        const element = event.target;
        propertyFocus.current = element.closest(
          '[aria-label="Ticket properties"]',
        )
          ? element
          : null;
        const row = element.closest<HTMLElement>(".reference-row");
        const { kind, reference } = row?.dataset ?? {};
        linkedFocus.current =
          kind && reference
            ? {
                element,
                kind,
                reference,
                action: Boolean(element.closest(".reference-row-action")),
              }
            : null;
      }}
      onBlurCapture={(event) => {
        if (
          event.relatedTarget &&
          !event.currentTarget.contains(event.relatedTarget)
        ) {
          linkedFocus.current = null;
          propertyFocus.current = null;
        }
      }}
    >
      {/* Mounted here, not inside the rail or the narrow layout, so crossing
          the breakpoint never remounts an open review and drops its state. */}
      {active && !ticket.trashed && (
        <LinkedWorkDialogs
          work={work}
          linkFallback={(opener) =>
            (opener.hasAttribute("data-add-subticket") &&
              readingColumn.current?.querySelector<HTMLButtonElement>(
                "[data-add-subticket]",
              )) ||
            addTrigger
          }
        />
      )}
      <div className="detail-document" ref={attachColumn}>
        {openFromPeek ? (
          <TicketPeek
            select={select}
            revision={revision}
            properties={shown ? properties(undefined, true) : null}
            beforeTitle={beforeTitle}
          >
            {decisionCard}
          </TicketPeek>
        ) : (
          <>
            {beforeTitle}
            {ticket.trashed || contentLocked ? (
              <>
                {source && contentLocked ? (
                  <ReadOnlyTitle title={ticket.title} source={source} />
                ) : (
                  <h1 className="detail-title">{ticket.title}</h1>
                )}
                {context}
                <div className="editor-body">
                  {source && contentLocked ? (
                    <SourceDescription
                      ticket={ticket}
                      source={source}
                      select={select}
                      revision={revision}
                      refresh={changed}
                    />
                  ) : (
                    <>
                      <p className="sr-only">Description</p>
                      <div className="markdown-preview description-document">
                        {ticket.body.trim() ? (
                          <TicketDescription
                            ticketId={ticket.id}
                            source={ticket.body}
                            select={select}
                            revision={revision}
                          />
                        ) : (
                          <p className="ticket-no-description">
                            No description
                          </p>
                        )}
                      </div>
                    </>
                  )}
                </div>
              </>
            ) : (
              <TicketEditor
                ticket={ticket}
                active={active && !leaving}
                readOnly={opening}
                onSaved={changed}
                select={select}
                revision={revision}
                mention={mention}
              >
                {context}
                {waitStrip}
              </TicketEditor>
            )}
          </>
        )}
        {!peeking && discussions.button && (
          <div className="ticket-discussions">
            {!discussionSlot && <div>{discussions.button}</div>}
            <div className="ticket-discuss-whole">{discussions.whole}</div>
            {!rail && !panelColumn && discussions.panel}
          </div>
        )}
        {!peeking && discussions.marks}
        {panelColumn &&
          discussions.panel &&
          createPortal(
            <div className={active ? "contents" : undefined} hidden={!active}>
              {discussions.panel}
            </div>,
            panelColumn,
          )}
        {!peeking &&
          discussionSlot &&
          createPortal(discussions.button, discussionSlot)}
        {/* The preview puts files and the conversation before what is linked
            and proved. Keys keep open file viewers mounted across the change. */}
        {(peeking
          ? (["files", "activity", "linked", "evidence"] as const)
          : (["linked", "evidence", "files", "source", "activity"] as const)
        ).map((part) => (
          <Fragment key={part}>{sections[part]}</Fragment>
        ))}
      </div>
      {!peeking && rail && (
        <aside
          className="ticket-detail-rail q-scroll"
          hidden={Boolean(panelColumn && discussions.panel)}
          aria-label="Ticket details"
        >
          {!panelColumn && discussions.panel}
          {active ? (
            <>
              <LinkedWork
                ref={linkedWork}
                work={work}
                select={select}
                onMention={onMention}
                subticketSection={subticketSection}
                railLead={(subtickets) => (
                  <>
                    {shown && properties(subtickets)}
                    <TicketOutline
                      column={readingColumn}
                      ticketId={ticket.id}
                      placement="lead"
                    />
                  </>
                )}
              />
              <TicketOutline
                column={readingColumn}
                ticketId={ticket.id}
                placement="trailing"
              />
            </>
          ) : (
            shown && properties()
          )}
        </aside>
      )}
    </div>
  );
}
