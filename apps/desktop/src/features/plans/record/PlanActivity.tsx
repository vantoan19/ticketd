import {
  Fragment,
  useEffect,
  useId,
  useRef,
  useState,
  type FormEvent,
  type KeyboardEvent,
} from "react";
import {
  Bot,
  FileText,
  History,
  Link2,
  MessageCircle,
  MessageSquare,
  Plus,
  X,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Clamp } from "@/components/ui/disclosure";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { Kbd } from "@/components/ui/kbd";
import { Pager } from "@/components/ui/pager";
import { SectionHeader } from "@/components/ui/section-header";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Skeleton } from "@/components/ui/skeleton";
import { Time } from "@/components/ui/time";
import { Tooltip } from "@/components/ui/tooltip";
import { useStatusLine } from "@/components/ui/use-status-line";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
} from "@/components/ui/popover";
import { CommentRow, EventRow, Timeline } from "@/components/ui/timeline";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useEditingHarness } from "@/features/chats/editing-harness";
import { DocumentNavigation } from "@/features/documents/navigation";
import { FloatingEditBar } from "@/features/markdown/FloatingEditBar";
import { LazyMarkdownEditor } from "@/features/markdown/LazyMarkdownEditor";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import { DetailsChip, UpdateActions } from "@/features/tickets/Activity";
import { quoteOf } from "@/features/tickets/update-quote";
import { DocumentPicker } from "@/features/tickets/DocumentPicker";
import { NewUpdateDot } from "@/features/tickets/NewUpdateDot";
import { hasVisibleText } from "@/features/tickets/brief-text";
import { updateClampLines } from "@/features/tickets/update-clamp";
import { documents } from "@/features/documents/api";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import type { PlanFeedEntry, PlanUpdate } from "@/lib/api/plan-records";
import { plansClient } from "@/lib/api/plans";
import { formatDateTime } from "@/lib/format";
import { recordActorName } from "@/features/tickets/record-origin";
import { useInRecordTab } from "@/features/tabs/record-tab-context";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";
import { WaitingGate } from "@/components/ui/waiting";
import { useWaitingDelay } from "@/lib/waiting";
import { useContext } from "react";
import { eventActor, eventSentence } from "./plan-event-sentence";
import { usePlanFeed } from "./use-plan-record";
import "@/features/tickets/activity.css";

type Draft = { brief: string; details: string | null; support: string };
const emptyDraft: Draft = { brief: "", details: null, support: "" };
/**
 * Unposted updates by Plan id. They outlive this component, so opening a ticket
 * beside the Plan (which unmounts the column) never loses typed text.
 */
const drafts = new Map<string, Draft>();
/** Plans with a post in flight: the guard outlives a remount of the composer. */
const posting = new Set<string>();
const hasDraft = (draft: Draft) =>
  draft.brief !== "" || draft.details !== null || draft.support !== "";

type View = "updates" | "all";

/**
 * Activity: the Plan's own updates and, under All, the automatic Plan events.
 * Member tickets' activity is never here. The composer is one line until
 * opened; an archived Plan stays writable.
 */
