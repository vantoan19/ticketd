import { RecordAgentFace } from "@/features/agents/RecordAgentFace";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { quoteOf } from "./update-quote";
import { providerName } from "@/lib/api/sources";
import { useSources } from "@/features/settings/sources/use-sources";
import { useWorkspaceFieldColumns } from "./workspace-fields";
import { ConfirmPopover } from "@/components/ui/confirm-popover";
import { onTicketUpdate } from "./activity-composer-request";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useEditingHarness } from "@/features/chats/editing-harness";
import { Pager } from "@/components/ui/pager";
import { SectionHeader } from "@/components/ui/section-header";
import { Tooltip } from "@/components/ui/tooltip";
import { documents } from "@/features/documents/api";
import { DocumentPicker } from "./DocumentPicker";
import { useInRecordTab } from "@/features/tabs/record-tab-context";
import {
  originActor,
  originContext,
  recordActorName,
  updateAuthor,
} from "./record-origin";
import { hasVisibleText } from "./brief-text";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { DocumentNavigation } from "@/features/documents/navigation";
import {
  Fragment,
  memo,
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type FormEvent,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { useSteady } from "@/lib/steady";
import type { RecordClickOptions } from "@/features/tabs/record-tab-navigation";
import { LazyMarkdownEditor } from "@/features/markdown/LazyMarkdownEditor";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import { chatSource } from "@/features/chats/quotes";
import { Alert, AlertActions, AlertDescription } from "@/components/ui/alert";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { Card } from "@/components/ui/card";
import { Kbd } from "@/components/ui/kbd";
import { Count } from "@/components/ui/count";
import { Clamp } from "@/components/ui/disclosure";
import { Time } from "@/components/ui/time";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert } from "@/components/ui/failure-alert";
import { useWaitingDelay } from "@/lib/waiting";
import { useStatusLine } from "@/components/ui/use-status-line";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
} from "@/components/ui/popover";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { useMenuParts } from "@/components/ui/menu-parts";
import { useCopyText } from "@/components/ui/use-copy-text";
import { Bot, MessageSquare } from "@/lib/icons";
import { m } from "motion/react";
import { Presence } from "@/components/ui/motion";
import { exitTransition } from "@/lib/motion-tokens";
import { Badge } from "@/components/ui/badge";
import {
  CommentRow,
  EventRow,
  EventGroup,
  SpineRow,
  Timeline,
} from "@/components/ui/timeline";
import {
  client,
  type AuthoredActivity,
  type ActivityFeedEntry,
  type Project,
} from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";
import { changeSummary, historySentence } from "./history-sentence";
import type { Entry } from "@/lib/api/history";
import { historyIcon } from "./history-icon";
import { attribution } from "./ticket-source";
import type { CreditedSubAgent } from "@/lib/api/credit";
import { useChatRequests } from "@/features/chats/chat-contexts";
import { formatDateTime, plural } from "@/lib/format";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";
import { revealFocusedInDetail, revealInDetail } from "./detail-scroll";
import { ActivityScrollSection } from "./ActivityScrollSection";
import { z } from "zod";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { editedUpdateFills, useOpenTicket } from "./open-ticket";
import { UpdatePictures } from "./UpdatePictures";
import {
  lonePictureCount,
  splitGallery,
  updateClampLines,
} from "./update-clamp";
import { dayHeadings } from "./update-days";
import { NewUpdateDot } from "./NewUpdateDot";
import { LatestUpdateSpineNode } from "./LatestUpdate";
import { isNewUpdate } from "./ticket-seen-time";
import type { LatestUpdate } from "@/lib/api/progress";
import {
  DraftRecoveryGate,
  useDraftRecovery,
} from "@/lib/draft-recovery-context";
import "./activity.css";

/**
 * Unsubmitted update drafts by ticket identity. They outlive this component so
 * switching tickets, or the detail remounting, never loses typed text.
 */
type Draft = {
  brief: string;
  /** Null while the update has no details section. */
  details: string | null;
  /** The id of an existing Document attached to the update, or "". */
  support: string;
  replyTo?: string | undefined;
};
const recoveryDraftSchema = z.object({
  brief: z.string(),
  details: z.string().nullable(),
  support: z.string(),
  replyTo: z.string().optional(),
});
const editDraftSchema = z.object({
  id: z.string(),
  original: z.string(),
  content: z.string(),
});
const requestSchema = z.object({ payload: z.string(), id: z.string() });
const drafts = new Map<string, Draft>();
const noFeed: ActivityFeedEntry[] = [];
const DRAFT_RECOVERY_DEBOUNCE_MS = 250;
const activityViewKey = "ticketd:activity-view";
type ActivityView = "all" | "updates";
const activityViewChanged = "ticketd:activity-view-changed";
let unsavedActivityView: ActivityView | undefined;

function activityRowTransform(_values: unknown, transform: string) {
  return transform && transform !== "none"
    ? `var(--activity-row-transform, ${transform})`
    : transform;
}

function readActivityView(fallback: ActivityView = "updates"): ActivityView {
  if (unsavedActivityView) return unsavedActivityView;
  const stored = localValue(activityViewKey);
  return stored === "all" || stored === "updates" ? stored : fallback;
}

function chooseActivityView(view: ActivityView) {
  try {
    localStorage.setItem(activityViewKey, view);
    unsavedActivityView = undefined;
  } catch {
    unsavedActivityView = view;
  }
  window.dispatchEvent(new Event(activityViewChanged));
}

function subscribeActivityView(change: () => void) {
  window.addEventListener(activityViewChanged, change);
  return () => window.removeEventListener(activityViewChanged, change);
}
const draftKey = (reference: string) => `ticketd:activity-draft:${reference}`;

/** A failure on this device's draft storage: plain words, nothing for Details. */
function draftFailure(title: string, text: string): FailureDescription {
  return { code: "failed", title, sentence: text, action: null, details: "" };
}
// Earlier versions kept details and the attachment under their own keys.
const legacyDetailKey = (reference: string) =>
  `ticketd:activity-details:${reference}`;
const legacySupportKey = (reference: string) =>
  `ticketd:activity-support:${reference}`;

