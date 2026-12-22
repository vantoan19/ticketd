import { useSources } from "@/features/settings/sources/use-sources";
import { Skeleton } from "@/components/ui/skeleton";
import { onInboxAction } from "./inbox-commands";
import { AgentContext } from "./ticket-agent-context";
import { workspaceClient } from "@/lib/api/workspace";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useInboxAction } from "./use-inbox-action";
import {
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import {
  Check,
  ListChecks,
  Circle,
  GitPullRequest,
  MessageSquare,
  Undo2,
} from "lucide-react";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { Card, CardFooter } from "@/components/ui/card";
import { StatusDot } from "@/components/ui/status-dot";
import {
  Popover,
  PopoverBody,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Tooltip } from "@/components/ui/tooltip";
import { client, type Evidence, type Ticket } from "@/lib/api/client";
import { classifyGithubPullRequest } from "@/lib/api/github-pull-requests";
import { ofTotal, plural } from "@/lib/format";
import { OpenTicket, useTicket, useTicketChanged } from "./open-ticket";
import { inboxClient } from "@/lib/api/inbox";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useEditingHarness } from "@/features/chats/editing-harness";
import { Time } from "@/components/ui/time";
import {
  shortcutLabel,
  matchesShortcut,
  ariaKeyShortcuts,
} from "@/lib/shortcuts";
import { reviewCheckSummary } from "./acceptance-section";
import { Snooze } from "./Inbox";
import { useInboxTriage } from "./inbox-triage-context";
import { useInboxAttention } from "./use-inbox-attention";
import { TicketNavigation } from "./navigation";
import { progressBrief } from "./progress-brief";
import { requestTicketUpdate } from "./activity-composer-request";
import { RailRow } from "./RailSection";
import { StatusIcon } from "./StatusIcon";
import {
  completeTicketReview,
  openBlockersLabel,
  orderPrerequisiteBlockers,
  reviewDoneButtonVariant,
  unresolvedPrerequisiteBlockers,
  useTicketReviewDecision,
  type ReviewPrerequisite,
  type TicketReviewDecision,
} from "./use-ticket-review-decision";
import { TicketSendBackForm } from "./TicketSendBackForm";
import {
  summarize,
  snoozeInstant,
  ticketUnavailable,
  type Entry,
  type SnoozeChoice,
} from "./inboxModel";

export function InboxTriageCard() {
  const selection = useInboxTriage()?.selection;
  const entry = selection?.kind === "entry" ? selection.entry : null;
  const review = entry?.kind === "status" && entry.to_value === "In review";
  const { value: ticket, failure } = useTicket(review ? entry.reference : null);
  if (!entry) return null;
  return (
    <div className="inbox-triage-document" key={entry.id}>
      <Card variant="triage" aria-label="Inbox triage" role="region">
        {review && ticket && !failure ? (
          <OpenTicket reference={entry.reference} seed={ticket}>
            <InboxReviewTriage entry={entry} />
          </OpenTicket>
        ) : (
          <InboxTriage />
        )}
      </Card>
    </div>
  );
}

function InboxReviewTriage({ entry }: { entry: Entry }) {
  const attention = useInboxAttention();
  const triage = useInboxTriage();
  const reviewDecision = useTicketReviewDecision(true, undefined, {
    line: triage?.line,
    afterUndo: () => attention?.restoreReview?.(entry),
  });
  return <InboxTriage reviewDecision={reviewDecision} />;
}