export function PlanActivity({
  planId,
  archived,
  updateCount,
  folded,
  composeRequest,
  isNew,
  onPosted,
  onChanged,
}: {
  planId: string;
  archived: boolean;
  updateCount: number;
  /** Nothing yet and nothing asked for: the section is not drawn. */
  folded: boolean;
  /** Bump to open the composer and focus it (the R key, the add row). */
  composeRequest: number;
  /** Whether an update arrived since the person last looked. */
  isNew: (update: PlanUpdate) => boolean;
  onPosted: (update: PlanUpdate) => void;
  onChanged: () => void;
}) {
  const headingId = useId();
  const postHintId = useId();
  const statusLine = useStatusLine();
  const editingHarness = useEditingHarness();
  const openDocument = useContext(DocumentNavigation);
  const [view, setView] = useState<View>("all");
  const feed = usePlanFeed(planId, view === "updates");
  const [saved, setSaved] = useState<Draft>(
    () => drafts.get(planId) ?? emptyDraft,
  );
  const savedRef = useRef(saved);
  const [composing, setComposing] = useState(() => hasDraft(saved));
  const [focusUpdate, setFocusUpdate] = useState(0);
  const [focusDetails, setFocusDetails] = useState(false);
  const [seenRequest, setSeenRequest] = useState(composeRequest);
  if (seenRequest !== composeRequest) {
    setSeenRequest(composeRequest);
    setComposing(true);
    setFocusUpdate((count) => count + 1);
  }
  const [error, setError] = useState<FailureDescription | null>(null);
  const [deleteError, setDeleteError] = useState<FailureDescription | null>(
    null,
  );
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const busy = useRef(false);
  const [edit, setEdit] = useState<{ id: string; content: string } | null>(
    null,
  );
  const [supportTitle, setSupportTitle] = useState("");
  const [supportFailure, setSupportFailure] = useState<{
    id: string;
    failure: FailureDescription;
  } | null>(null);
  const [supportAttempt, setSupportAttempt] = useState(0);
  const [picking, setPicking] = useState(false);
  const [controlsHost, setControlsHost] = useState<HTMLSpanElement | null>(
    null,
  );
  const [controlsOwner, setControlsOwner] = useState<"brief" | "details">(
    "brief",
  );
  const [editControlsHost, setEditControlsHost] =
    useState<HTMLSpanElement | null>(null);
  const composerRef = useRef<HTMLFormElement>(null);
  const replied = useRef(false);

  function updateDraft(patch: Partial<Draft>) {
    const next = { ...savedRef.current, ...patch };
    savedRef.current = next;
    setSaved(next);
    if (hasDraft(next)) drafts.set(planId, next);
    else drafts.delete(planId);
  }
  const { brief: draft, details: detailsValue, support } = saved;
  const supportError =
    supportFailure?.id === support ? supportFailure.failure : null;
  const showDetails = detailsValue !== null;
  useEffect(() => {
    if (!support) return;
    let current = true;
    void documents
      .show(support)
      .then((document) => {
        if (!current) return;
        setSupportTitle(document.title || document.heading || "Document");
        setSupportFailure((failure) =>
          failure?.id === support ? null : failure,
        );
      })
      .catch((reason: unknown) => {
        if (current)
          setSupportFailure({
            id: support,
            failure: describeFailure(reason, "load the attached Document"),
          });
      });
    return () => {
      current = false;
    };
  }, [support, supportAttempt]);

  function refresh() {
    onChanged();
  }
  async function post(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (
      event.target !== event.currentTarget ||
      busy.current ||
      posting.has(planId) ||
      !hasVisibleText(draft)
    )
      return;
    busy.current = true;
    posting.add(planId);
    const submitted = savedRef.current;
    setPending(true);
    setError(null);
    try {
      const update = await plansClient.addUpdate(
        planId,
        draft,
        showDetails ? detailsValue : null,
        support || null,
      );
      // Text typed while the post was in flight stays as the next draft,
      // including text typed into a composer that replaced this one.
      const shared = drafts.get(planId) ?? emptyDraft;
      if (savedRef.current === submitted && shared === submitted) {
        updateDraft(emptyDraft);
        setComposing(false);
      }
      onPosted(update);
      refresh();
    } catch (reason) {
      setError(describeFailure(reason, "post the update"));
    } finally {
      busy.current = false;
      posting.delete(planId);
      setPending(false);
    }
  }
  async function saveEdit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (
      event.target !== event.currentTarget ||
      !edit ||
      busy.current ||
      !hasVisibleText(edit.content)
    )
      return;
    busy.current = true;
    setPending(true);
    setError(null);
    try {
      await plansClient.editUpdate(planId, edit.id, edit.content);
      setEdit(null);
      refresh();
    } catch (reason) {
      setError(describeFailure(reason, "save the update"));
    } finally {
      busy.current = false;
      setPending(false);
    }
  }
  async function remove(update: PlanUpdate) {
    if (busy.current) return;
    busy.current = true;
    setPending(true);
    setDeleteError(null);
    try {
      await plansClient.deleteUpdate(planId, update.id);
      setConfirmDelete(null);
      statusLine.show({
        message: update.supporting_document_id
          ? "Deleted the update. Its details stay in Documents."
          : "Deleted the update",
      });
      refresh();
    } catch (reason) {
      setDeleteError(describeFailure(reason, "delete the update"));
    } finally {
      busy.current = false;
      setPending(false);
    }
  }
  function reply(brief: string) {
    const base = hasVisibleText(draft) ? `${draft.trimEnd()}\n\n` : "";
    setComposing(true);
    updateDraft({ brief: `${base}> Re: ${quoteOf(brief)}\n\n` });
    replied.current = true;
    window.requestAnimationFrame(() =>
      composerRef.current?.scrollIntoView?.({ block: "nearest" }),
    );
  }
  const submitKey = (event: KeyboardEvent<HTMLFormElement>) => {
    if (
      event.key === "Enter" &&
      (event.metaKey || event.ctrlKey) &&
      !event.shiftKey &&
      !event.altKey &&
      !event.nativeEvent.isComposing
    ) {
      event.preventDefault();
      event.stopPropagation();
      event.currentTarget.requestSubmit();
    }
  };

  const entries = (feed.entries ?? [])
    .slice()
    .sort((a, b) => stamp(b).localeCompare(stamp(a)));
  const slow = useWaitingDelay(
    feed.loading && entries.length === 0,
    `${planId}:${view}`,
  );
  // A Tab reads as the design does: "Write an update…", "Codex · 12m".
  const inTab = useInRecordTab();
  const prompt = archived
    ? "Write a follow-up Plan update…"
    : inTab
      ? "Write an update…"
      : "Write a Plan update…";
  const hasText = hasVisibleText(draft);
  const updateActions = {
    disabled: pending,
    editing: Boolean(edit),
    confirmingId: confirmDelete,
    failure: deleteError,
    onReply: reply,
    onEdit: (update: PlanUpdate) =>
      setEdit({ id: update.id, content: update.brief }),
    onConfirm: (id: string, open: boolean) => {
      if (open) setDeleteError(null);
      setConfirmDelete(open ? id : null);
    },
    onDelete: (update: PlanUpdate) => void remove(update),
    focusReplied: () => {
      if (!replied.current) return false;
      replied.current = false;
      setFocusUpdate((count) => count + 1);
      return true;
    },
  };
  const plus = !showDetails && !support && (
    <Popover open={picking} onOpenChange={setPicking}>
      <DropdownMenu>
        <PopoverAnchor asChild>
          <DropdownMenuTrigger asChild>
            <IconButton
              type="button"
              label="Add details or a Document"
              disabled={pending}
            >
              <Plus aria-hidden="true" />
            </IconButton>
          </DropdownMenuTrigger>
        </PopoverAnchor>
        <DropdownMenuContent align="end">
          <DropdownMenuItem
            onSelect={() => {
              updateDraft({ details: "" });
              setPicking(false);
              setFocusDetails(true);
            }}
          >
            <FileText aria-hidden="true" />
            Add details
          </DropdownMenuItem>
          <DropdownMenuItem
            onSelect={() => window.setTimeout(() => setPicking(true), 0)}
          >
            <Link2 aria-hidden="true" />
            Use a Document as details…
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      <PopoverContent variant="list" align="end" aria-label="Choose a Document">
        <DocumentPicker
          onPick={(picked) => {
            updateDraft({ support: picked.id });
            setSupportTitle(picked.heading);
            setPicking(false);
            setFocusUpdate((count) => count + 1);
          }}
        />
      </PopoverContent>
    </Popover>
  );

  // "Earlier" divides what is new from the first entry after it.
  let dividerAt = -1;
  for (let index = 0, sawNew = false; index < entries.length; index += 1) {
    const entry = entries[index]!;
    if (entry.type === "authored" && isNew(entry.update)) sawNew = true;
    else if (sawNew) {
      dividerAt = index;
      break;
    }
  }
  const rows = entries.map((entry, index) => {
    const fresh = entry.type === "authored" && isNew(entry.update);
    const divider = index === dividerAt && (
      <li key="earlier" className="activity-new-divider activity-muted">
        <span>Earlier</span>
      </li>
    );
    if (entry.type === "automatic") {
      const { event } = entry;
      const { text, detail } = eventSentence(event);
      return (
        <Fragment key={`event-${event.id}`}>
          {divider}
          <EventRow
            icon={History}
            time={<Time value={event.occurred_at} format="ago" />}
          >
            <strong>{eventActor(event)}</strong> {text}
            {detail && (
              <span className="plan-record-event-detail"> {detail}</span>
            )}
          </EventRow>
        </Fragment>
      );
    }
    const { update } = entry;
    const author = inTab
      ? (recordActorName(update.editing_agent) ?? "You")
      : (update.editing_agent ?? "You");
    const harness = editingHarness(update.editing_agent);
    const edited = update.updated_at !== update.reported_at;
    return (
      <Fragment key={`update-${update.id}`}>
        {divider}
        <CommentRow
          icon={
            inTab ? MessageCircle : update.editing_agent ? Bot : MessageSquare
          }
          mark={
            harness && !inTab ? (
              <HarnessMark harness={harness} name={author} decorative />
            ) : undefined
          }
          label={`Update by ${author}`}
          data-update-id={update.id}
          data-open={confirmDelete === update.id || undefined}
          header={
            <span className="activity-author">
              <strong>{author}</strong>
              <span aria-hidden="true">·</span>
              <Time
                value={update.reported_at}
                format={inTab ? "compact" : "ago"}
              />
              {fresh && <NewUpdateDot />}
              {edited && (
                <>
                  <span aria-hidden="true">·</span>
                  <Tooltip
                    content={`Edited ${formatDateTime(update.updated_at)}`}
                  >
                    <span tabIndex={0}>edited</span>
                  </Tooltip>
                </>
              )}
            </span>
          }
          actions={
            edit?.id !== update.id && (
              <UpdateActions {...updateActions} note={update} />
            )
          }
        >
          {edit?.id === update.id ? (
            <form
              className="activity-edit"
              aria-label="Edit update"
              onSubmit={(event) => void saveEdit(event)}
              onKeyDown={submitKey}
            >
              <LazyMarkdownEditor
                key={update.id}
                recoveryOwner={`plan-update-edit:${planId}`}
                label="Edit update"
                value={edit.content}
                onChange={(content) => setEdit({ ...edit, content })}
                readOnly={pending}
                chromeHost={editControlsHost}
                autoFocus
              />
              <div className="activity-composer-row">
                <span ref={setEditControlsHost} className="activity-controls" />
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  disabled={pending}
                  onClick={() => setEdit(null)}
                >
                  Cancel edit
                </Button>
                <Button
                  type="submit"
                  size="sm"
                  disabled={pending || !hasVisibleText(edit.content)}
                >
                  {pending ? "Saving…" : "Save update"}
                </Button>
              </div>
            </form>
          ) : (
            <div className="markdown-preview activity-note">
              <Clamp
                lines={updateClampLines(
                  update.brief,
                  view === "updates" ? 6 : 8,
                )}
              >
                <MarkdownDocument source={update.brief} attachmentCards />
              </Clamp>
            </div>
          )}
          {update.supporting_document_id && (
            <DetailsChip
              info={update.details ?? undefined}
              headingOnly
              open={() => openDocument?.(update.supporting_document_id!)}
            />
          )}
        </CommentRow>
      </Fragment>
    );
  });

  if (folded && !composing) return null;
  return (
    <section
      className="activity plan-record-section"
      id={`plan-record-activity-${planId}`}
      aria-labelledby={headingId}
    >
      <SectionHeader
        level={2}
        title="Activity"
        titleId={headingId}
        focusTarget
        count={updateCount || undefined}
        actions={
          <SegmentedControl
            aria-label="Show activity"
            variant="section"
            value={view}
            onValueChange={setView}
            options={[
              { value: "updates", label: "Updates" },
              { value: "all", label: "All" },
            ]}
          />
        }
      />
      {!composing && error && <FailureAlert size="compact" failure={error} />}
      {feed.failure && (
        <FailureAlert
          size="compact"
          failure={feed.failure}
          onRetry={feed.reload}
        />
      )}
      <Card asChild variant="composer">
        <form
          ref={composerRef}
          className="activity-composer"
          data-open={composing || undefined}
          aria-label="Write an update"
          onFocusCapture={(event) => {
            if (!(event.target instanceof HTMLElement)) return;
            if (event.target.closest(".activity-details"))
              setControlsOwner("details");
            else if (event.target.closest(".markdown-editor"))
              setControlsOwner("brief");
          }}
          onSubmit={(event) => void post(event)}
          onKeyDown={submitKey}
        >
          {composing ? (
            <>
              <LazyMarkdownEditor
                recoveryOwner={`plan-update:${planId}`}
                label="New update"
                placeholder={prompt}
                value={draft}
                onChange={(brief) => updateDraft({ brief })}
                readOnly={pending}
                focusRequest={focusUpdate}
                chromeHost={controlsOwner === "brief" ? controlsHost : null}
                controlsHidden={controlsOwner !== "brief"}
                paragraphAfterQuote
              />
              {showDetails && (
                <div className="activity-details">
                  <span className="activity-details-label">
                    <span>Details</span>
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      disabled={pending}
                      onClick={() => {
                        setFocusDetails(false);
                        setControlsOwner("brief");
                        updateDraft({ details: null });
                      }}
                    >
                      Remove details
                    </Button>
                  </span>
                  <LazyMarkdownEditor
                    chromeHost={
                      controlsOwner === "details" ? controlsHost : null
                    }
                    controlsHidden={controlsOwner !== "details"}
                    label="Details"
                    recoveryOwner={`plan-update:${planId}:details`}
                    placeholder="Technical notes, logs or Markdown. Kept as a Document with this update."
                    value={detailsValue}
                    onChange={(details) => updateDraft({ details })}
                    readOnly={pending}
                    autoFocus={focusDetails}
                  />
                </div>
              )}
              {support && (
                <div className="activity-attached">
                  <Badge variant="record">
                    <FileText aria-hidden="true" />
                    <span className="truncate">
                      {supportTitle || "Document"}
                    </span>
                    <button
                      type="button"
                      data-slot="badge-remove"
                      aria-label="Remove attached Document"
                      onClick={() => updateDraft({ support: "" })}
                    >
                      <X aria-hidden="true" />
                    </button>
                  </Badge>
                </div>
              )}
              <FloatingEditBar
                status={hasDraft(saved) ? "Not posted yet" : ""}
                controlsRef={setControlsHost}
                feedback={
                  (supportError || error) && (
                    <>
                      {supportError && (
                        <FailureAlert
                          size="compact"
                          failure={supportError}
                          onRetry={() =>
                            setSupportAttempt((count) => count + 1)
                          }
                        />
                      )}
                      {error && (
                        <FailureAlert
                          size="compact"
                          failure={error}
                          onRetry={() => composerRef.current?.requestSubmit()}
                        />
                      )}
                    </>
                  )
                }
                actions={
                  <>
                    {plus}
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      disabled={pending}
                      onClick={() => {
                        if (hasDraft(saved)) updateDraft(emptyDraft);
                        setPicking(false);
                        setComposing(false);
                      }}
                    >
                      {hasDraft(saved) ? "Discard draft" : "Cancel"}
                    </Button>
                    <Button
                      type="button"
                      size="sm"
                      disabled={pending || !hasText}
                      aria-describedby={!hasText ? postHintId : undefined}
                      onClick={() => composerRef.current?.requestSubmit()}
                    >
                      {pending ? "Saving…" : "Post update"}
                      {!pending && (
                        <Kbd tone="inverted" aria-hidden="true">
                          {shortcutLabel("update-post")}
                        </Kbd>
                      )}
                    </Button>
                    <span id={postHintId} className="sr-only">
                      Write an update to post.
                    </span>
                  </>
                }
              />
            </>
          ) : (
            <button
              type="button"
              className="activity-composer-idle"
              aria-keyshortcuts={ariaKeyShortcuts("ticket-update")}
              onClick={() => {
                setComposing(true);
                setFocusUpdate((count) => count + 1);
              }}
            >
              <span className="activity-composer-prompt">
                <MessageSquare aria-hidden="true" />
                <span>{prompt}</span>
              </span>
              <Kbd aria-hidden="true">{shortcutLabel("ticket-update")}</Kbd>
            </button>
          )}
        </form>
      </Card>
      {feed.loading && entries.length === 0 ? (
        <WaitingGate when={slow} label="Loading activity">
          <Skeleton className="h-12" />
        </WaitingGate>
      ) : entries.length === 0 && !feed.failure ? (
        <EmptyState
          size="inline"
          plain
          description="No Plan updates yet. Post check-ins and handoffs here; member ticket activity stays in the Tickets rail."
        />
      ) : (
        rows.length > 0 && (
          <Timeline aria-label="Plan activity timeline">{rows}</Timeline>
        )
      )}
      {feed.more && (
        <Pager
          noun="activity"
          loading={feed.loadingMore}
          onMore={feed.showMore}
        />
      )}
    </section>
  );
}

function stamp(entry: PlanFeedEntry): string {
  return entry.type === "authored"
    ? entry.update.reported_at
    : entry.event.occurred_at;
}