function localValue(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function parseDraft(raw: string): Draft {
  try {
    const value: unknown = JSON.parse(raw);
    if (typeof value === "object" && value !== null && "brief" in value) {
      const { brief, details, support, replyTo } = value as Record<
        string,
        unknown
      >;
      return {
        brief: typeof brief === "string" ? brief : "",
        details: typeof details === "string" ? details : null,
        support: typeof support === "string" ? support : "",
        replyTo: typeof replyTo === "string" ? replyTo : undefined,
      };
    }
  } catch {
    /* A plain string is the earlier format: the brief alone. */
  }
  return { brief: raw, details: null, support: "" };
}

function loadDraft(reference: string): Draft {
  const raw = localValue(draftKey(reference));
  const base = raw !== null ? parseDraft(raw) : drafts.get(reference);
  return {
    brief: base?.brief ?? "",
    details: base?.details ?? localValue(legacyDetailKey(reference)),
    support: base?.support || (localValue(legacySupportKey(reference)) ?? ""),
    replyTo: base?.replyTo,
  };
}

const hasDraft = (draft: Draft) =>
  draft.brief !== "" || draft.details !== null || draft.support !== "";

type ActivityProps = {
  /** Opens the local discussion of one update. */
  onComment?: ((activityId: string) => void) | undefined;
  /** The view shown until the person picks one: a Tab opens on All. */
  defaultView?: ActivityView;
  composeOnOpen?: boolean;
  sourceName?: string | undefined;
  latestNoteId?: string | undefined;
  representedUpdate?: LatestUpdate | null;
  seenTime?: number | null;
  reference: string;
  ticketId?: string;
  projects: Project[];
  active: boolean;
  trashed: boolean;
  select?: (reference: string, options?: RecordClickOptions) => void;
  target?: { id: string; key: number } | null;
  plans?: Plan[];
};

/** Opens once stored recovery has loaded, so unsent updates come back with it. */
export function Activity(props: ActivityProps) {
  return (
    <DraftRecoveryGate>
      <RecoveredActivity {...props} />
    </DraftRecoveryGate>
  );
}

function RecoveredActivity({
  reference,
  ticketId = reference,
  projects,
  active,
  trashed,
  select,
  target,
  plans = [],
  sourceName,
  onComment,
  latestNoteId,
  representedUpdate,
  seenTime = null,
  composeOnOpen = false,
  defaultView = "updates",
}: ActivityProps) {
  const inTab = useInRecordTab();
  const recovery = useDraftRecovery();
  const targetId = target?.id;
  const targetKey = target?.key;
  const recoveryOwner = `activity:${ticketId}`;
  const statusLine = useStatusLine();
  const submitHint = shortcutLabel("update-post");
  const composerPrompt = sourceName
    ? `Write an update · not posted to ${sourceName}`
    : "Write an update…";
  const [deleteError, setDeleteError] = useState<FailureDescription | null>(
    null,
  );
  const section = useRef<ActivityScrollSection>(null);
  const revealedTarget = useRef<{ id: string; key: number } | null>(null);
  const { changed, record } = useOpenTicket();
  // Unmigrated readers below (Documents, Markdown) still follow the change signal.
  const revision = useWorkspaceChange();
  const view = useSyncExternalStore(subscribeActivityView, () =>
    readActivityView(defaultView),
  );
  const updates = useOpenTicket("activity", "updates", view === "updates");
  const readHistory = view === "updates" && updates.value?.length === 0;
  const all = useOpenTicket("activity", "all", view === "all" || readHistory);
  const activity = view === "updates" ? updates : all;
  const updateCount = useOpenTicket(
    "activityUpdateCount",
    view === "updates" && updates.more,
  );
  const note = useOpenTicket("activityNote", targetId);
  const targetNote: AuthoredActivity | null = note.value ?? null;
  // A target whose notice was dismissed by leaving the ticket stays dismissed
  // until a new target (a new key) is opened.
  const [leftTargetKey, setLeftTargetKey] = useState<number | undefined>();
  const [earlierOpen, setEarlierOpen] = useState(false);
  const [wasActive, setWasActive] = useState(active);
  const [wasReference, setWasReference] = useState(reference);
  if (wasActive !== active || wasReference !== reference) {
    setWasActive(active);
    setWasReference(reference);
    if (!active || wasReference !== reference) {
      setLeftTargetKey(targetKey);
      setEarlierOpen(false);
    }
  }
  const targetMissing =
    targetId !== undefined &&
    note.value === null &&
    (targetKey === undefined || leftTargetKey !== targetKey)
      ? targetId
      : null;
  const feed = activity.value ?? noFeed;
  const notes = useMemo(
    () =>
      feed.flatMap((item) => (item.type === "authored" ? [item.activity] : [])),
    [feed],
  );
  const historyFeed = readHistory ? (all.value ?? noFeed) : feed;
  const history = useMemo(
    () =>
      historyFeed.flatMap((item) => (item.type === "automatic" ? [item] : [])),
    [historyFeed],
  );
  const loading =
    (activity.value === undefined && activity.failure === null) ||
    (readHistory && all.value === undefined && all.failure === null);
  const [error, setError] = useState<FailureDescription | null>(null);
  const [editError, setEditError] = useState<FailureDescription | null>(null);
  const [saved, setSaved] = useState<Draft>(
    () =>
      recovery.read(recoveryOwner, recoveryDraftSchema) ??
      (recovery.active
        ? { brief: "", details: null, support: "" }
        : loadDraft(ticketId)),
  );
  const savedRef = useRef(saved);
  const draftPutTimer = useRef<number | null>(null);
  const draftDirty = useRef(false);
  const flushDraftRecovery = useCallback(() => {
    if (draftPutTimer.current !== null) {
      window.clearTimeout(draftPutTimer.current);
      draftPutTimer.current = null;
    }
    if (!draftDirty.current) return;
    draftDirty.current = false;
    if (!recovery.active) return;
    const current = savedRef.current;
    void recovery
      .put(
        recoveryOwner,
        hasDraft(current) ? current : null,
        [current.brief, current.details ?? ""].filter(Boolean),
      )
      .catch(() => {});
  }, [recovery, recoveryOwner]);
  const [composing, setComposing] = useState(
    () => composeOnOpen || hasDraft(saved),
  );
  const requestKey = `ticketd:activity-request:${ticketId}`;
  /** Changes part of the draft and keeps the whole draft, as one object, on this device. */
  function updateDraft(patch: Partial<Draft>) {
    const next = { ...savedRef.current, ...patch };
    savedRef.current = next;
    setSaved(next);
    if (recovery.active) {
      if (!hasDraft(next)) {
        if (draftPutTimer.current !== null) {
          window.clearTimeout(draftPutTimer.current);
          draftPutTimer.current = null;
        }
        draftDirty.current = false;
        void recovery.put(recoveryOwner, null, []).catch(() => {});
        return;
      }
      draftDirty.current = true;
      if (draftPutTimer.current !== null) {
        window.clearTimeout(draftPutTimer.current);
      }
      draftPutTimer.current = window.setTimeout(
        flushDraftRecovery,
        DRAFT_RECOVERY_DEBOUNCE_MS,
      );
      return;
    }
    try {
      if (hasDraft(next)) {
        drafts.set(ticketId, next);
        localStorage.setItem(draftKey(ticketId), JSON.stringify(next));
      } else {
        drafts.delete(ticketId);
        localStorage.removeItem(draftKey(ticketId));
      }
      localStorage.removeItem(legacyDetailKey(ticketId));
      localStorage.removeItem(legacySupportKey(ticketId));
      if (patch.support !== undefined) localStorage.removeItem(requestKey);
    } catch {
      setError(
        draftFailure(
          "Couldn't save the unpublished update on this device",
          "Copy it before you close ticketd.",
        ),
      );
    }
  }
  const [edit, setEdit] = useState<{
    id: string;
    original: string;
    content: string;
  } | null>(() => recovery.read(`activity-edit:${ticketId}`, editDraftSchema));
  const editRef = useRef(edit);
  useLayoutEffect(() => {
    editRef.current = edit;
  }, [edit]);
  const editPutTimer = useRef<number | null>(null);
  const editDirty = useRef(false);
  const flushEditRecovery = useCallback(() => {
    if (editPutTimer.current !== null) {
      window.clearTimeout(editPutTimer.current);
      editPutTimer.current = null;
    }
    if (!editDirty.current) return;
    editDirty.current = false;
    const current = editRef.current;
    void recovery
      .put(
        `activity-edit:${ticketId}`,
        current,
        current ? [current.content] : [],
      )
      .catch(() => {});
  }, [recovery, ticketId]);
  useEffect(() => {
    if (edit === null) {
      if (editPutTimer.current !== null) {
        window.clearTimeout(editPutTimer.current);
        editPutTimer.current = null;
      }
      editDirty.current = false;
      void recovery.put(`activity-edit:${ticketId}`, null, []).catch(() => {});
      return;
    }
    editDirty.current = true;
    if (editPutTimer.current !== null) {
      window.clearTimeout(editPutTimer.current);
    }
    editPutTimer.current = window.setTimeout(
      flushEditRecovery,
      DRAFT_RECOVERY_DEBOUNCE_MS,
    );
  }, [edit, flushEditRecovery, recovery, ticketId]);
  // Write the draft once more as the page goes away, so a quick quit keeps it.
  useEffect(() => {
    const flush = () => {
      flushDraftRecovery();
      flushEditRecovery();
      if (recovery.active) return;
      try {
        if (hasDraft(savedRef.current))
          localStorage.setItem(
            draftKey(ticketId),
            JSON.stringify(savedRef.current),
          );
      } catch {
        /* The draft stays in memory. */
      }
    };
    window.addEventListener("pagehide", flush);
    window.addEventListener("ticketd:window-closing", flush);
    document.addEventListener("visibilitychange", flush);
    return () => {
      window.removeEventListener("pagehide", flush);
      window.removeEventListener("ticketd:window-closing", flush);
      document.removeEventListener("visibilitychange", flush);
      flushDraftRecovery();
      flushEditRecovery();
    };
  }, [ticketId, recovery, flushDraftRecovery, flushEditRecovery]);
  function clearDraft() {
    updateDraft({ brief: "", details: null, support: "", replyTo: undefined });
    if (recovery.active) {
      void recovery.put(requestKey, null, []).catch(() => {});
      return;
    }
    try {
      localStorage.removeItem(requestKey);
    } catch {
      setError(
        draftFailure(
          "Couldn't clear the unpublished update on this device",
          "It may come back the next time this ticket opens.",
        ),
      );
    }
  }
  const draft = saved.brief;
  const details = saved.details ?? "";
  const showDetails = saved.details !== null;
  const support = saved.support;
  const setDraft = (brief: string) => updateDraft({ brief });
  const setDetails = (value: string) => updateDraft({ details: value });
  const setSupport = (value: string) => updateDraft({ support: value });
  const [supportTitle, setSupportTitle] = useState("");
  /** What each update's details Document is called and whether it is in Trash. */
  const [detailDocuments, setDetailDocuments] = useState<
    Record<string, { heading: string; trashed: boolean; attached: boolean }>
  >({});
  const detailReads = useRef<{ revision: number; ids: Set<string> }>(null);
  const [picking, setPicking] = useState(false);
  const [controlsOwner, setControlsOwner] = useState<"brief" | "details">(
    "brief",
  );
  const composerRef = useRef<HTMLFormElement>(null);
  // Where the editors put their controls: the composer's and the edit's bottom row.
  const [controlsHost, setControlsHost] = useState<HTMLSpanElement | null>(
    null,
  );
  const [editControlsHost, setEditControlsHost] =
    useState<HTMLSpanElement | null>(null);
  // Bumped to put the caret in the update editor / the new Details editor.
  const [focusUpdate, setFocusUpdate] = useState(composeOnOpen ? 1 : 0);
  const [focusDetails, setFocusDetails] = useState(false);
  const [pending, setPending] = useState(false);
  const replied = useRef(false);
  const replyTrigger = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    if (composing || pending || !active || !replyTrigger.current) return;
    const trigger = replyTrigger.current;
    replyTrigger.current = null;
    if (trigger.isConnected) trigger.focus();
    else composerRef.current?.querySelector("button")?.focus();
  }, [active, composing, pending]);
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const openDocument = useContext(DocumentNavigation);
  useEffect(() => {
    if (!active || !support) return;
    let current = true;
    void documents
      .show(support)
      .then((document) => {
        if (current)
          setSupportTitle(document.title || document.heading || "Document");
      })
      .catch((reason: unknown) => {
        if (current)
          setError(describeFailure(reason, "load the attached Document"));
      });
    return () => {
      current = false;
    };
  }, [active, support]);
  const busy = useRef(false);
  function startDetails() {
    setDetails("");
    setPicking(false);
    setFocusDetails(true);
  }
  function reply(brief: string, id?: string, trigger?: HTMLElement | null) {
    if (busy.current) return;
    if (!id || id !== saved.replyTo || !hasVisibleText(draft)) {
      const base = hasVisibleText(draft) ? `${draft.trimEnd()}\n\n` : "";
      updateDraft({ brief: `${base}> Re: ${quoteOf(brief)}\n\n`, replyTo: id });
    }
    replyTrigger.current =
      trigger ?? (id ? (section.current?.replyButton(id) ?? null) : null);
    setComposing(true);
    setFocusUpdate((count) => count + 1);
    replied.current = true;
  }
  useEffect(() => {
    if (!active || trashed) return;
    return onTicketUpdate(reference, (quote) => {
      if (quote) reply(quote);
      else {
        setComposing(true);
        setFocusUpdate((count) => count + 1);
      }
    });
  });
  const post = (event: FormEvent<HTMLFormElement>) => save(event, null);
  const saveEdit = (event: FormEvent<HTMLFormElement>) => save(event, edit);
  async function save(
    event: FormEvent<HTMLFormElement>,
    edit: { id: string; original: string; content: string } | null,
  ) {
    event.preventDefault();
    if (
      event.target !== event.currentTarget ||
      busy.current ||
      trashed ||
      !hasVisibleText(edit ? edit.content : draft)
    )
      return;
    const focusedInComposer =
      !edit && Boolean(composerRef.current?.contains(document.activeElement));
    busy.current = true;
    setPending(true);
    if (edit) setEditError(null);
    else setError(null);
    let reported: Promise<void> | null = null;
    try {
      flushDraftRecovery();
      flushEditRecovery();
      await recovery.flush();
      if (edit) {
        const updated = await client.editActivity(
          reference,
          edit.id,
          edit.content,
        );
        // Reported as soon as it is saved, with the saved update: the pane
        // shows it through the cache whatever the draft store does next.
        reported = changed(undefined, editedUpdateFills(record, updated));
      } else {
        const payload = JSON.stringify([
          reference,
          draft,
          showDetails ? details : null,
          support || null,
        ]);
        const previous = recovery.active
          ? JSON.stringify(recovery.read(requestKey, requestSchema))
          : localValue(requestKey);
        let requestId: string = crypto.randomUUID();
        if (previous) {
          try {
            const saved: unknown = JSON.parse(previous);
            if (
              typeof saved === "object" &&
              saved !== null &&
              "payload" in saved &&
              "id" in saved &&
              saved.payload === payload &&
              typeof saved.id === "string"
            )
              requestId = saved.id;
          } catch {
            /* Replace malformed local state. */
          }
        }
        if (recovery.active)
          await recovery.put(requestKey, { payload, id: requestId }, []);
        else
          try {
            localStorage.setItem(
              requestKey,
              JSON.stringify({ payload, id: requestId }),
            );
          } catch {
            /* The retry id is best effort; a full store must not block posting. */
          }
        await client.addActivityWithDetails(
          reference,
          draft,
          showDetails ? details : null,
          support || null,
          requestId,
        );
      }
      if (edit) {
        // The edit is saved: a draft store that fails to drop its draft is not
        // a failure to save (the draft is dropped again when the editor closes).
        await recovery
          .put(`activity-edit:${ticketId}`, null, [])
          .catch(() => {});
        setEdit(null);
        setEditError(null);
      } else {
        clearDraft();
        if (recovery.active) await recovery.put(requestKey, null, []);
        setComposing(false);
      }
      await (reported ?? changed());
    } catch (reason) {
      const failure = describeFailure(
        reason,
        edit ? "save the update" : "post the update",
      );
      if (edit) {
        setEditError(failure);
      } else {
        setError(failure);
        if (focusedInComposer) restoreComposerFocus();
      }
    } finally {
      busy.current = false;
      setPending(false);
    }
  }
  function restoreComposerFocus() {
    const focusEditor = () => {
      const form = composerRef.current;
      if (!form) return;
      if (
        document.activeElement &&
        document.activeElement !== document.body &&
        form.contains(document.activeElement)
      )
        return;
      if (controlsOwner === "details") {
        form
          .querySelector<HTMLElement>(
            ".activity-details .cm-content, .activity-details .rich-document, .activity-details textarea",
          )
          ?.focus();
      } else {
        const target = form.querySelector<HTMLElement>(
          ":scope > .markdown-editor .cm-content, :scope > .markdown-editor .rich-document, :scope > .markdown-editor textarea",
        );
        if (target) target.focus();
        else setFocusUpdate((count) => count + 1);
      }
    };
    focusEditor();
    window.requestAnimationFrame(focusEditor);
  }
  async function remove(note: AuthoredActivity) {
    if (busy.current) return;
    busy.current = true;
    setPending(true);
    setDeleteError(null);
    try {
      await client.deleteActivity(reference, note.id);
      setConfirmDelete(null);
      // An outcome, said in the pane's status line, never inserted (DB-09).
      statusLine.show({
        message: note.supporting_document_id
          ? "Deleted the update. Its details stay in Documents."
          : "Deleted the update",
      });
      await changed();
    } catch (reason) {
      setDeleteError(describeFailure(reason, "delete the update"));
    } finally {
      busy.current = false;
      setPending(false);
    }
  }
  // A note reached from elsewhere may be older than the loaded page. Add it to
  // the same chronological list, and replace it with the paged copy when loaded.
  const availableNotes = useMemo(
    () =>
      active &&
      targetNote !== null &&
      targetId !== undefined &&
      targetNote.id === targetId &&
      !notes.some((note) => note.id === targetId)
        ? [...notes, targetNote]
        : notes,
    [active, targetNote, targetId, notes],
  );
  // Editing the stub reveals its full row, even when that row is off-page.
  const editedNote = useOpenTicket(
    "activityNote",
    active && edit && !availableNotes.some((note) => note.id === edit.id)
      ? edit.id
      : undefined,
  );
  const editedNoteValue = editedNote.value;
  const sortedNotes = useMemo(
    () =>
      [...availableNotes, ...(editedNoteValue ? [editedNoteValue] : [])].sort(
        (a, b) => b.reported_at.localeCompare(a.reported_at),
      ),
    [availableNotes, editedNoteValue],
  );
  const latest = sortedNotes[0];
  // An explicit update link or a saved edit must still reach the full row.
  const stub =
    representedUpdate &&
    representedUpdate.activity_id !== targetId &&
    representedUpdate.activity_id !== edit?.id &&
    (!latest ||
      latest.id === representedUpdate.activity_id ||
      latest.reported_at < representedUpdate.reported_at)
      ? representedUpdate
      : null;
  const latestBadgeId = stub?.activity_id ?? latest?.id ?? latestNoteId;
  const stubActivityId = stub?.activity_id;
  const pagedStubNote = useMemo(
    () => sortedNotes.find((note) => note.id === stubActivityId),
    [sortedNotes, stubActivityId],
  );
  const representedNote = useOpenTicket(
    "activityNote",
    active && !trashed && activity.value !== undefined && !pagedStubNote
      ? stub?.activity_id
      : undefined,
  );
  const stubNote = pagedStubNote ?? representedNote.value;
  const loadError =
    activity.failure ??
    (readHistory ? all.failure : null) ??
    note.failure ??
    editedNote.failure ??
    representedNote.failure ??
    updateCount.failure;
  const remaining = useMemo(
    () => sortedNotes.filter((note) => note.id !== stubActivityId),
    [sortedNotes, stubActivityId],
  );
  const recentNotes = useMemo(() => remaining.slice(0, 3), [remaining]);
  const totalUpdates = updateCount.value ?? notes.length;
  const earlierCount = Math.max(
    0,
    totalUpdates - Number(Boolean(pagedStubNote)) - recentNotes.length,
  );
  const currentUpdateCount = updateCount.current
    ? updateCount.value
    : undefined;
  const moreEarlier =
    updates.more &&
    (currentUpdateCount === undefined || notes.length < currentUpdateCount);
  const { failedMore, loadingMore, showMore } = updates;
  useEffect(() => {
    if (
      active &&
      view === "updates" &&
      earlierOpen &&
      moreEarlier &&
      !failedMore &&
      !loadingMore
    )
      showMore();
  }, [
    active,
    view,
    earlierOpen,
    moreEarlier,
    failedMore,
    loadingMore,
    showMore,
  ]);
  const activeReplyTo = composing ? saved.replyTo : undefined;
  const editId = edit?.id;
  const displayedNotes = useMemo(
    () =>
      view === "all" || earlierOpen
        ? remaining
        : remaining.filter(
            (note) =>
              recentNotes.includes(note) ||
              note.id === targetId ||
              note.id === activeReplyTo ||
              note.id === editId,
          ),
    [
      view,
      earlierOpen,
      remaining,
      recentNotes,
      targetId,
      activeReplyTo,
      editId,
    ],
  );
  const firstEarlierNote = useMemo(
    () => displayedNotes.find((note) => !recentNotes.includes(note)),
    [displayedNotes, recentNotes],
  );
  const detailIds = new Set(
    displayedNotes.flatMap((note) =>
      note.supporting_document_id ? [note.supporting_document_id] : [],
    ),
  );
  if (stub?.supporting_document_id) detailIds.add(stub.supporting_document_id);
  const detailIdsKey = [...detailIds].join(",");
  useEffect(() => {
    if (detailReads.current?.revision !== revision)
      detailReads.current = { revision, ids: new Set() };
    if (!active || !detailIdsKey) return;
    const reads = detailReads.current;
    for (const id of detailIdsKey.split(",")) {
      // Opening Earlier can add pages while earlier lookups are still in flight.
      if (reads.ids.has(id)) continue;
      reads.ids.add(id);
      void documents
        .show(id)
        .then((document) => {
          if (detailReads.current === reads)
            setDetailDocuments((previous) => ({
              ...previous,
              [id]: {
                heading: document.title || document.heading || "Document",
                trashed: document.trashed,
                // Generated details remember the update they came from.
                attached: !document.origin_brief,
              },
            }));
        })
        .catch(() => reads.ids.delete(id));
    }
  }, [active, detailIdsKey, revision]);
  useLayoutEffect(() => {
    if (!active || targetId === undefined || targetKey === undefined) {
      revealedTarget.current = null;
      return;
    }
    if (
      revealedTarget.current?.id === targetId &&
      revealedTarget.current.key === targetKey
    )
      return;
    const element = section.current?.selectedUpdate(targetId);
    if (!element) return;
    revealInDetail(element);
    element.focus({ preventScroll: true });
    // The arrival flash shows which update was asked for (P2).
    element.classList.add("ui-arrived");
    window.setTimeout(() => element.classList.remove("ui-arrived"), 1600);
    revealedTarget.current = { id: targetId, key: targetKey };
  }, [active, targetId, targetKey, feed, targetNote]);
  const hasTimelineEntries =
    Boolean(stub) ||
    displayedNotes.length > 0 ||
    (view === "all" && history.length > 0);
  const waitingActivity = useWaitingDelay(
    loading && !hasTimelineEntries && !stub,
    ticketId,
  );
  const hasText = hasVisibleText(draft);
  const postHintId = `post-hint-${ticketId}`;
  // ⌘↵ / Ctrl+Enter posts from anywhere in the frame (DB-10).
  const submitKey = (event: KeyboardEvent<HTMLFormElement>) => {
    if (
      saved.replyTo &&
      event.key === "Escape" &&
      !pending &&
      !event.defaultPrevented &&
      !event.nativeEvent.isComposing &&
      !picking
    ) {
      event.preventDefault();
      event.stopPropagation();
      setComposing(false);
      return;
    }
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
  // What "+" offers: details, or one of the person's Documents as details.
  const offerDetails = !showDetails && !support;
  const plus = offerDetails && (
    <Popover open={picking} onOpenChange={setPicking}>
      <DropdownMenu>
        <PopoverAnchor asChild>
          <DropdownMenuTrigger asChild>
            <IconButton
              type="button"
              label="Add details or a Document"
              disabled={pending}
            >
              <DesktopIcon name="Plus" />
            </IconButton>
          </DropdownMenuTrigger>
        </PopoverAnchor>
        <DropdownMenuContent align="end">
          <DropdownMenuItem onSelect={startDetails}>
            <DesktopIcon name="FileText" />
            Add details
          </DropdownMenuItem>
          <DropdownMenuItem
            // The picker opens once the menu has closed, under the same "+".
            onSelect={() => window.setTimeout(() => setPicking(true), 0)}
          >
            <DesktopIcon name="Link2" />
            Use a Document as details…
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      <PopoverContent variant="list" align="end" aria-label="Choose a Document">
        <DocumentPicker
          onPick={(picked) => {
            setSupport(picked.id);
            setSupportTitle(picked.heading);
            setPicking(false);
            setFocusUpdate((count) => count + 1);
          }}
        />
      </PopoverContent>
    </Popover>
  );
  /** The editor an update's row becomes while it is edited (DB-08). */
  const editForm = (
    edit: { id: string; original: string; content: string },
    savedBrief: string,
  ) => (
    <form
      className="activity-edit"
      aria-label="Edit update"
      onSubmit={(event) => void saveEdit(event)}
      onKeyDown={submitKey}
    >
      {savedBrief !== edit.original && (
        <Alert tone="attention" role="status">
          <AlertDescription>
            The saved update changed while you were editing.
          </AlertDescription>
          <AlertActions
            leading={
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={() =>
                  setEdit({
                    ...edit,
                    original: savedBrief,
                    content: savedBrief,
                  })
                }
              >
                Use saved version
              </Button>
            }
            trailing={
              <Button
                type="button"
                size="sm"
                onClick={() => setEdit({ ...edit, original: savedBrief })}
              >
                Keep my draft
              </Button>
            }
          />
        </Alert>
      )}
      <LazyMarkdownEditor
        attachmentTicketReference={reference}
        key={`${edit.id}:${edit.original}`}
        recoveryOwner={`activity-edit:${ticketId}`}
        label="Edit update"
        value={edit.content}
        onChange={(content) => setEdit({ ...edit, content })}
        readOnly={pending}
        chromeHost={editControlsHost}
        autoFocus
      />
      {editError && <FailureAlert size="compact" failure={editError} />}
      <div className="activity-composer-row">
        <span ref={setEditControlsHost} className="activity-controls" />
        <Button
          type="button"
          variant="ghost"
          size="sm"
          disabled={pending}
          onClick={() => {
            setEditError(null);
            setEdit(null);
          }}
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
  );
  const steadyReply = useSteady(reply);
  const steadyComment = useSteady((activityId: string) =>
    onComment?.(activityId),
  );
  const steadyEdit = useSteady((note: AuthoredActivity) => {
    setEditError(null);
    setEdit({ id: note.id, original: note.brief, content: note.brief });
  });
  const steadyConfirm = useSteady((id: string, open: boolean) => {
    if (open) setDeleteError(null);
    setConfirmDelete(open ? id : null);
  });
  const steadyDelete = useSteady((note: AuthoredActivity) => void remove(note));
  const steadyFocusReplied = useSteady(() => {
    if (!replied.current) return false;
    replied.current = false;
    setFocusUpdate((count) => count + 1);
    return true;
  });
  const steadyOpenDocument = useSteady((id: string) => openDocument?.(id));
  const steadyToggleEarlier = useSteady(() => setEarlierOpen((open) => !open));
  const steadySelect = useSteady((ref: string, options?: RecordClickOptions) =>
    select?.(ref, options),
  );
  const replyRowId =
    activeReplyTo &&
    (stub?.activity_id === activeReplyTo ||
      displayedNotes.some((note) => note.id === activeReplyTo))
      ? activeReplyTo
      : undefined;

  const composer = !trashed && (
    // One frame from the first frame (P16): idle it is a one-line field;
    // opened, it holds the editor and grows only downward as you type.
    <Card asChild variant="composer">
      <form
        ref={composerRef}
        className="activity-composer"
        data-open={composing || undefined}
        aria-label={replyRowId ? "Reply to update" : "Write an update"}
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
              attachmentTicketReference={reference}
              recoveryOwner={recoveryOwner}
              label="New update"
              placeholder={composerPrompt}
              value={draft}
              onChange={setDraft}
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
                      try {
                        localStorage.removeItem(requestKey);
                      } catch {
                        /* The retry id is best effort. */
                      }
                    }}
                  >
                    Remove details
                  </Button>
                </span>
                <LazyMarkdownEditor
                  attachmentTicketReference={reference}
                  chromeHost={controlsOwner === "details" ? controlsHost : null}
                  controlsHidden={controlsOwner !== "details"}
                  label="Details"
                  recoveryOwner={`${recoveryOwner}:details`}
                  placeholder="Technical notes, logs or Markdown. Kept as a Document with this update."
                  value={details}
                  onChange={setDetails}
                  readOnly={pending}
                  autoFocus={focusDetails}
                />
              </div>
            )}
            {support && (
              <div className="activity-attached">
                <Badge variant="record">
                  <DesktopIcon name="FileText" />
                  <span className="truncate">{supportTitle || "Document"}</span>
                  <button
                    type="button"
                    data-slot="badge-remove"
                    aria-label="Remove attached Document"
                    onClick={() => setSupport("")}
                  >
                    <DesktopIcon name="X" size={14} />
                  </button>
                </Badge>
              </div>
            )}
            {error && (
              <div className="activity-composer-feedback">
                <FailureAlert
                  size="compact"
                  failure={error}
                  onRetry={() => composerRef.current?.requestSubmit()}
                />
              </div>
            )}
            <div className="activity-composer-row">
              <span className="activity-caption">
                {hasDraft(saved) ? "Draft saved" : ""}
              </span>
              <span ref={setControlsHost} className="activity-controls" />
              {plus}
              <div className="activity-composer-actions">
                <Button
                  type="button"
                  variant="ghost"
                  size="compact"
                  disabled={pending}
                  onClick={() => {
                    setError(null);
                    if (hasDraft(saved)) clearDraft();
                    setPicking(false);
                    setComposing(false);
                  }}
                >
                  {hasDraft(saved) ? "Discard draft" : "Cancel"}
                </Button>
                <Button
                  type="submit"
                  size="compact"
                  disabled={pending || !hasText}
                  aria-describedby={!hasText ? postHintId : undefined}
                >
                  {pending ? "Saving…" : "Post update"}
                  {!pending && <ButtonKeyHint>{submitHint}</ButtonKeyHint>}
                </Button>
              </div>
              <span id={postHintId} className="sr-only">
                Write an update to post.
              </span>
            </div>
          </>
        ) : (
          <button
            type="button"
            className="activity-composer-idle ticket-activity-composer-idle"
            aria-keyshortcuts={ariaKeyShortcuts("ticket-update")}
            onClick={() => {
              setComposing(true);
              setFocusUpdate((count) => count + 1);
            }}
          >
            <span className="activity-composer-prompt">
              <DesktopIcon name="MessageSquare" />
              <span>{composerPrompt}</span>
            </span>
            <Kbd aria-hidden="true">{shortcutLabel("ticket-update")}</Kbd>
          </button>
        )}
      </form>
    </Card>
  );
  const editedDisplayedNote = edit
    ? displayedNotes.find((note) => note.id === edit.id)
    : undefined;
  const editFormNode =
    edit && editedDisplayedNote
      ? editForm(edit, editedDisplayedNote.brief)
      : null;
  return (
    <ActivityScrollSection
      ref={section}
      active={active}
      reportId={stub?.activity_id}
      view={view}
      earlierOpen={earlierOpen}
      targetKey={targetKey}
    >
      <SectionHeader
        level={2}
        title="Activity"
        variant="compact"
        // The read gives no total, so while more is waiting the count only
        // says how many updates are loaded so far.
        count={
          totalUpdates
            ? `${totalUpdates}${activity.more && updateCount.value === undefined ? "+" : ""}`
            : undefined
        }
        actions={
          (loading || notes.length > 0 || history.length > 0) && (
            <SegmentedControl
              aria-label="Show activity"
              variant="section"
              value={view}
              onValueChange={chooseActivityView}
              options={[
                { value: "updates", label: "Updates" },
                { value: "all", label: "All" },
              ]}
            />
          )
        }
      />
      {targetMissing === targetId && targetId !== undefined && (
        <Alert size="compact">
          <AlertDescription>
            This update is no longer available.
          </AlertDescription>
          <Button
            variant="ghost"
            size="sm"
            onClick={() => {
              // The update is gone: the notice has been read, and the refresh
              // looks for what else changed.
              setLeftTargetKey(targetKey);
              void changed();
            }}
          >
            Refresh updates
          </Button>
        </Alert>
      )}
      {!composing && error ? (
        <FailureAlert size="compact" failure={error} />
      ) : (
        loadError && (
          <FailureAlert
            size="compact"
            failure={loadError}
            onRetry={() => {
              if (activity.failure) activity.retry();
              if (readHistory && all.failure) all.retry();
              if (note.failure) note.retry();
              if (editedNote.failure) editedNote.retry();
              if (representedNote.failure) representedNote.retry();
              if (updateCount.failure) updateCount.retry();
            }}
          />
        )
      )}
      {!replyRowId && composer}
      {edit &&
        !editedDisplayedNote &&
        // A recovered edit of an update not on this page is never lost.
        editForm(edit, edit.original)}
      {loading && !hasTimelineEntries && !stub ? (
        waitingActivity && (
          <p className="activity-muted" role="status">
            Loading activity…
          </p>
        )
      ) : !hasTimelineEntries && !stub && !error && !loadError ? (
        // The filter can hide the history alone: say what is really empty (DB-21).
        view === "updates" && history.length > 0 ? (
          <EmptyState
            size="inline"
            plain
            description="No updates yet."
            action={
              <Button
                variant="link"
                size="inline"
                onClick={() => chooseActivityView("all")}
              >
                Show all activity
              </Button>
            }
          />
        ) : (
          <EmptyState
            size="inline"
            plain
            description="No updates or recorded changes yet."
          />
        )
      ) : (
        <ActivityTimeline
          reference={reference}
          ticketId={ticketId}
          active={active}
          trashed={trashed}
          inTab={inTab}
          revision={revision}
          view={view}
          earlierOpen={earlierOpen}
          earlierCount={earlierCount}
          seenTime={seenTime}
          targetId={targetId}
          targetNote={targetNote}
          stub={stub}
          stubNote={stubNote}
          latestBadgeId={latestBadgeId}
          displayedNotes={displayedNotes}
          firstEarlierNote={firstEarlierNote}
          history={history}
          detailDocuments={detailDocuments}
          projects={projects}
          plans={plans}
          pending={pending}
          confirmDelete={confirmDelete}
          deleteError={deleteError}
          editingNoteId={edit?.id ?? null}
          editFormNode={editFormNode}
          replyRowId={replyRowId}
          replyComposer={replyRowId ? composer : null}
          onReply={steadyReply}
          onComment={onComment ? steadyComment : undefined}
          onEdit={steadyEdit}
          onConfirm={steadyConfirm}
          onDelete={steadyDelete}
          focusReplied={steadyFocusReplied}
          onOpenDocument={steadyOpenDocument}
          onToggleEarlier={steadyToggleEarlier}
          select={select ? steadySelect : undefined}
        />
      )}
      {view === "updates" && earlierOpen && moreEarlier && !failedMore && (
        <p className="activity-muted" role="status">
          Loading earlier updates…
        </p>
      )}
      {view === "all" && activity.more && (
        <Pager
          noun="activity"
          loading={pending || activity.loadingMore}
          onMore={activity.showMore}
        />
      )}
    </ActivityScrollSection>
  );
}