function InboxTriage({
  reviewDecision,
}: {
  reviewDecision?: TicketReviewDecision;
}) {
  const triage = useInboxTriage();
  const attention = useInboxAttention();
  const openTicket = useContext(TicketNavigation);
  const editingHarness = useEditingHarness();
  const agentContext = useContext(AgentContext);
  const blocked = editingBlockedReason(useWorkspaceState());
  const [snoozeRequest, setSnoozeRequest] = useState(0);
  const sequence = useRef(0);
  const selection = triage?.selection;
  const original = selection?.kind === "entry" ? selection.entry : null;
  const entry =
    attention?.entries.find((item) => item.id === original?.id) ?? original;
  const reference = entry?.reference ?? null;
  const isReview = entry?.kind === "status" && entry.to_value === "In review";
  const record = useTicket(reference).value;
  const reviewReport = useTicket(reference, "reviewReport", isReview);
  // Undefined until the Ticket is read; null once the core says it is gone.
  const ticket = record ?? undefined;
  const changed = useTicketChanged();
  const read = entry?.read ?? true;
  const ticketReason = blocked ?? ticketUnavailable(record);
  // A reminder is the person's own: a Ticket in Trash keeps it, so Clear and
  // Snooze work there while Reply and status changes still need a restore.
  const reminderReason =
    blocked ?? ticketUnavailable(record, { allowTrashed: true });
  const agent = reviewReport.value
    ? reviewReport.value.editing_agent
    : entry?.editing_agent;
  const harness = editingHarness(agent);
  const { entries: sourceEntries } = useSources();
  const description = entry ? summarize(entry, sourceEntries) : "";
  // An Activity's brief is Markdown; every other line here is already plain.
  const markdownBrief =
    entry?.kind === "activity"
      ? entry.to_value
      : (reviewReport.value?.brief.text ??
        agentContext?.update?.brief.text ??
        null);
  const latestBrief = markdownBrief ?? description;
  // A Ticket the core says is gone has nothing left to wait for.
  const gone = reference !== null && record === null;
  const ready =
    !entry ||
    gone ||
    (agentContext?.ready === true &&
      (!isReview ||
        reviewReport.value !== undefined ||
        !!reviewReport.failure));
  const [bodySnapshot, setBodySnapshot] = useState({
    selection,
    ready,
    brief: latestBrief,
    markdown: markdownBrief !== null,
  });
  if (bodySnapshot.selection !== selection || (!bodySnapshot.ready && ready))
    setBodySnapshot({
      selection,
      ready,
      brief: latestBrief,
      markdown: markdownBrief !== null,
    });
  const shown =
    bodySnapshot.selection === selection
      ? bodySnapshot
      : { brief: latestBrief, markdown: markdownBrief !== null };
  // Reply quotes the brief as written.
  const brief = shown.brief;
  const sendButton = useRef<HTMLButtonElement>(null);
  const sendField = useRef<HTMLTextAreaElement>(null);
  const result = useRef<HTMLDivElement>(null);
  const draft = reviewDecision?.draft;
  const drafting = !!draft;
  const sentBack =
    reviewDecision?.decision?.kind === "sent back"
      ? reviewDecision.decision
      : null;
  const [completed, setCompleted] = useState<number | null>(null);
  const showCompletion =
    isReview &&
    ticket?.status === "Done" &&
    completed === (ticket.status_history_number ?? 0);
  const showResult = !!sentBack || showCompletion;
  useLayoutEffect(() => {
    if (drafting) sendField.current?.focus();
    if (showResult && document.activeElement === document.body)
      result.current?.focus();
  }, [drafting, showResult]);
  const restoreSendFocus = useRef(false);
  useLayoutEffect(() => {
    if (drafting || !restoreSendFocus.current) return;
    restoreSendFocus.current = false;
    sendButton.current?.focus();
  }, [drafting]);
  const [evidenceState, setEvidenceState] = useState<{
    reference: string;
    items: Evidence[];
    reviewPrNumber: number | null;
    error: FailureDescription | null;
  } | null>(null);
  const [evidenceAttempt, setEvidenceAttempt] = useState(0);
  useEffect(() => {
    if (!reference) return;
    let active = true;
    void client.evidence(reference, 0).then(
      async (items) => {
        if (!active) return;
        const reviewPr = isReview
          ? items.find((item) => item.kind === "pull_request")
          : undefined;
        const key = reviewPr
          ? await classifyGithubPullRequest(reviewPr.value).catch(() => null)
          : null;
        if (active)
          setEvidenceState({
            reference,
            items: items.filter(
              (item) =>
                item.kind === "pull_request" || item.kind === "verification",
            ),
            reviewPrNumber: key?.number ?? null,
            error: null,
          });
      },
      (reason: unknown) => {
        if (active)
          setEvidenceState({
            reference,
            items: [],
            reviewPrNumber: null,
            error: describeFailure(reason, "load the evidence"),
          });
      },
    );
    return () => {
      active = false;
    };
  }, [reference, isReview, evidenceAttempt]);
  const isReminder = entry?.kind === "reminder";
  const activeReview = Boolean(
    isReview && !ticket?.trashed && ticket?.status === "In review",
  );
  const orderedBlockers = activeReview ? orderPrerequisiteBlockers(record) : [];
  const openBlockers = activeReview
    ? unresolvedPrerequisiteBlockers(record)
    : [];
  const openBlockerCount = openBlockers.length;
  const summaryBrief =
    isReview && shown.markdown
      ? reviewCheckSummary(brief).summary.trim()
      : brief;
  const previewText = summaryBrief
    ? shown.markdown
      ? progressBrief(summaryBrief)
      : summaryBrief
    : "";
  // The one report of a write, with the Ticket the write returned.
  async function reload(returned?: Ticket) {
    attention?.reload();
    await changed(returned);
  }
  const { pending, perform } = useInboxAction(reload, triage?.line);
  function mark(next: boolean) {
    if (blocked || pending || !entry) return;
    const before = read;
    const requestId = crypto.randomUUID();
    const undoId = crypto.randomUUID();
    const set = (value: boolean, id: string) =>
      inboxClient.setRead([entry.id], value, id);
    void perform(
      `Marked ${reference ?? "entry"} ${next ? "read" : "unread"}`,
      () => set(next, requestId),
      () => set(before, undoId),
    );
  }
  function remind(choice: SnoozeChoice) {
    if (reminderReason || !reference || pending) return Promise.resolve();
    const due = snoozeInstant(choice, new Date());
    const beforeRead = read;
    const id = crypto.randomUUID();
    const readId = crypto.randomUUID();
    const undoId = crypto.randomUUID();
    const undoReadId = crypto.randomUUID();
    // Capture once, before any write. Retry reuses both this value and all request IDs.
    let before: string | null | undefined;
    return perform(
      `Reminder set for ${reference}`,
      async () => {
        if (before === undefined)
          before = await inboxClient.reminder(reference);
        await inboxClient.snooze(reference, due, id);
        if (entry && !isReminder)
          await inboxClient.setRead([entry.id], true, readId);
      },
      async () => {
        await inboxClient.snooze(reference, before ?? null, undoId);
        if (entry)
          await inboxClient.setRead([entry.id], beforeRead, undoReadId);
      },
    );
  }
  function primary() {
    if (!entry || blocked || pending || draft || reviewDecision?.pending)
      return;
    if (!isReview && !isReminder) {
      mark(true);
      return;
    }
    if (primaryReason || !reference) return;
    const id = crypto.randomUUID();
    const undoId = crypto.randomUUID();
    if (isReview) {
      if (!ticket) return;
      const reviewNumber = ticket.status_history_number ?? 0;
      let completionNumber = 0;
      void perform(
        `Moved ${reference} to Done`,
        async () => {
          const updated = await completeTicketReview(
            reference,
            reviewNumber,
            id,
          );
          completionNumber = updated.status_history_number ?? 0;
          setCompleted(completionNumber);
          return updated;
        },
        // The Ticket the Undo wrote is reported at once; the Inbox's own record
        // that this review needs you again follows, and fails on its own.
        () =>
          client.changeTicket(
            reference,
            {
              status: "In review",
              expected_status: "Done",
              expected_status_history_number: completionNumber,
            },
            undoId,
          ),
        undefined,
        {
          action: `show ${reference} under Needs you again`,
          run: async () => {
            await attention?.restoreReview?.(entry);
          },
        },
      );
    } else {
      let before: string | null | undefined;
      void perform(
        `Cleared reminder for ${reference}`,
        async () => {
          if (before === undefined)
            before = await inboxClient.reminder(reference);
          await inboxClient.snooze(reference, null, id);
        },
        () => inboxClient.snooze(reference, before ?? null, undoId),
      );
    }
  }
  function reply() {
    if (!ticketReason && reference) requestTicketUpdate(reference, brief);
  }
  useLayoutEffect(() => {
    if (!selection) return;
    return onInboxAction((action) => {
      if (action === "primary") primary();
      else if (action === "reply") reply();
      else if (action === "read") mark(!read);
      else if (action === "remind" && !reminderReason)
        setSnoozeRequest((n) => n + 1);
    });
  });
  useLayoutEffect(() => {
    if (!selection) return;
    const onKey = (event: KeyboardEvent) => {
      const target = event.target;
      if (
        event.defaultPrevented ||
        event.isComposing ||
        event.repeat ||
        !(target instanceof HTMLElement) ||
        target.closest(
          'input,textarea,select,[contenteditable="true"],[role="textbox"],[role="dialog"],[role="alertdialog"],[role="menu"],[role="listbox"],[data-inbox-chat]',
        )
      )
        return;
      if (event.key.toLowerCase() === "g" && !event.metaKey && !event.ctrlKey) {
        sequence.current = Date.now();
        return;
      }
      if (Date.now() - sequence.current < 1000) {
        sequence.current = 0;
        return;
      }
      let action: (() => void) | undefined;
      if (matchesShortcut(event, "inbox-primary")) action = primary;
      else if (
        matchesShortcut(event, "ticket-review-send-back") &&
        reviewDecision?.canSend &&
        !draft &&
        !pending
      ) {
        action = reviewDecision.openSendBack;
      } else if (matchesShortcut(event, "inbox-read")) {
        // A focused Inbox row handles E for its own entry.
        if (target.closest(".inbox-ticket")) return;
        action = () => mark(!read);
      } else if (matchesShortcut(event, "inbox-reply")) action = reply;
      else if (matchesShortcut(event, "inbox-remind"))
        action = () => {
          if (!reminderReason) setSnoozeRequest((n) => n + 1);
        };
      if (action) {
        event.preventDefault();
        event.stopPropagation();
        action();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  });
  // A Chat entry opens its Chat beside the list, with no triage card.
  if (selection?.kind !== "entry") return null;
  const primaryReason = isReview
    ? (ticketReason ??
      (ticket?.status !== "In review"
        ? "This review is already resolved."
        : ticket.source?.ownership === "external" &&
            (ticket.source.status_locked ||
              !ticket.source.status_choices.includes("Done"))
          ? "The source does not allow moving this Ticket to Done."
          : null))
    : isReminder
      ? reminderReason
      : blocked;
  const primaryLabel = isReview
    ? "Move to Done"
    : isReminder
      ? "Clear reminder"
      : "Mark read";
  const hasEvidence =
    evidenceState?.reference === reference &&
    (evidenceState.error !== null || evidenceState.items.length > 0);
  const proofInHeader = isReview && hasEvidence && !evidenceState.error;
  const reviewPrLabel = evidenceState?.reviewPrNumber
    ? `#${evidenceState.reviewPrNumber}`
    : "PR";
  const reviewVerifications = proofInHeader
    ? evidenceState.items.filter((item) => item.kind === "verification")
    : [];
  const previewItems = proofInHeader
    ? evidenceState.items
        .filter((item) => item.kind === "pull_request")
        .slice(0, 1)
    : (evidenceState?.items.slice(0, 2) ?? []);
  const evidencePreview = hasEvidence && (
    <div
      className="inbox-triage-evidence"
      data-slot="triage-evidence"
      data-review={proofInHeader || undefined}
      role={proofInHeader ? "group" : undefined}
      aria-label={proofInHeader ? "Review evidence" : undefined}
    >
      {evidenceState.error ? (
        <>
          <span>{evidenceState.error.title}</span>
          <Button
            variant="link"
            size="inline"
            onClick={() => setEvidenceAttempt((n) => n + 1)}
          >
            Retry
          </Button>
        </>
      ) : (
        <>
          {previewItems.map((item) => (
            <Tooltip key={item.id} content={`${item.name}: ${item.value}`}>
              {item.kind === "pull_request" ? (
                <Button
                  variant="link"
                  size="inline"
                  aria-label={
                    proofInHeader
                      ? `${reviewPrLabel} · ${item.name || item.value}`
                      : undefined
                  }
                  data-triage-evidence-item=""
                  onClick={() =>
                    void workspaceClient
                      .openLink(item.value)
                      .catch((reason: unknown) =>
                        setEvidenceState({
                          ...evidenceState,
                          error: describeFailure(reason, "open the evidence"),
                        }),
                      )
                  }
                >
                  <GitPullRequest
                    className="size-3.5 shrink-0 text-icon-positive"
                    aria-hidden="true"
                  />
                  <span className="truncate">
                    {proofInHeader ? reviewPrLabel : item.name || item.value}
                  </span>
                </Button>
              ) : (
                <span data-triage-evidence-item="">
                  <ListChecks
                    className="size-3.5 shrink-0 text-muted-foreground"
                    aria-hidden="true"
                  />
                  <span className="truncate">
                    {`${item.name}: ${item.value}`}
                  </span>
                </span>
              )}
            </Tooltip>
          ))}
          {reviewVerifications.length > 0 && (
            <Tooltip
              content={reviewVerifications.slice(0, 2).map((item) => (
                <div key={item.id}>{`${item.name}: ${item.value}`}</div>
              ))}
            >
              <span
                data-triage-evidence-item=""
                role="group"
                aria-label={plural(
                  reviewVerifications.length,
                  "verification record",
                )}
                tabIndex={0}
              >
                <ListChecks
                  className="size-3.5 shrink-0 text-muted-foreground"
                  aria-hidden="true"
                />
                {reviewVerifications.length}
              </span>
            </Tooltip>
          )}
        </>
      )}
    </div>
  );
  const primaryShortcut = "inbox-primary" as const;
  const PrimaryIcon = Check;
  return (
    <>
      <div className="inbox-triage-card">
        <div className="inbox-triage-header">
          <div className="inbox-triage-context" data-slot="triage-context">
            {harness && (
              <HarnessMark harness={harness} name={agent ?? ""} decorative />
            )}
            <span className="font-medium">
              {agent ?? (isReminder ? "Your reminder" : "Ticket update")}
            </span>
            {activeReview && <span aria-hidden="true">·</span>}
            <span>
              {activeReview
                ? "In review"
                : isReview
                  ? "moved this to In review"
                  : "brought this Ticket to your attention"}
            </span>
            <span>·</span>
            <Time
              value={reviewReport.value?.reported_at ?? entry?.timestamp ?? ""}
            />
          </div>
          {((activeReview && openBlockerCount > 0) || proofInHeader) && (
            <div className="inbox-triage-meta">
              {activeReview && openBlockerCount > 0 && (
                <InboxBlockersPopover
                  blockers={orderedBlockers}
                  openCount={openBlockerCount}
                  onOpenTicket={openTicket}
                />
              )}
              {proofInHeader && evidencePreview}
            </div>
          )}
        </div>
        {(!ticket || !reference) && (
          <p>
            {reference && <strong>{reference} · </strong>}
            {entry?.title}
          </p>
        )}
        {ready ? (
          previewText && (
            <p
              className="inbox-triage-summary"
              data-review={isReview ? "" : undefined}
            >
              {previewText}
            </p>
          )
        ) : (
          <Skeleton className="mt-2 h-12 w-full" />
        )}
        {!proofInHeader && evidencePreview}
        {reviewReport.failure && (
          <div className="inbox-triage-evidence">
            <span>{reviewReport.failure.title}</span>
            <Button variant="link" size="inline" onClick={reviewReport.retry}>
              Retry report
            </Button>
          </div>
        )}
        {ticketReason && (
          <p className="inbox-triage-reason" data-slot="triage-reason">
            {ticketReason}
          </p>
        )}
      </div>
      <div className="inbox-triage-lip" data-form={draft ? "" : undefined}>
        {draft && reviewDecision ? (
          <TicketSendBackForm
            field={sendField}
            brief={draft.brief}
            sourceName={
              ticket?.source?.ownership === "external"
                ? ticket.source.provider_name
                : undefined
            }
            pending={reviewDecision.pending}
            disabled={!reviewDecision.canSend}
            onChange={reviewDecision.updateDraft}
            onSubmit={reviewDecision.sendBack}
            onCancel={() => {
              restoreSendFocus.current = true;
              reviewDecision.cancelSendBack();
            }}
          />
        ) : (
          <>
            {showResult && (
              <div
                className="inbox-triage-result"
                ref={result}
                tabIndex={-1}
                role="status"
              >
                <p className="font-medium">
                  {sentBack ? "Sent back to In progress" : "Moved to Done"}
                </p>
                {sentBack && (
                  <p className="whitespace-pre-wrap">{sentBack.brief}</p>
                )}
              </div>
            )}
            <CardFooter
              size={isReview ? "tray" : "wide"}
              leading={
                isReview || isReminder || read ? (
                  <Tooltip
                    content={blocked ?? (read ? "Mark unread" : "Mark read")}
                    shortcut={shortcutLabel("inbox-read")}
                  >
                    <span>
                      <Button
                        variant="ghost"
                        size="compact"
                        disabled={!!blocked || pending}
                        aria-keyshortcuts={ariaKeyShortcuts("inbox-read")}
                        onClick={() => mark(!read)}
                      >
                        {read ? (
                          <Circle aria-hidden="true" />
                        ) : (
                          <Check aria-hidden="true" />
                        )}
                        {read ? "Mark unread" : "Mark read"}
                        <ButtonKeyHint>
                          {shortcutLabel("inbox-read")}
                        </ButtonKeyHint>
                      </Button>
                    </span>
                  </Tooltip>
                ) : null
              }
              trailing={
                <>
                  <Snooze
                    entry={{ reference: reference ?? "Chat" }}
                    openRequest={snoozeRequest}
                    snooze={remind}
                    label={isReminder ? "Snooze" : "Remind"}
                    disabled={!!reminderReason || pending}
                    disabledReason={reminderReason}
                  />
                  <Tooltip
                    content={ticketReason ?? "Reply on this Ticket"}
                    shortcut={shortcutLabel("inbox-reply")}
                  >
                    <span>
                      <Button
                        variant="ghost"
                        size="compact"
                        disabled={!!ticketReason || pending}
                        aria-keyshortcuts={ariaKeyShortcuts("inbox-reply")}
                        onClick={reply}
                      >
                        <MessageSquare aria-hidden="true" />
                        Reply
                        <ButtonKeyHint>
                          {shortcutLabel("inbox-reply")}
                        </ButtonKeyHint>
                      </Button>
                    </span>
                  </Tooltip>
                  {activeReview && reviewDecision && (
                    <Button
                      ref={sendButton}
                      type="button"
                      variant="ghost"
                      size="compact"
                      disabled={!reviewDecision.canSend || pending}
                      aria-keyshortcuts={ariaKeyShortcuts(
                        "ticket-review-send-back",
                      )}
                      onClick={reviewDecision.openSendBack}
                    >
                      <Undo2 aria-hidden="true" data-icon="inline-start" />
                      Send back
                      <ButtonKeyHint>
                        {shortcutLabel("ticket-review-send-back")}
                      </ButtonKeyHint>
                    </Button>
                  )}
                  {!showResult && (
                    <Tooltip
                      content={
                        primaryReason ??
                        (activeReview && openBlockerCount > 0
                          ? `${primaryLabel} (${openBlockersLabel(openBlockerCount)})`
                          : primaryLabel)
                      }
                      shortcut={shortcutLabel(primaryShortcut)}
                    >
                      <span>
                        <Button
                          size="compact"
                          variant={
                            isReview
                              ? reviewDoneButtonVariant(openBlockerCount)
                              : "default"
                          }
                          aria-keyshortcuts={ariaKeyShortcuts(primaryShortcut)}
                          disabled={pending || !!primaryReason}
                          onClick={primary}
                        >
                          <PrimaryIcon aria-hidden="true" />
                          {pending ? "Saving…" : primaryLabel}
                          <ButtonKeyHint>
                            {shortcutLabel(primaryShortcut)}
                          </ButtonKeyHint>
                        </Button>
                      </span>
                    </Tooltip>
                  )}
                </>
              }
            />
          </>
        )}
      </div>
    </>
  );
}

function InboxBlockersPopover({
  blockers,
  openCount,
  onOpenTicket,
}: {
  blockers: ReviewPrerequisite[];
  openCount: number;
  onOpenTicket: ((reference: string) => void) | null;
}) {
  const [open, setOpen] = useState(false);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button
          type="button"
          variant="attention"
          size="compact-caption"
          data-triage-blockers=""
          aria-label={openBlockersLabel(openCount)}
        >
          <StatusDot tone="attention" size={6} />
          {plural(openCount, "blocker")}
        </Button>
      </PopoverTrigger>
      <PopoverContent align="start" aria-label="Blockers" variant="form-footer">
        <PopoverBody>
          <ul className="ticket-blockers-list">
            {blockers.map((row) => (
              <li key={row.reference} className="ticket-blocker-row">
                <RailRow
                  icon={<StatusIcon status={row.status} decorative />}
                  disabled={!onOpenTicket}
                  onClick={() => {
                    setOpen(false);
                    onOpenTicket?.(row.reference);
                  }}
                >
                  <span>
                    {row.reference} {row.title}
                  </span>
                  <span className="text-muted-foreground"> · {row.status}</span>
                </RailRow>
              </li>
            ))}
          </ul>
          <p className="text-muted-foreground">
            {ofTotal(openCount, blockers.length)} still open
          </p>
        </PopoverBody>
      </PopoverContent>
    </Popover>
  );
}