type HistoryFeedItem = Extract<ActivityFeedEntry, { type: "automatic" }>;
type TimelineGroup = {
  type: "history";
  id: number;
  timestamp: string;
  changes: Entry[];
};

const ActivityTimeline = memo(function ActivityTimeline({
  reference,
  ticketId,
  active,
  trashed,
  inTab,
  revision,
  view,
  earlierOpen,
  earlierCount,
  seenTime,
  targetId,
  targetNote,
  stub,
  stubNote,
  latestBadgeId,
  displayedNotes,
  firstEarlierNote,
  history,
  detailDocuments,
  projects,
  plans,
  pending,
  confirmDelete,
  deleteError,
  editingNoteId,
  editFormNode,
  replyRowId,
  replyComposer,
  onReply,
  onComment,
  onEdit,
  onConfirm,
  onDelete,
  focusReplied,
  onOpenDocument,
  onToggleEarlier,
  select,
}: {
  reference: string;
  ticketId: string;
  active: boolean;
  trashed: boolean;
  inTab: boolean;
  revision: number;
  view: ActivityView;
  earlierOpen: boolean;
  earlierCount: number;
  seenTime: number | null;
  targetId: string | undefined;
  targetNote: AuthoredActivity | null;
  stub: LatestUpdate | null;
  stubNote: AuthoredActivity | null | undefined;
  latestBadgeId: string | undefined;
  displayedNotes: readonly AuthoredActivity[];
  firstEarlierNote: AuthoredActivity | undefined;
  history: readonly HistoryFeedItem[];
  detailDocuments: Record<
    string,
    { heading: string; trashed: boolean; attached: boolean }
  >;
  projects: Project[];
  plans: Plan[];
  pending: boolean;
  confirmDelete: string | null;
  deleteError: FailureDescription | null;
  editingNoteId: string | null;
  editFormNode: ReactNode;
  replyRowId: string | undefined;
  replyComposer: ReactNode;
  onReply: ReplyToUpdate;
  onComment: ((activityId: string) => void) | undefined;
  onEdit: (note: AuthoredActivity) => void;
  onConfirm: (id: string, open: boolean) => void;
  onDelete: (note: AuthoredActivity) => void;
  focusReplied: () => boolean;
  onOpenDocument: (id: string) => void;
  onToggleEarlier: () => void;
  select:
    ((reference: string, options?: RecordClickOptions) => void) | undefined;
}) {
  const editingHarness = useEditingHarness();
  const { entries: sources } = useSources();
  const workspaceFields = useWorkspaceFieldColumns();

  const entries = useMemo(() => {
    const chronological = [
      ...(stub
        ? [{ type: "report" as const, timestamp: stub.reported_at }]
        : []),
      ...displayedNotes.map((note) => ({
        type: "note" as const,
        timestamp: note.reported_at,
        note,
      })),
      ...(view === "all"
        ? history.map((item) => ({
            type: "history" as const,
            timestamp: item.event.timestamp,
            id: item.id,
            entry: item.event,
          }))
        : []),
    ].sort((a, b) => b.timestamp.localeCompare(a.timestamp));

    // Fold only adjacent recorded changes in the merged chronology. Authored
    // updates are boundaries, even when changes share a kind or timestamp.
    return chronological.reduce<
      (
        | Exclude<(typeof chronological)[number], { type: "history" }>
        | TimelineGroup
      )[]
    >((rows, item) => {
      if (item.type !== "history") rows.push(item);
      else {
        const previous = rows.at(-1);
        if (previous?.type === "history") previous.changes.push(item.entry);
        else
          rows.push({
            type: "history",
            id: item.id,
            timestamp: item.timestamp,
            changes: [item.entry],
          });
      }
      return rows;
    }, []);
  }, [stub, displayedNotes, history, view]);

  // Rows glide only when this changes, not on every keystroke in the composer.
  const stubActivityId = stub?.activity_id;
  const order = useMemo(
    () =>
      entries
        .map((item) => {
          if (item.type === "note") return `n${item.note.id}`;
          if (item.type === "history") return `h${item.id}`;
          return `r${stubActivityId}`;
        })
        .join(),
    [entries, stubActivityId],
  );

  // An update newer than the newest already shown arrives with motion: yours
  // posted, or one an agent reports. The first list, older pages and a changed
  // filter appear without it.
  const newestEntry = entries[0]?.timestamp ?? null;
  // shownThrough is the newest entry of the list before this one.
  const [seenNewest, setSeenNewest] = useState<string | null>(null);
  const [shownThrough, setShownThrough] = useState<string | null>(null);
  if (newestEntry !== seenNewest) {
    setSeenNewest(newestEntry);
    setShownThrough(seenNewest);
  }

  const lookups = useMemo(
    () => ({
      source: (id: string) => providerName(id, sources),
      project: (id: string) =>
        projects.find((project) => project.id === id)?.name,
      plan: (id: string) => plans.find((plan) => plan.id === id)?.name,
      fieldType: (id: string) =>
        workspaceFields.find((field) => field.id === id)?.type ??
        projects
          .flatMap((project) => project.fields ?? [])
          .find((f) => f.id === id)?.type,
    }),
    [sources, workspaceFields, projects, plans],
  );

  const days = useMemo(
    () =>
      view === "updates" && earlierOpen
        ? dayHeadings(
            entries.flatMap((entry) =>
              entry.type === "note" ? [entry.note] : [],
            ),
          )
        : undefined,
    [view, earlierOpen, entries],
  );

  const updateActions = {
    disabled: pending,
    editing: editingNoteId !== null,
    confirmingId: confirmDelete,
    failure: deleteError,
    onReply,
    onComment,
    onEdit,
    onConfirm,
    onDelete,
    focusReplied,
  };

  const detailsFor = (
    id: string | null | undefined,
    presentation: "chip" | "strip" = "chip",
  ) =>
    id && (
      <DetailsChip
        info={detailDocuments[id]}
        open={() => onOpenDocument(id)}
        presentation={presentation}
      />
    );

  const earlier = view === "updates" && earlierCount > 0 && (
    <SpineRow key="earlier" icon="History" data-earlier="">
      <button
        type="button"
        className="ui-spine-action"
        aria-expanded={earlierOpen}
        onClick={onToggleEarlier}
      >
        <span>
          {earlierOpen ? "Hide" : "Show"}{" "}
          {plural(earlierCount, "earlier update")}
        </span>
        <span className="ui-spine-chevron" data-open={earlierOpen || undefined}>
          <DesktopIcon name="ChevronDown" size={14} />
        </span>
      </button>
    </SpineRow>
  );

  const firstEarlierIndex = entries.findIndex(
    (entry) => entry.type === "note" && entry.note.id === firstEarlierNote?.id,
  );
  const earlierIndex =
    firstEarlierIndex < 0 ? entries.length : firstEarlierIndex;
  const firstNewIndex = entries.findIndex(
    (entry) =>
      entry.type === "note" &&
      entry.note.id !== stub?.activity_id &&
      isNewUpdate(entry.note, seenTime),
  );

  const stubAuthor =
    stub &&
    (updateAuthor(stub) ??
      (stub.origin || stub.updated_at !== stub.reported_at ? null : "You"));
  const stubNode = stub && (
    <Fragment key={`stub-${stub.activity_id}`}>
      <LatestUpdateSpineNode
        update={stub}
        author={stubAuthor}
        confirming={confirmDelete === stub.activity_id}
        details={detailsFor(stub.supporting_document_id)}
        actions={
          !trashed &&
          stubNote && <UpdateActions {...updateActions} note={stubNote} />
        }
        onJump={(event) => {
          const card = event.currentTarget
            .closest(".detail-content, .ticket-detail")
            ?.querySelector<HTMLElement>(".ticket-decision-card");
          if (!card) return;
          if (card.closest(".detail-scroll")) revealInDetail(card);
          else card.scrollIntoView?.({ block: "nearest" });
          card.focus({ preventScroll: true });
        }}
      />
      {replyRowId === stub.activity_id && (
        <li className="activity-spine-reply">{replyComposer}</li>
      )}
    </Fragment>
  );

  const rows = entries.map((item, index) => {
    if (item.type === "report") return stubNode;
    if (item.type === "note") {
      const author = updateAuthor(item.note);
      const edited = wasEdited(item.note);
      // Design v4 reads "Claude Code  2m" in a Tab; the page keeps full names.
      const displayAuthor =
        (inTab ? recordActorName(author) : undefined) ??
        author ??
        (edited || item.note.origin ? "Update" : "You");
      const origin = originContext(item.note.origin);
      const editedLabel = edited
        ? item.note.editing_agent
          ? `edited by ${item.note.editing_agent}`
          : "edited"
        : null;
      const day = days?.get(item.note.id);
      return (
        <Fragment key={`note-${item.note.id}`}>
          {day && (
            <li className="activity-day">
              <h3>
                {day.label} <Count>{day.count}</Count>
              </h3>
            </li>
          )}
          {index === firstNewIndex && (
            <li className="activity-new-divider">
              <span>New since you last looked</span>
            </li>
          )}
          <ContextMenuTarget
            label="Update actions"
            disabled={trashed || editingNoteId === item.note.id || pending}
            menu={() => (
              <UpdateRows
                note={item.note}
                editing={editingNoteId !== null}
                onReply={updateActions.onReply}
                onComment={updateActions.onComment}
                onEdit={updateActions.onEdit}
                // Delete asks in the popover anchored to the row's "…".
                onDelete={() => updateActions.onConfirm(item.note.id, true)}
              />
            )}
          >
            <CommentRow
              layoutDependency={order}
              transformTemplate={activityRowTransform}
              arriving={shownThrough !== null && item.timestamp > shownThrough}
              icon={
                author && item.note.origin?.actor !== "Person"
                  ? Bot
                  : MessageSquare
              }
              mark={
                item.note.origin?.agent_id ? (
                  <RecordAgentFace id={item.note.origin.agent_id} />
                ) : editingHarness(author) ? (
                  <HarnessMark
                    harness={editingHarness(author)}
                    name={author ?? ""}
                    decorative
                  />
                ) : (
                  <DesktopIcon
                    name={
                      author && item.note.origin?.actor !== "Person"
                        ? "Bot"
                        : "MessageSquare"
                    }
                    size={14}
                  />
                )
              }
              label={
                author
                  ? `Update by ${author}`
                  : edited || item.note.origin
                    ? "Update"
                    : "Update by you"
              }
              tabIndex={
                active &&
                item.note.id === targetId &&
                targetNote?.id === targetId
                  ? -1
                  : undefined
              }
              aria-label={
                active &&
                item.note.id === targetId &&
                targetNote?.id === targetId
                  ? "Selected update"
                  : undefined
              }
              data-update-id={item.note.id}
              data-open={confirmDelete === item.note.id || undefined}
              header={
                <span className="activity-author">
                  <Tooltip content={displayAuthor} overflowOnly>
                    <strong>{displayAuthor}</strong>
                  </Tooltip>
                  <SubAgentCredit
                    credit={item.note.credited_to}
                    reference={reference}
                  />
                  {isNewUpdate(item.note, seenTime) && <NewUpdateDot />}
                  {editedLabel && (
                    <>
                      <span aria-hidden="true">·</span>
                      <Tooltip
                        content={[
                          `Edited ${formatDateTime(item.note.updated_at)}`,
                          item.note.editing_agent &&
                            `by ${item.note.editing_agent}`,
                        ]
                          .filter(Boolean)
                          .join(" ")}
                      >
                        <span className="activity-editor" tabIndex={0}>
                          {editedLabel}
                        </span>
                      </Tooltip>
                    </>
                  )}
                  {origin && (
                    <>
                      <span aria-hidden="true">·</span>
                      <Tooltip content={origin}>
                        <span className="activity-origin">{origin}</span>
                      </Tooltip>
                    </>
                  )}
                  <Presence initial={false}>
                    {item.note.id === latestBadgeId && (
                      <m.span
                        key="latest"
                        exit={{ opacity: 0, transition: exitTransition() }}
                      >
                        <Badge size="sm">Latest</Badge>
                      </m.span>
                    )}
                  </Presence>
                </span>
              }
              time={
                <Time
                  value={item.note.reported_at}
                  {...(inTab && { format: "compact" as const })}
                />
              }
              actions={
                !trashed &&
                editingNoteId !== item.note.id && (
                  <UpdateActions
                    {...updateActions}
                    note={item.note}
                    directReply
                  />
                )
              }
            >
              {editingNoteId === item.note.id ? (
                // Edit in place: the row's body becomes the editor (DB-08).
                editFormNode
              ) : (
                <div
                  {...chatSource(
                    `${reference} · Update`,
                    { kind: "ticket", id: ticketId },
                    {
                      link: `[${reference}](ticketd://ticket/${reference})`,
                      update: {
                        // Saved into a new ticket's text, so never "You".
                        author: author ?? "",
                        at: item.note.reported_at,
                      },
                    },
                  )}
                >
                  <UpdateBody
                    brief={item.note.brief}
                    render={(source) => (
                      <MarkdownDocument
                        source={source}
                        select={select}
                        revision={revision}
                        attachmentCards
                      />
                    )}
                  />
                </div>
              )}
              {detailsFor(item.note.supporting_document_id, "strip")}
              {replyRowId === item.note.id && replyComposer}
            </CommentRow>
          </ContextMenuTarget>
        </Fragment>
      );
    }
    return (
      <EventGroup
        key={`history-${item.id}`}
        chevron
        layoutDependency={order}
        transformTemplate={activityRowTransform}
        icon="History"
        summary={changeSummary(item.changes)}
        time={<Time value={item.timestamp} format="compact" />}
      >
        {item.changes.map((entry, entryIndex) => (
          <EventRow
            key={entryIndex}
            icon={historyIcon(entry.kind, entry.to_value)}
            time={<Time value={entry.timestamp} format="compact" />}
            meta={
              (entry.editing_agent || entry.origin) && (
                <>
                  {statusActor(entry) && (
                    <span className="activity-agent">
                      {attribution(statusActor(entry), sources)}
                    </span>
                  )}
                  {originContext(entry.origin) && (
                    <span className="activity-muted">
                      {originContext(entry.origin)}
                    </span>
                  )}
                  <SubAgentCredit
                    credit={entry.credited_to}
                    reference={reference}
                    after
                  />
                </>
              )
            }
          >
            {historySentence(entry, lookups)}
          </EventRow>
        ))}
      </EventGroup>
    );
  });

  if (rows.length === 0 && !earlier) return null;
  return (
    <Timeline variant="spine" aria-label="Activity timeline">
      {/* Keep a linked update mounted when it moves past the Earlier divider. */}
      {[...rows.slice(0, earlierIndex), earlier, ...rows.slice(earlierIndex)]}
    </Timeline>
  );
});

/** An update's text, clamped; three pictures or more also fold into a grid. */
function UpdateBody({
  brief,
  render,
}: {
  brief: string;
  render: (source: string) => ReactNode;
}) {
  const clamped = (source: string, children: ReactNode) => (
    <Clamp
      lines={updateClampLines(source, 4)}
      variant="quiet-disclosure"
      expandLabel="Show full update"
      revealFocused={revealFocusedInDetail}
    >
      {children}
    </Clamp>
  );
  const note = (source: string, children: ReactNode) => (
    <div className="markdown-preview activity-note">
      {clamped(source, children)}
    </div>
  );
  const pictures = lonePictureCount(brief);
  if (pictures < 3) return note(brief, render(brief));
  const split = splitGallery(brief);
  const grid = (source: string) => (
    <UpdatePictures count={pictures}>{render(source)}</UpdatePictures>
  );
  // Text after a picture cannot be taken apart: the whole update clamps.
  if (!split) return clamped(brief, grid(brief));
  return (
    <>
      {split.text && note(split.text, render(split.text))}
      {grid(split.gallery)}
    </>
  );
}

function statusActor(entry: Entry): string {
  return originActor(entry.origin) ?? entry.editing_agent ?? "";
}

function wasEdited(note: AuthoredActivity): boolean {
  return note.updated_at !== note.reported_at;
}

/**
 * "bot {sub-agent title}" after an author: the sub-agent a change is credited
 * to, which opens its view in its Chat. Only where the host knows the Chat (it
 * is on this computer).
 */
function SubAgentCredit({
  credit,
  reference,
  after = false,
}: {
  credit: CreditedSubAgent | null | undefined;
  reference: string;
  /** In a recorded change's meta, where the separator is spaced text rather than a flex gap. */
  after?: boolean;
}) {
  const { requestChat } = useChatRequests();
  if (!credit) return null;
  return (
    <>
      <span aria-hidden="true">{after ? " · " : "·"}</span>
      <button
        type="button"
        className="activity-subagent"
        onClick={() =>
          requestChat({
            kind: "open",
            chatId: credit.chat_id,
            retention: credit.retention,
            from: reference,
            subAgent: credit.sub_agent,
          })
        }
      >
        <DesktopIcon name="Bot" />
        <span>{credit.title}</span>
      </button>
    </>
  );
}

/** The fields of an update that its actions use: tickets and Plans both fit. */
export type UpdateActionsNote = Pick<
  AuthoredActivity,
  "id" | "brief" | "reported_at" | "supporting_document_id"
>;
type ReplyToUpdate = (
  brief: string,
  id?: string,
  trigger?: HTMLElement | null,
) => void;

/**
 * An update's rows, written once for its "…" menu and its right-click menu:
 * Reply, Edit update, Copy text, then Delete update… (it asks in a popover
 * anchored to the row's "…").
 */
function UpdateRows<Note extends UpdateActionsNote>({
  note,
  editing,
  onReply,
  onComment,
  onEdit,
  onDelete,
}: {
  note: Note;
  editing: boolean;
  onReply: ReplyToUpdate;
  onComment?: ((activityId: string) => void) | undefined;
  onEdit: (note: Note) => void;
  onDelete: () => void;
}) {
  const { Item, Separator } = useMenuParts();
  const copy = useCopyText();
  return (
    <>
      <Item disabled={editing} onSelect={() => onReply(note.brief, note.id)}>
        <DesktopIcon name="Reply" />
        Reply
      </Item>
      {onComment && (
        <Item onSelect={() => onComment(note.id)}>
          <MessageSquare aria-hidden="true" />
          Comment
        </Item>
      )}
      <Item disabled={editing} onSelect={() => onEdit(note)}>
        <DesktopIcon name="Pencil" />
        Edit update
      </Item>
      <Item onSelect={() => copy("update text", note.brief)}>
        <DesktopIcon name="Copy" />
        Copy text
      </Item>
      <Separator />
      <Item variant="destructive" onSelect={onDelete}>
        <DesktopIcon name="Trash2" />
        Delete update…
      </Item>
    </>
  );
}

/**
 * An update's actions, revealed on row hover and focus. Delete asks in a
 * small popover anchored to the More button (P7).
 */
export function UpdateActions<Note extends UpdateActionsNote>({
  note,
  disabled,
  editing,
  directReply = false,
  confirmingId,
  failure,
  onReply,
  onComment,
  onEdit,
  onConfirm,
  onDelete,
  focusReplied,
}: {
  note: Note;
  disabled: boolean;
  editing: boolean;
  directReply?: boolean;
  confirmingId: string | null;
  failure: FailureDescription | null;
  onReply: ReplyToUpdate;
  onComment?: ((activityId: string) => void) | undefined;
  onEdit: (note: Note) => void;
  onConfirm: (id: string, open: boolean) => void;
  onDelete: (note: Note) => void;
  focusReplied: () => boolean;
}) {
  const confirm = (open: boolean) => onConfirm(note.id, open);
  const remove = () => onDelete(note);
  const requested = useRef(false);
  const [retainingTrigger, setRetainingTrigger] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  return (
    <span
      className="activity-row-actions"
      data-retained={retainingTrigger || undefined}
    >
      {directReply && (
        <IconButton
          type="button"
          size="icon-row-action"
          tooltipSide="top"
          disabled={disabled || editing}
          data-reply-trigger=""
          label={`Reply to update from ${formatDateTime(note.reported_at)}`}
          onClick={(event) => {
            onReply(note.brief, note.id, event.currentTarget);
            focusReplied();
          }}
        >
          <DesktopIcon name="Reply" />
        </IconButton>
      )}
      <DropdownMenu>
        <ConfirmPopover
          open={confirmingId === note.id}
          onOpenChange={confirm}
          anchor={
            <DropdownMenuTrigger asChild>
              <IconButton
                ref={trigger}
                type="button"
                size="icon-row-action"
                tooltipSide="top"
                disabled={disabled}
                label={`Actions for update from ${formatDateTime(note.reported_at)}`}
              >
                <DesktopIcon name="MoreHorizontal" />
              </IconButton>
            </DropdownMenuTrigger>
          }
          returnFocus={trigger}
          onOpenAutoFocus={() => {
            // Keep the return target exposed until the portalled exit finishes.
            setRetainingTrigger(true);
          }}
          onCloseAutoFocus={() => {
            setRetainingTrigger(false);
          }}
          title="Delete this update?"
          description={
            note.supporting_document_id
              ? "Its details stay in Documents."
              : "This can't be undone."
          }
          icon={<DesktopIcon name="Trash2" />}
          confirmLabel="Delete update"
          confirmVariant="destructive"
          busy={disabled}
          error={failure}
          onConfirm={remove}
        />
        <DropdownMenuContent
          align="end"
          onCloseAutoFocus={(event) => {
            if (requested.current) {
              requested.current = false;
              event.preventDefault();
              confirm(true);
              return;
            }
            // Focus goes to the composer, not back to the menu button.
            if (focusReplied()) event.preventDefault();
          }}
        >
          <UpdateRows
            note={note}
            editing={editing}
            onReply={(brief, id) => onReply(brief, id, trigger.current)}
            onComment={onComment}
            onEdit={onEdit}
            onDelete={() => {
              requested.current = true;
            }}
          />
        </DropdownMenuContent>
      </DropdownMenu>
    </span>
  );
}

/** An update's details link names the Document it opens (DB-14). */
export function DetailsChip({
  info,
  open,
  headingOnly,
  presentation = "chip",
}: {
  info: { heading: string; trashed: boolean; attached: boolean } | undefined;
  open: () => void;
  /** Name the chip by the Document's heading alone, without the "Attached ·" lead-in. */
  headingOnly?: boolean;
  presentation?: "chip" | "strip";
}) {
  const trashBadgeId = useId();
  const label = info
    ? `${info.attached ? "Attached" : "Details"}: ${info.heading}`
    : "Open details";
  const trashBadge = info?.trashed && (
    <Badge id={trashBadgeId} size="sm">
      In Trash
    </Badge>
  );
  if (presentation === "strip") {
    return (
      <span className="activity-details-strip">
        <Button
          variant="ghost"
          size="card"
          type="button"
          onClick={open}
          aria-describedby={info?.trashed ? trashBadgeId : undefined}
        >
          <DesktopIcon name="FileText" />
          {info && (
            <span className="sr-only">
              {info.attached ? "Attached:" : "Details:"}
            </span>
          )}{" "}
          <strong className="truncate">{info?.heading ?? "Details"}</strong>{" "}
          <span className="activity-details-kind">· Document</span>{" "}
          <span className="activity-details-open">
            Open <DesktopIcon name="ArrowUpRight" />
          </span>
        </Button>
        {trashBadge}
      </span>
    );
  }

  return (
    <span className="activity-details-chip">
      <Badge variant="record" asChild>
        <button type="button" onClick={open} aria-label={label}>
          <DesktopIcon name="FileText" />
          <span className="truncate">
            {info && headingOnly
              ? info.heading
              : info
                ? `${info.attached ? "Attached" : "Details"} · ${info.heading}`
                : "Details"}
          </span>
        </button>
      </Badge>
      {trashBadge}
    </span>
  );
}
