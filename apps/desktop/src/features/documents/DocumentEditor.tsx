import { LinkedArtifacts } from "@/features/artifacts/organize/LinkedArtifacts";
import { instructionModeCopy } from "@/features/instructions/mode-copy";
import { ProjectIcon } from "@/features/projects/ProjectIcon";
import { useDialogPresence } from "@/components/ui/use-dialog-presence";
import {
  useCallback,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  lazy,
  Suspense,
  type ReactNode,
  type RefObject,
} from "react";
import type { LucideIcon } from "lucide-react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  readCaptureTextDraft,
  keepCaptureTextDraft,
  clearCaptureTextDraft,
} from "./capture-text-recovery";
import { attachments as workspaceAttachments } from "@/lib/api/attachments";
import { writeClipboard } from "@/lib/clipboard";
import { client, type Ticket } from "@/lib/api/client";
import { Alert, AlertActions, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { toFailure } from "@/lib/api/bridge-failure";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { Skeleton } from "@/components/ui/skeleton";
import { IconButton } from "@/components/ui/icon-button";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Field, FieldLabel } from "@/components/ui/field";
import { Badge } from "@/components/ui/badge";
import { Reference } from "@/components/ui/reference";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { DialogShell } from "@/components/ui/dialog-shell";
import { Tooltip } from "@/components/ui/tooltip";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import { changedBlocks } from "./compare-passages";
import { showNextChange } from "./reading-scroll";
import {
  outlineOf,
  showsOutline,
  type OutlineHeading,
} from "@/features/markdown/outline";
import { flushSync } from "react-dom";
import { DocumentOutline } from "./DocumentOutline";
import { DocumentFind } from "./DocumentFind";
import { DocumentRail } from "./DocumentRail";
import { useSectionFolds } from "./section-folds";
import { headingElement, useCurrentHeading } from "./use-current-heading";
import { chatSource } from "@/features/chats/quotes";
import { useDocumentDiscussions } from "@/features/discussions/use-document-discussions";
import { LazyMarkdownEditor } from "@/features/markdown/LazyMarkdownEditor";
import { useMarkdownExport } from "@/features/attachments/use-markdown-export";
import { Kbd } from "@/components/ui/kbd";
import { FloatingEditBar } from "@/features/markdown/FloatingEditBar";
import { Disclosure } from "@/components/ui/disclosure";
import { plural } from "@/lib/format";
import { DropdownMenuSeparator } from "@/components/ui/dropdown-menu";
import {
  Popover,
  PopoverAnchor,
  PopoverBody,
  PopoverContent,
  PopoverFooter,
} from "@/components/ui/popover";
import { DocumentPicker } from "@/features/tickets/DocumentPicker";
import { SavedItemTagPicker } from "@/features/tags/SavedItemTagPicker";
import { useLibraryTagDisplay } from "@/features/tags/library-tags";
import { useSavedItemTagGroupChange } from "@/features/tags/saved-item-tag-group-change";
import {
  skip,
  updateRead,
  useRead,
  useVisible,
  useWrote,
} from "@/lib/workspace-reads";
import { documentLinkMarkdown } from "./document-link";
import { documentRowRead } from "./document-row-read";
import { documents, type Document, type DocumentSummary } from "./api";
import { DocumentMeta } from "./DocumentMeta";
import { topicCopy } from "@/features/instructions/topic-copy";
import { readingMinutes } from "./reading-time";
import { DocumentDetails } from "./DocumentDetails";
import { FirstFew, LinkedItems } from "./DocumentLinked";
import {
  useLatchedWorkspaceChange,
  useOnWorkspaceChange,
} from "@/lib/workspace-change";
import { DocumentNavigation, PlanNavigation } from "./navigation";
import { z } from "zod";
import { StatusDot } from "@/components/ui/status-dot";
import { NeedsReviewNotice } from "@/features/sync-review/NeedsReviewNotice";
import { DocumentActionRows } from "./DocumentActionRows";
import { useCopyDocumentLink } from "./use-copy-document-link";
import { RecordHistory } from "@/features/sync-review/RecordHistory";
import { useConflicts } from "@/features/sync-review/use-conflicts";
import {
  DraftRecoveryGate,
  useDraftRecovery,
} from "@/lib/draft-recovery-context";
import { useRecordSyncState } from "@/features/sync/record-sync";
import "./documents.css";

// Its Markdown reader is the editor's, loaded only when two versions are compared.
const CompareDialog = lazy(() => import("./CompareDialog"));

/**
 * A Document reads in the workspace; Capture uses the shared shell's floating
 * card variant. Save state stays in the header, context in the footer, and a
 * failed save keeps the same editor and recovery decisions in place.
 */
function DocumentSurface({
  capture,
  compact = false,
  workspaceRef,
  modalCapture,
  initialFocus,
  open,
  onExitComplete,
  onClose,
  onDismiss,
  footer,
  note,
  error,
  children,
}: {
  footer: ReactNode;
  capture: boolean;
  compact?: boolean | undefined;
  workspaceRef?: RefObject<HTMLElement | null> | undefined;
  modalCapture: ModalCapture | undefined;
  initialFocus: RefObject<HTMLElement | null> | undefined;
  open: boolean;
  onExitComplete: () => void;
  /** Submit: save, then close. */
  onClose: () => void;
  /** The X and Escape use the same save and draft-protection controller. */
  onDismiss: () => void;
  note: ReactNode;
  error: ReactNode;
  children: ReactNode;
}) {
  if (!capture)
    return (
      <article
        ref={workspaceRef}
        className="document-workspace"
        data-compact={compact ? "" : undefined}
      >
        {children}
      </article>
    );
  return (
    <DialogShell
      open={open}
      onExitComplete={onExitComplete}
      onOpenChange={(open) => {
        if (!open) onDismiss();
      }}
      title={modalCapture?.title ?? "New Document"}
      {...(modalCapture && { titleIcon: modalCapture.icon })}
      variant={modalCapture ? "modal-capture" : "capture"}
      {...(initialFocus && { initialFocus })}
      headerActions={note}
      {...(modalCapture?.resolveReturnFocus && {
        resolveReturnFocus: modalCapture.resolveReturnFocus,
      })}
      footerLeading={footer}
      primaryLabel={null}
      blockedReason={null}
      footerNote={
        <>
          <span>Kept in Documents</span> <Kbd>esc</Kbd>
        </>
      }
      error={error}
      onSubmit={onClose}
    >
      {children}
    </DialogShell>
  );
}
type Snapshot = {
  title: string;
  body: string;
  suggestion: string | null;
  /** The one-line summary as typed; "" is none. */
  summary: string;
};
const plain = (text: string) =>
  text.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
/** A derived heading repeats the body's first line; the reader shows it once, as the heading. */
function withoutDerivedHeading(body: string, title: string, heading?: string) {
  const explicit = title.trim();
  if (!explicit && !heading) return body;
  const lines = body.split("\n");
  const first = lines.findIndex((line) => line.trim());
  const line = first < 0 ? "" : (lines[first] ?? "");
  // An explicit title is the heading; a body H1 that only repeats it is not shown twice.
  if (explicit && !/^#{1,6}\s/.test(line)) return body;
  const want = plain(explicit || heading || "");
  if (!want || !plain(line).startsWith(want.slice(0, 120))) return body;
  if (explicit && plain(line.replace(/^#{1,6}\s+/, "")) !== want) return body;
  return lines
    .slice(first + 1)
    .join("\n")
    .replace(/^\s*\n/, "");
}
/**
 * What Read renders: the body without an opening heading the title already
 * shows. Beyond the equal heading Edit also hides, an opening H1 that is only
 * the start of the title is dropped, so the title is never seen twice. Edit and
 * the stored Markdown keep that H1.
 */
function withoutOpeningTitle(body: string, title: string, heading?: string) {
  const shown = withoutDerivedHeading(body, title, heading);
  if (shown !== body) return shown;
  const lines = body.split("\n");
  const first = lines.findIndex((line) => line.trim());
  const opening = /^#\s+(.*)$/.exec(first < 0 ? "" : (lines[first] ?? ""));
  const start = plain(opening?.[1] ?? "");
  const full = plain(title.trim() || heading || "");
  if (!start || !full.startsWith(start)) return body;
  return lines
    .slice(first + 1)
    .join("\n")
    .replace(/^\s*\n/, "");
}
const NO_OUTLINE: readonly OutlineHeading[] = [];

/** The core stores a whitespace-only title as NULL; the saved baseline must match what it stored. */
const storedTitle = (title: string) => (title.trim() ? title : "");
/** The core stores a summary trimmed on one line, and nothing when it is blank. */
const storedSummary = (summary: string) => summary.replace(/\s+/g, " ").trim();
type Pending = {
  id: string | null;
  title: string | null;
  body: string | null;
  titleChanged: boolean;
  /** The summary to store, "" to clear it; null leaves the stored one. */
  summary: string | null;
  requestId: string;
  snapshot: Snapshot;
  /** The stored revision this save was based on; the core rejects it if that moved on. */
  revision: string | null;
};
const snapshotSchema = z.object({
  title: z.string(),
  body: z.string(),
  suggestion: z.string().nullable(),
  // A draft kept before Documents had summaries has none.
  summary: z.string().default(""),
});
const pendingSchema = z.object({
  id: z.string().nullable(),
  title: z.string().nullable(),
  body: z.string().nullable(),
  titleChanged: z.boolean(),
  summary: z.string().nullable().default(null),
  requestId: z.string(),
  snapshot: snapshotSchema,
  revision: z.string().nullable(),
});
const recoverySchema = z.object({
  draft: snapshotSchema,
  saved: snapshotSchema,
  id: z.string().nullable(),
  revision: z.string().nullable(),
  pending: pendingSchema.nullable(),
  discarded: snapshotSchema.nullable(),
  external: snapshotSchema.nullable(),
  externalRevision: z.string().nullable(),
});
/**
 * Where the reader sits in the Documents screen: beside the list or at full
 * width, and, at full width, the Document's place in the list it was opened from.
 */
export type DocumentReading = {
  expanded: boolean;
  /** Hides the list (full width) or brings it back (beside the list). */
  onExpandedChange: (expanded: boolean) => void;
  /** The place in the list as it shows now; null when the Document is not in it. */
  place: { index: number; total: number } | null;
  /** The Documents before and after this one in the list, if any. */
  previous: string | null;
  next: string | null;
  /** The button the reader should focus when it opens, because the reader stepped with it. */
  focus: "previous" | "next" | null;
  onFocused: () => void;
  onStep: (id: string, direction: "previous" | "next") => void;
};
/** Run an action with the saved Document. A failed save cancels the action. */
export type ModalCaptureAfterSave = (
  action: (document: Document) => void,
) => void;

type ModalCapture = {
  title: string;
  icon: LucideIcon;
  /** Shown between the title and the editor. */
  metadata?: ReactNode | ((afterSave: ModalCaptureAfterSave) => ReactNode);
  feedback?: ReactNode;
  readOnlyTitle?: boolean;
  placeholder?: string;
  /** The saved starting outline is fresh, so show the first-edit prompt. */
  newlyCreated?: boolean;
  resolveReturnFocus?: () => HTMLElement | null;
  headerActions?: (afterSave: ModalCaptureAfterSave) => ReactNode;
};

function ModalCaptureActions({
  render,
  afterSave,
}: {
  render: (afterSave: ModalCaptureAfterSave) => ReactNode;
  afterSave: ModalCaptureAfterSave;
}) {
  return render(afterSave);
}

type DocumentEditorProps = {
  initial: Document | null;
  reading?: DocumentReading;
  modalCapture?: ModalCapture;
  /**
   * A new Document that starts filled in (from a note). Its draft has its own
   * recovery owner, and `link` is part of each save until it succeeds.
   */
  seed?: {
    owner: string;
    title: string;
    body: string;
    link: (document: Document) => Promise<void>;
  };
  readOnlyReason?: string | null;
  onClose: () => void;
  onSaved?: (document: Document) => void;
  currentTicket?: string | null;
  onOpenDocument?: (id: string) => void;
  onOpenTicket?: (reference: string) => void;
  onOpenPlan?: (id: string) => void;
  onOpenGraph?: (id: string) => void;
  /** False while the Documents view is hidden: stop polling for outside changes. */
  active?: boolean;
  /** Reader header pin toggle; omitted when the host cannot pin. */
  pinned?: boolean;
  pinDisabled?: boolean;
  onTogglePin?: () => void;
  workflowGuide?: {
    menuItem: ReactNode;
    setTrashed: (
      target: Pick<DocumentSummary, "id" | "heading">,
      trashed: boolean,
      requestId: string,
    ) => Promise<Document | undefined>;
  };
  /** Bumped by the host (sidebar "Documents") to ask the reader to save and return to the list. */
  closeRequest?: number;
  /** Label of the reader's footer button; the Documents list says where it returns to. */
  backLabel?: string;
  preferReturnCrumb?: boolean;
  /** Narrow Tabs-panel presentation with a sticky 40px reader bar and no Open ↗ button. */
  compact?: boolean | undefined;
  /** Called synchronously on the first user edit so a preview tab can be kept immediately. */
  onDirtyEdit?: (() => void) | undefined;
  /** Whether the last save failed and the text is still not saved. */
  onUnsavedChange?: ((unsaved: boolean) => void) | undefined;
  children?: ReactNode | ((state: { trashed: boolean }) => ReactNode);
};

/** Opens once stored recovery has loaded, so an unsaved draft comes back with it. */
export function DocumentEditor(props: DocumentEditorProps) {
  return (
    <DraftRecoveryGate>
      <RecoveredDocumentEditor {...props} />
    </DraftRecoveryGate>
  );
}

function RecoveredDocumentEditor({
  initial,
  reading,
  modalCapture,
  seed,
  readOnlyReason = null,
  onClose,
  onSaved,
  currentTicket,
  onOpenDocument,
  onOpenTicket,
  onOpenPlan,
  onOpenGraph,
  active = true,
  pinned = false,
  pinDisabled = false,
  onTogglePin,
  workflowGuide,
  closeRequest = 0,
  backLabel = "Back to work",
  preferReturnCrumb = false,
  compact = false,
  onDirtyEdit,
  onUnsavedChange,
  children,
}: DocumentEditorProps) {
  const workspaceRef = useRef<HTMLElement>(null);
  const readOnly = useRef(readOnlyReason);
  useLayoutEffect(() => {
    readOnly.current = readOnlyReason;
  }, [readOnlyReason]);
  const reader = modalCapture ? null : initial;
  const tagDisplay = useLibraryTagDisplay("documents", !!reader && active);
  const wrote = useWrote();
  const capture = reader === null;
  const initialEditorFocus = useRef<HTMLDivElement>(null);
  // The dialog holds focus here until the lazy editor is ready. If a person
  // has already moved focus to another field or a menu, leave it there.
  const focusBodyOnLoad = useCallback(
    () => initialEditorFocus.current === window.document.activeElement,
    [],
  );
  const { conflicts } = useConflicts();
  const needsReview = conflicts.some(
    (item) => item.kind === "document" && item.id === initial?.id,
  );
  const [historyOpen, setHistoryOpen] = useState(false);
  // The floating bar's controls slot, where the editor puts its formatting.
  const [sessionHost, setSessionHost] = useState<HTMLSpanElement | null>(null);
  const recovery = useDraftRecovery();
  const fallbackWorkspace = useRef<string | null>(null);
  const [restoringCapture, setRestoringCapture] = useState(!initial);
  const seeded = !!seed;
  const recoveryOwner = seed?.owner ?? `document:${initial?.id ?? "capture"}`;
  const [recovered] = useState(() =>
    recovery.read(recoveryOwner, recoverySchema),
  );
  // Referenced tickets shown inside the Document (their Trash state) follow workspace changes while shown.
  const visible = useVisible();
  const followWorkspace = active && visible;
  const workspaceRevision = useLatchedWorkspaceChange(followWorkspace);
  const [focusRequest, setFocusRequest] = useState(0);
  const refocusEditor = () => setFocusRequest((value) => value + 1);
  const [writing, setWriting] = useState(capture || recovered !== null);
  // The heading line the title already shows, kept out of the editor while editing
  // and put back in front of what is typed, so the saved text never changes.
  const [hiddenHead, setHiddenHead] = useState(() => {
    if (!recovered || !reader) return "";
    const { body, title } = recovered.draft;
    const stripped = withoutDerivedHeading(body, title, reader.heading);
    return body.slice(0, body.length - stripped.length);
  });
  const [ticketTitle, setTicketTitle] = useState("");
  const ticketTitleInput = useRef<HTMLInputElement>(null);
  const [links, setLinks] = useState<
    Awaited<ReturnType<typeof documents.links>>
  >([[], []]);
  const [linkError, setLinkError] = useState<FailureDescription | null>(null);
  // The same row the list shows (Plans with Archived ones, tickets, tags), read for this Document.
  const rowRead = useRead(documentRowRead, reader?.id ?? skip, { active });
  const row = rowRead.value ?? null;
  // The "…" menu opens one panel at a time, anchored to the menu's button.
  const [panel, setPanel] = useState<"details" | "link" | "ticket" | null>(
    null,
  );
  const [tagPickerOpen, setTagPickerOpen] = useState(false);
  const [tagRemovalError, setTagRemovalError] = useState<{
    failure: FailureDescription;
    retryName?: string;
  } | null>(null);
  const tagRemovalRetry = tagRemovalError?.retryName;
  const [suggestion, setSuggestion] = useState(
    recovered ? recovered.draft.suggestion : (currentTicket ?? null),
  );
  const linksKey = useRef("");
  // Each read answers only if no newer one started: an older answer never overwrites.
  const linksRequest = useRef(0);
  const refreshLinks = () => {
    if (reader) {
      const request = ++linksRequest.current;
      void documents
        .links(reader.id)
        .then((next) => {
          if (request !== linksRequest.current) return;
          const key = JSON.stringify(next);
          if (key === linksKey.current) return;
          linksKey.current = key;
          setLinks(next);
        })
        .catch((error: unknown) => {
          if (request === linksRequest.current)
            setLinkError(describeFailure(error, "load the connections"));
        });
    }
  };
  const refreshLinksRef = useRef(refreshLinks);
  useEffect(() => {
    refreshLinksRef.current = refreshLinks;
  });
  useEffect(() => {
    refreshLinksRef.current();
  }, [reader]);
  const [title, setTitle] = useState(
    recovered?.draft.title ?? initial?.title ?? seed?.title ?? "",
  );
  const [body, setBody] = useState(
    recovered?.draft.body ?? initial?.body ?? seed?.body ?? "",
  );
  const [summary, setSummary] = useState(
    recovered?.draft.summary ?? initial?.summary ?? "",
  );
  const [status, setStatus] = useState(
    initial && !modalCapture?.newlyCreated
      ? "Saved on this computer"
      : modalCapture
        ? "Start writing. We’ll save as you go."
        : "Autosaves",
  );
  const [savedDocument, setSavedDocument] = useState(initial);
  const latestDocument = useRef(initial);
  const rememberDocument = (document: Document) => {
    latestDocument.current = document;
    setSavedDocument(document);
  };
  const [trashed, setTrashed] = useState(initial?.trashed ?? false);
  const [transitioning, setTransitioning] = useState(false);
  const transition = useRef<{ trashed: boolean; requestId: string } | null>(
    null,
  );
  const [failed, setFailed] = useState(false);
  const reportUnsaved = useEffectEvent((unsaved: boolean) =>
    onUnsavedChange?.(unsaved),
  );
  useEffect(() => reportUnsaved(failed), [failed]);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [createError, setCreateError] = useState<FailureDescription | null>(
    null,
  );
  // A close or navigation that waited on a save that failed: the person may
  // still leave, keeping the draft on this device.
  const [leaveBlocked, setLeaveBlocked] = useState<(() => void) | null>(null);
  const [failedTrash, setFailedTrash] = useState(false);
  // Where a person tried to go after a failed save, when recovery could not keep the draft.
  const [copyResult, setCopyResult] = useState("");
  const [draftAtRisk, setDraftAtRisk] = useState<(() => void) | null>(null);
  // Editor state model. A Trash/Restore click is a one-shot intent: it is queued in
  // `transition` until the draft is saved, and dropped (remembered in `failedTransition`
  // for the Retry button only) as soon as anything fails, so autosave never replays it.
  const failedTransition = useRef<{
    trashed: boolean;
    requestId: string;
  } | null>(null);
  // Mirrors `trashed` for async callbacks. A Document in Trash cannot be written to.
  const trashedRef = useRef(initial?.trashed ?? false);
  const applyTrashed = (value: boolean) => {
    trashedRef.current = value;
    setTrashed(value);
  };
  const [external, setExternal] = useState<Snapshot | null>(
    recovered?.external ?? null,
  );
  const [compareEdits, setCompareEdits] = useState(false);
  // What the Document said when the edit began, to tell who changed which passage.
  const [compareBase, setCompareBase] = useState<Snapshot | null>(
    recovered?.external ? (recovered.saved ?? null) : null,
  );
  const compareTrigger = useRef<HTMLButtonElement>(null);
  // The draft "Reload saved content" threw away, offered back for a few seconds.
  const [discarded, setDiscarded] = useState<Snapshot | null>(
    recovered?.discarded ?? null,
  );
  useEffect(() => {
    if (!discarded) return;
    const timer = window.setTimeout(() => setDiscarded(null), 10000);
    return () => window.clearTimeout(timer);
  }, [discarded]);
  const externalRef = useRef<Snapshot | null>(recovered?.external ?? null);
  const draft = useRef<Snapshot>({ title, body, suggestion, summary });
  // The editor holds typing it has not reported yet: an outside change must
  // not replace the body meanwhile.
  const editorPending = useRef(false);
  const saved = useRef<Snapshot>(
    recovered?.saved ?? {
      // What a seed filled in is not saved yet, so autosave takes it.
      title: seed ? "" : title,
      body: seed ? "" : body,
      suggestion: null,
      summary: storedSummary(initial?.summary ?? ""),
    },
  );
  const id = useRef(recovered?.id ?? initial?.id ?? null);
  const pending = useRef<Pending | null>(recovered?.pending ?? null);
  const failedSave = useRef<Pending | null>(null);
  const saving = useRef(false);
  // `updated_at` of the stored Document as last loaded or saved here.
  const revision = useRef<string | null>(
    recovered?.revision ?? initial?.updated_at ?? null,
  );
  const externalRevision = useRef<string | null>(
    recovered?.externalRevision ?? null,
  );
  const recoveryPayload = () => {
    const dirty =
      storedTitle(draft.current.title) !== saved.current.title ||
      storedSummary(draft.current.summary) !== saved.current.summary ||
      draft.current.body !== saved.current.body ||
      draft.current.suggestion !== saved.current.suggestion;
    const payload =
      dirty || pending.current || discarded || externalRef.current
        ? {
            draft: draft.current,
            saved: saved.current,
            id: id.current,
            revision: revision.current,
            pending: pending.current,
            discarded,
            external: externalRef.current,
            externalRevision: externalRevision.current,
          }
        : null;
    return payload;
  };
  const persistRecovery = () => {
    const payload = recoveryPayload();
    return recovery.put(
      recoveryOwner,
      payload,
      payload
        ? [
            draft.current.body,
            pending.current?.snapshot.body ?? "",
            discarded?.body ?? "",
          ].filter(Boolean)
        : [],
    );
  };
  // The payload reads refs that change together with this state: the draft
  // (title, body, suggestion), Reload's offer, the outside change, and a save
  // or refresh (savedDocument, status).
  const persistChanged = useEffectEvent(() => {
    void persistRecovery().catch(() => {});
  });
  useEffect(
    () => persistChanged(),
    [
      recovery,
      title,
      body,
      summary,
      suggestion,
      discarded,
      external,
      savedDocument,
      status,
    ],
  );
  useEffect(() => {
    if (initial) return;
    let active = true;
    void workspaceAttachments
      .workspaceId()
      .then((workspaceId) => {
        if (!active) return null;
        fallbackWorkspace.current = workspaceId;
        return recovered || seeded ? null : readCaptureTextDraft(workspaceId);
      })
      .then((value) => {
        if (!active || !value || draft.current.body || draft.current.title)
          return;
        const result = recoverySchema.safeParse(value);
        if (!result.success) return;
        const snapshot = result.data;
        draft.current = snapshot.draft;
        saved.current = snapshot.saved;
        id.current = snapshot.id;
        pending.current = snapshot.pending;
        revision.current = snapshot.revision;
        externalRef.current = snapshot.external;
        externalRevision.current = snapshot.externalRevision;
        setTitle(snapshot.draft.title);
        setBody(snapshot.draft.body);
        setSummary(snapshot.draft.summary);
        setSuggestion(snapshot.draft.suggestion);
        setExternal(snapshot.external);
        setCompareBase(snapshot.external ? snapshot.saved : null);
        setDiscarded(snapshot.discarded);
        setStatus("Draft restored");
      })
      .catch(() => {})
      .finally(() => {
        if (active) setRestoringCapture(false);
      });
    return () => {
      active = false;
      fallbackWorkspace.current = null;
    };
  }, [initial, recovered, seeded]);
  const lastVersion = useRef<string | null>(
    initial ? `${initial.updated_at}|${initial.trashed}` : null,
  );
  const ticketRequest = useRef<{ title: string; id: string } | null>(null);
  const creatingTicket = useRef(false);
  const [ticketCreationPending, setTicketCreationPending] = useState(false);
  const ticketSource = useMemo(
    () => ({ id: initial?.id, active }),
    [initial?.id, active],
  );
  const activeTicketSource = useRef<typeof ticketSource | null>(null);
  useLayoutEffect(() => {
    activeTicketSource.current = ticketSource.active ? ticketSource : null;
    return () => {
      activeTicketSource.current = null;
    };
  }, [ticketSource]);
  const deferredAction = useRef<{
    run: () => void;
    keepDraftOnFailure: boolean;
  } | null>(null);
  const finish = () => {
    const action = deferredAction.current;
    deferredAction.current = null;
    if (!readOnly.current || action?.keepDraftOnFailure) action?.run();
  };
  const presence = useDialogPresence(onClose, capture);
  const close = useRef(capture ? presence.close : onClose);
  useEffect(() => {
    close.current = capture ? presence.close : onClose;
  }, [capture, onClose, presence.close]);
  const finishTransition = async () => {
    if (!transition.current || !id.current) return;
    setTransitioning(true);
    try {
      const intent = transition.current;
      const result =
        role?.kind === "workflow_guide" && workflowGuide
          ? await workflowGuide.setTrashed(
              { id: id.current, heading },
              intent.trashed,
              intent.requestId,
            )
          : await documents.setTrashed(
              id.current,
              intent.trashed,
              intent.requestId,
            );
      const movedToTrash = result?.trashed ?? intent.trashed;
      applyTrashed(movedToTrash);
      lastVersion.current = `${result?.updated_at ?? revision.current}|${movedToTrash}`;
      transition.current = null;
      failedTransition.current = null;
      setFailed(false);
      setStatus(movedToTrash ? "Moved to Trash" : "Restored");
      void wrote();
      // A draft kept while the Document was in Trash can be saved now.
      if (!movedToTrash) void save();
    } catch (error) {
      failedTransition.current = transition.current;
      transition.current = null;
      setFailed(true);
      setFailedTrash(true);
      setFailure(
        describeFailure(
          error,
          failedTransition.current?.trashed ? "move it to Trash" : "restore it",
        ),
      );
      setStatus("Not saved");
    } finally {
      setTransitioning(false);
    }
  };
  const save = async () => {
    if (saving.current || externalRef.current) return;
    if (trashedRef.current && id.current) {
      // Writes to a Document in Trash fail; don't let that block Restore or closing.
      if (deferredAction.current) finish();
      return;
    }
    const snapshot = draft.current;
    const titleChanged = storedTitle(snapshot.title) !== saved.current.title;
    const summaryChanged =
      storedSummary(snapshot.summary) !== saved.current.summary;
    const bodyChanged =
      snapshot.body !== saved.current.body ||
      snapshot.suggestion !== saved.current.suggestion;
    if (!pending.current && !titleChanged && !summaryChanged && !bodyChanged) {
      if (transition.current) void finishTransition();
      else if (deferredAction.current) finish();
      return;
    }
    if (
      !pending.current &&
      !id.current &&
      !snapshot.title.trim() &&
      !snapshot.body.trim()
    ) {
      if (deferredAction.current) finish();
      return;
    }
    if (readOnly.current) {
      const action = deferredAction.current;
      if (action?.keepDraftOnFailure) void leaveKeepingDraft(action.run);
      return;
    }
    const request = pending.current ?? {
      id: id.current,
      title: snapshot.title.trim() ? snapshot.title : null,
      body:
        !id.current || bodyChanged
          ? snapshot.suggestion
            ? `${snapshot.body}${snapshot.body ? "\n\n" : ""}[${snapshot.suggestion}](ticketd://ticket/${snapshot.suggestion})`
            : snapshot.body
          : null,
      titleChanged,
      summary: summaryChanged ? storedSummary(snapshot.summary) : null,
      requestId: crypto.randomUUID(),
      snapshot,
      revision: revision.current,
    };
    pending.current = request;
    failedSave.current = null;
    saving.current = true;
    setStatus("Saving…");
    setFailed(false);
    setDraftAtRisk(null);
    setLeaveBlocked(null);
    const slow = window.setTimeout(() => setStatus("Still saving…"), 2000);
    try {
      // Flush first: an explicit save clears a latched recovery failure, so the
      // put below is not rejected with the stale error after access returns.
      await recovery.flush();
      await persistRecovery();
      await recovery.flush();
      if (readOnly.current) {
        window.clearTimeout(slow);
        saving.current = false;
        setStatus("Draft kept");
        const action = deferredAction.current;
        if (action?.keepDraftOnFailure) void leaveKeepingDraft(action.run);
        return;
      }
      const result = await documents.save(
        request.id,
        request.title,
        request.body,
        request.titleChanged,
        request.revision,
        request.requestId,
        request.summary ?? undefined,
      );
      // Fails the save, so the same request is kept and tried again.
      await seed?.link(result);
      window.clearTimeout(slow);
      id.current = result.id;
      revision.current = result.updated_at;
      lastVersion.current = `${result.updated_at}|${result.trashed}`;
      rememberDocument(result);
      saved.current = {
        ...request.snapshot,
        title: storedTitle(request.snapshot.title),
        // A request that left the summary alone keeps what was stored before it.
        summary:
          request.summary === null
            ? saved.current.summary
            : storedSummary(request.snapshot.summary),
      };
      pending.current = null;
      await persistRecovery();
      saving.current = false;
      setStatus("Saved on this computer");
      void wrote();
      onSaved?.(result);
      if (!initial && !seed && fallbackWorkspace.current)
        void clearCaptureTextDraft(fallbackWorkspace.current).catch(() => {});
      refreshLinks();
      if (
        storedTitle(draft.current.title) !== saved.current.title ||
        storedSummary(draft.current.summary) !== saved.current.summary ||
        draft.current.body !== saved.current.body ||
        draft.current.suggestion !== saved.current.suggestion
      )
        void save();
      else if (transition.current) void finishTransition();
      else if (deferredAction.current) finish();
    } catch (error) {
      window.clearTimeout(slow);
      // The debounce may fire before React commits the failure notice.
      failedSave.current = request;
      saving.current = false;
      const action = deferredAction.current;
      deferredAction.current = null;
      const leaving = action?.keepDraftOnFailure ? action.run : null;
      transition.current = null;
      if (toFailure(error).kind === "conflict" && id.current) {
        // The stored Document moved on since it was loaded: keep the draft and let
        // the conflict notice decide. If nothing differs, retry on the new revision.
        try {
          const latest = await documents.show(id.current);
          pending.current = null;
          if (reconcile(latest)) {
            setStatus("Saved on this computer");
            void save();
          } else setFailed(false);
          return;
        } catch {
          /* Fall through to the ordinary failure below. */
        }
      }
      setFailed(true);
      setFailedTrash(false);
      setFailure(describeFailure(error, "save the Document"));
      // Closing never waits on a save that keeps failing (DR-08).
      setLeaveBlocked(() => leaving);
      setStatus("Not saved");
    }
  };
  const saveRef = useRef(save);
  useEffect(() => {
    saveRef.current = save;
  });
  useEffect(() => {
    const timer = window.setTimeout(() => {
      // A failed save is retried by Retry, or by the next change; autosave
      // never repeats the very same request on its own.
      if (
        failedSave.current === pending.current &&
        failedSave.current?.snapshot === draft.current
      )
        return;
      void saveRef.current();
    }, 400);
    return () => window.clearTimeout(timer);
  }, [title, body, summary, suggestion, readOnlyReason]);
  /**
   * Fold the stored Document into the editor. Returns true when it was settled (nothing
   * to resolve, or merged without touching the draft) and false when an outside change
   * conflicts with unsaved edits and the notice is showing.
   */
  const reconcile = (document: Document) => {
    applyTrashed(document.trashed);
    rememberDocument(document);
    const currentSuggestion = saved.current.suggestion;
    const link = currentSuggestion
      ? `[${currentSuggestion}](ticketd://ticket/${currentSuggestion})`
      : "";
    const hasLink = Boolean(
      currentSuggestion &&
      (document.body === link || document.body.endsWith(`\n\n${link}`)),
    );
    const next: Snapshot = {
      title: document.title ?? "",
      body: hasLink
        ? document.body.slice(0, -link.length).replace(/\n\n$/, "")
        : document.body,
      suggestion: hasLink ? currentSuggestion : null,
      summary: storedSummary(document.summary ?? ""),
    };
    const settle = () => {
      revision.current = document.updated_at;
      // A resolved or merged outside change always clears the notice.
      externalRef.current = null;
      setExternal(null);
      setCompareEdits(false);
      setBlockedLeaving(false);
    };
    if (
      next.title === saved.current.title &&
      next.summary === saved.current.summary &&
      next.body === saved.current.body
    ) {
      settle();
      return true;
    }
    const titleDirty = storedTitle(draft.current.title) !== saved.current.title;
    const summaryDirty =
      storedSummary(draft.current.summary) !== saved.current.summary;
    const bodyDirty =
      editorPending.current ||
      draft.current.body !== saved.current.body ||
      draft.current.suggestion !== saved.current.suggestion;
    const conflict =
      (titleDirty && next.title !== saved.current.title) ||
      (summaryDirty && next.summary !== saved.current.summary) ||
      (bodyDirty &&
        (next.body !== saved.current.body ||
          next.suggestion !== saved.current.suggestion));
    if (conflict || pending.current) {
      const previous = externalRef.current;
      if (
        previous &&
        ((titleDirty && next.title !== previous.title) ||
          (summaryDirty && next.summary !== previous.summary) ||
          (bodyDirty &&
            (next.body !== previous.body ||
              next.suggestion !== previous.suggestion)))
      ) {
        setCompareEdits(false);
      }
      // Preserve unrelated saved-field changes when the person chooses to
      // save over a conflicting field.
      if (titleDirty || summaryDirty || bodyDirty) {
        if (!titleDirty) {
          draft.current = { ...draft.current, title: next.title };
          saved.current = { ...saved.current, title: next.title };
          setTitle(next.title);
        }
        if (!summaryDirty) {
          draft.current = { ...draft.current, summary: next.summary };
          saved.current = { ...saved.current, summary: next.summary };
          setSummary(next.summary);
        }
        if (!bodyDirty) {
          draft.current = {
            ...draft.current,
            body: next.body,
            suggestion: next.suggestion,
          };
          saved.current = {
            ...saved.current,
            body: next.body,
            suggestion: next.suggestion,
          };
          setBody(next.body);
          setSuggestion(next.suggestion);
        }
      }
      externalRef.current = next;
      externalRevision.current = document.updated_at;
      setExternal(next);
      setCompareBase(saved.current);
      setStatus("Unsaved draft");
      return false;
    }
    // Nothing unsaved is at risk: refresh silently, keeping any unrelated dirty field.
    const before = saved.current.body;
    if (!writing && next.body !== before)
      setOpenedBody((opened) => opened ?? before);
    draft.current = {
      title: titleDirty ? draft.current.title : next.title,
      body: bodyDirty ? draft.current.body : next.body,
      suggestion: bodyDirty ? draft.current.suggestion : next.suggestion,
      summary: summaryDirty ? draft.current.summary : next.summary,
    };
    saved.current = next;
    settle();
    if (!titleDirty) setTitle(next.title);
    if (!summaryDirty) setSummary(next.summary);
    if (!bodyDirty) {
      setBody(next.body);
      setSuggestion(next.suggestion);
    }
    return true;
  };
  const reconcileRef = useRef(reconcile);
  useEffect(() => {
    reconcileRef.current = reconcile;
  });
  /** Reads the stored Document again and folds it in when it changed. */
  const refreshStored = () => {
    if (!id.current || saving.current) return;
    // Links change when other Documents or tickets are edited, not only this one.
    refreshLinksRef.current();
    const polled = id.current;
    return documents
      .version(polled)
      .then(async (version) => {
        // Only fetch the body when the stored Document actually changed.
        if (version.join("|") === lastVersion.current) return;
        const document = await documents.show(polled);
        if (saving.current) return;
        // Remembered only once resolved: a deferred conflict must be re-checked next poll.
        if (reconcileRef.current(document))
          lastVersion.current = version.join("|");
      })
      .catch(() => {});
  };
  // Another writer may have changed this Document or its links: look only when
  // the workspace says something changed.
  useOnWorkspaceChange(refreshStored, active);
  // While the conflict notice is up, clicks that would leave or Trash the Document are
  // ignored (not queued), so they cannot fire later after the person resolves it.
  const noticeRef = useRef<HTMLDivElement>(null);
  const [blockedLeaving, setBlockedLeaving] = useState(false);
  const blockWhileConflicted = () => {
    if (!externalRef.current) return false;
    setBlockedLeaving(true);
    noticeRef.current?.focus();
    // A click's own focus change can land after this handler; keep the notice focused.
    window.requestAnimationFrame(() => noticeRef.current?.focus());
    return true;
  };
  // After a failed save, waiting for the next save would trap the person in the
  // editor. Leaving keeps the draft in recovery instead, so it comes back on reopen;
  // only when that store cannot keep it either does leaving need a decision.
  const leaveKeepingDraft = async (action: () => void) => {
    try {
      if (!recovery.active) throw new Error("Draft recovery is unavailable");
      await recovery.flush();
      await persistRecovery();
      await recovery.flush();
    } catch {
      try {
        if (initial || !fallbackWorkspace.current)
          throw new Error("Document recovery requires workspace protection");
        await keepCaptureTextDraft(
          fallbackWorkspace.current,
          recoveryPayload(),
        );
      } catch {
        setDraftAtRisk(() => action);
        return;
      }
    }
    deferredAction.current = null;
    action();
  };
  const leave = (action: () => void) => {
    if (blockWhileConflicted()) return;
    if (failed && !saving.current) {
      void leaveKeepingDraft(action);
      return;
    }
    deferredAction.current = { run: action, keepDraftOnFailure: true };
    void save();
  };
  const navigate = (action: () => void) =>
    leave(() => {
      if (panel) {
        setPanel(null);
        actionsTrigger.current?.focus({ preventScroll: true });
      }
      action();
    });
  const runAfterSave: ModalCaptureAfterSave = (action) => {
    if (readOnlyReason || trashedRef.current || blockWhileConflicted()) return;
    deferredAction.current = {
      run: () => {
        if (latestDocument.current) action(latestDocument.current);
      },
      keepDraftOnFailure: false,
    };
    void save();
  };
  const requestCloseRef = useRef(() => {});
  const requestClose = () => leave(() => close.current());
  useEffect(() => {
    requestCloseRef.current = requestClose;
  });
  const startTransition = (next: { trashed: boolean; requestId: string }) => {
    if (blockWhileConflicted()) return;
    transition.current = next;
    // Restore doesn't wait for the draft: it can't be saved while in Trash.
    if (trashedRef.current) void finishTransition();
    else void save();
  };
  const seenCloseRequest = useRef(closeRequest);
  useEffect(() => {
    if (closeRequest === seenCloseRequest.current) return;
    seenCloseRequest.current = closeRequest;
    requestCloseRef.current();
  }, [closeRequest]);
  const toggleTrash = () =>
    startTransition({ trashed: !trashed, requestId: crypto.randomUUID() });
  const retry = () => {
    setDraftAtRisk(null);
    if (failedTrash && failedTransition.current)
      startTransition(failedTransition.current);
    else void save();
  };
  const instructionProject = row?.instruction_project;
  const archivedProject = instructionProject?.archived ?? false;
  const instructionLocked = archivedProject || (!!reader?.project_id && !row);
  const locked =
    trashed || transitioning || instructionLocked || !!readOnlyReason;
  const role = row ? row.role : reader?.role;
  const [bodyElement, setBodyElement] = useState<HTMLDivElement | null>(null);
  const discussions = useDocumentDiscussions({
    active,
    documentId: reader?.id ?? null,
    title: title.trim() || savedDocument?.heading || "Document",
    reloadKey: savedDocument?.updated_at ?? "",
    body: bodyElement,
    readOnly: locked,
    beforeWrite: () => saveRef.current(),
    compact,
    onOpenTicket: onOpenTicket
      ? (reference) => navigate(() => onOpenTicket(reference))
      : undefined,
  });
  const roleMetadata =
    role?.kind === "instructions" ? (
      instructionProject ? (
        <>
          <ProjectIcon
            project={{
              id: instructionProject.id,
              title: instructionProject.name,
            }}
            size={16}
          />
          <span>
            {instructionProject.name}
            {archivedProject && " (archived)"}
          </span>
          <span aria-hidden>·</span>
          <span>
            {instructionModeCopy(row?.instruction_mode ?? "append").state}
          </span>
        </>
      ) : (
        `Read before ${topicCopy[role.topic].before}`
      )
    ) : role?.kind === "workflow_guide" ? (
      !trashed && row?.active_workflow_guide ? (
        <>
          <StatusDot tone="positive" size={6} />
          Active workflow guide
        </>
      ) : (
        "Workflow guide"
      )
    ) : undefined;
  const heading =
    title.trim() ||
    savedDocument?.heading ||
    initial?.origin_brief?.trim() ||
    "Document";
  // Hold the outline's room at Edit entry, including when opening a recovered draft.
  const [sourceAtEdit, setSourceAtEdit] = useState(() =>
    recovered && reader
      ? withoutOpeningTitle(
          recovered.draft.body,
          recovered.draft.title,
          reader.heading,
        )
      : "",
  );
  const readSource = withoutOpeningTitle(body, title, savedDocument?.heading);
  /** The text as this person last had it, once someone else saved over it. */
  const [openedBody, setOpenedBody] = useState<string | null>(null);
  if (writing && openedBody !== null) setOpenedBody(null);
  const since = useMemo(() => {
    if (openedBody === null) return null;
    const changed = changedBlocks(
      withoutOpeningTitle(openedBody, title, savedDocument?.heading),
      readSource,
    );
    return changed.changes ? changed : null;
  }, [openedBody, readSource, title, savedDocument?.heading]);
  const minutes = useMemo(() => readingMinutes(readSource), [readSource]);
  const outlineSource = writing ? sourceAtEdit : readSource;
  const outline = useMemo(
    () => (outlineSource ? outlineOf(outlineSource) : NO_OUTLINE),
    [outlineSource],
  );
  const readingOutline = writing ? NO_OUTLINE : outline;
  const [scroller, setScroller] = useState<HTMLElement | null>(null);
  const folds = useSectionFolds(initial?.id ?? null, readingOutline);
  const {
    current: currentAnchor,
    goTo,
    endJump,
  } = useCurrentHeading(
    writing ? null : scroller,
    readingOutline,
    folds.folded,
    folds.introFolded,
  );
  /** Changes the folds and keeps the heading the reader is at where it was on screen. */
  const keepPlace = (change: () => void) => {
    const here =
      scroller && currentAnchor && headingElement(scroller, currentAnchor);
    const before = here ? here.getBoundingClientRect().top : 0;
    flushSync(change);
    const moved = here ? here.getBoundingClientRect().top - before : 0;
    if (scroller && moved !== 0) scroller.scrollBy(0, moved);
  };
  const expanded = reading?.expanded ?? false;
  const expandButton = useRef<HTMLButtonElement>(null);
  const showListButton = useRef<HTMLButtonElement>(null);
  const previousButton = useRef<HTMLButtonElement>(null);
  const nextButton = useRef<HTMLButtonElement>(null);
  // The control the pointer or keys just used leaves the bar; focus moves to its counterpart.
  const toggled = useRef(false);
  useEffect(() => {
    if (!toggled.current) return;
    toggled.current = false;
    (expanded ? showListButton : expandButton).current?.focus();
  }, [expanded]);
  const stepped = reading?.focus ?? null;
  useEffect(() => {
    if (!stepped) return;
    // The reader that stepped is replaced by this one: the same button takes focus again.
    // At the end of the list the button is off, and its opposite takes the focus.
    const button = (stepped === "next" ? nextButton : previousButton).current;
    const other = (stepped === "next" ? previousButton : nextButton).current;
    (button && !button.disabled ? button : other)?.focus();
    reading?.onFocused();
    // Only at the reader's first render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const railRoom = expanded && showsOutline(outline);
  const railShown = railRoom && !writing;
  // The heading line left out of the editor, while the body still starts with it.
  const head =
    writing && hiddenHead && body.startsWith(hiddenHead) ? hiddenHead : "";
  /** Opens or closes editing; the heading line the title shows stays out of the editor. */
  const setEditing = (edit: boolean) => {
    if (edit) endJump();
    const stripped = withoutDerivedHeading(body, title, savedDocument?.heading);
    setHiddenHead(
      edit && initial ? body.slice(0, body.length - stripped.length) : "",
    );
    setSourceAtEdit(edit ? readSource : "");
    setWriting(edit);
    // Starting to edit in a Tab keeps it, as typing would: no longer italic.
    if (edit && compact) onDirtyEdit?.();
  };
  const actionsTrigger = useRef<HTMLButtonElement>(null);
  const copyLink = useCopyDocumentLink();
  const markdownExport = useMarkdownExport(
    reader
      ? {
          kind: "document_content",
          id: reader.id,
          body,
        }
      : { kind: "markdown", body },
    actionsTrigger,
  );
  // E edits the Document in view, unless typing or another surface has focus.
  const editTrigger = useRef<HTMLButtonElement>(null);
  const editExitFocus = useRef<Element | null>(null);
  const finishEditing = (origin: Element | null) => {
    editExitFocus.current = origin;
    setEditing(false);
    if (compact && !externalRef.current) {
      void saveRef.current();
    }
  };
  useLayoutEffect(() => {
    if (writing || !editExitFocus.current) return;
    const origin = editExitFocus.current;
    editExitFocus.current = null;
    const edit = editTrigger.current;
    if (!active || !edit || edit.disabled || edit.closest("[hidden], [inert]"))
      return;
    const { activeElement, body } = edit.ownerDocument;
    if (activeElement === origin || activeElement === body) {
      edit.focus({ preventScroll: true });
    }
  }, [active, writing]);
  useEffect(() => {
    if (!reader) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "e" || event.metaKey || event.ctrlKey || event.altKey)
        return;
      const button = editTrigger.current;
      if (!button || !active || button.closest("[hidden]")) return;
      const target = event.target;
      if (
        compact &&
        (!(target instanceof Node) || !workspaceRef.current?.contains(target))
      ) {
        return;
      }
      if (
        target instanceof Element &&
        target.closest(
          "input, textarea, select, [contenteditable], [role=dialog], [role=menu], [role=listbox]",
        )
      )
        return;
      event.preventDefault();
      button.click();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [reader, active, compact]);
  const titleValue = title || (head ? heading : "");
  const changeTitle = (value: string) => {
    const changed = value !== draft.current.title;
    draft.current = { ...draft.current, title: value };
    setTitle(value);
    if (changed) onDirtyEdit?.();
  };
  const titleInput = capture ? (
    <Input
      id="document-title"
      aria-label="Title"
      variant="capture-title"
      placeholder="Document title"
      autoFocus={!modalCapture}
      // A title filled in from a note is not selected: typing must not replace it.
      onFocus={
        seed
          ? ({ currentTarget: input }) =>
              requestAnimationFrame(() =>
                input.setSelectionRange(input.value.length, input.value.length),
              )
          : undefined
      }
      readOnly={locked || restoringCapture}
      value={titleValue}
      onChange={(event) => changeTitle(event.target.value)}
    />
  ) : (
    // The title wraps as it does in reading, so it is a field that grows with its text; Enter
    // leaves it for the next field, as it would end a one-line input.
    <Textarea
      id="document-title"
      aria-label="Title"
      rows={1}
      placeholder="Title"
      readOnly={locked || restoringCapture || role?.kind === "instructions"}
      value={titleValue}
      onChange={(event) =>
        changeTitle(event.target.value.replace(/[\r\n]+/g, " "))
      }
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing) return;
        if (compact && event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          finishEditing(event.currentTarget);
          return;
        }
        if (event.key !== "Enter") return;
        event.preventDefault();
        refocusEditor();
      }}
    />
  );
  const [fadedStatus, setFadedStatus] = useState<string | null>(null);
  const [previousStatus, setPreviousStatus] = useState(status);
  if (previousStatus !== status) {
    setPreviousStatus(status);
    setFadedStatus(null);
  }
  useEffect(() => {
    if (status !== "Saved on this computer") return;
    const timer = window.setTimeout(() => setFadedStatus(status), 3000);
    return () => window.clearTimeout(timer);
  }, [status]);
  const isSaved = status === "Saved on this computer";
  const sync = useRecordSyncState(savedDocument?.id ?? null, isSaved);
  const reviewRequired = needsReview || sync === "needs_review";
  const statusLine = (
    <span
      role="status"
      aria-label={capture ? "Document save status" : "Document sync status"}
      className="document-status"
    >
      {reviewRequired ? (
        // Saved, but changed on two desktops: that is the state worth saying.
        <>
          <StatusDot tone="attention" size={10} />
          Needs review
        </>
      ) : sync === "synced" ? (
        <>
          <DesktopIcon name="CloudCheck" size={14} />
          Synced to Drive
        </>
      ) : (
        <>
          {isSaved && !modalCapture && <DesktopIcon name="Check" size={14} />}
          {capture && isSaved ? "Saved" : status}
        </>
      )}
    </span>
  );
  // What happens to the draft: kept by draft recovery if the person leaves,
  // kept only in the editor, or (when recovery failed too) at risk.
  const draftNote = failedTrash
    ? ""
    : draftAtRisk
      ? " This device cannot safely keep the draft. Attached files need workspace recovery. Retry, copy the text, or discard it to close."
      : recovery.active
        ? " Your draft stays on this device if you close."
        : " Your draft is still here.";
  const saveError = failed && failure && (
    <FailureAlert
      {...(capture && { size: "compact" as const })}
      failure={{ ...failure, sentence: `${failure.sentence}${draftNote}` }}
      onRetry={retry}
      actions={
        draftAtRisk ? (
          <>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => {
                void writeClipboard(draft.current.body).then((failure) =>
                  setCopyResult(
                    failure
                      ? `Couldn’t copy: ${failure}.`
                      : "Draft text copied.",
                  ),
                );
              }}
            >
              Copy text
            </Button>
            {copyResult && <span role="status">{copyResult}</span>}
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => {
                deferredAction.current = null;
                void recovery.put(recoveryOwner, null, []).catch(() => {});
                if (!initial && fallbackWorkspace.current)
                  void clearCaptureTextDraft(fallbackWorkspace.current).catch(
                    () => {},
                  );
                draftAtRisk();
              }}
            >
              Discard and close
            </Button>
          </>
        ) : (
          (capture || leaveBlocked) &&
          recovery.active && (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => {
                const leave = leaveBlocked ?? (() => close.current());
                setLeaveBlocked(null);
                void leaveKeepingDraft(leave);
              }}
            >
              {capture ? "Close and keep draft" : "Leave and keep draft"}
            </Button>
          )
        )
      }
    />
  );
  const connected = groupConnections(links);
  // The header names the Plan the Document belongs to: the one it is the spec of, else an Active
  // one, else an Archived one (the core orders the row's Plans that way).
  const crumbPlan = preferReturnCrumb ? null : row?.plans?.[0];
  // A Plan attached to the Document is listed under Linked, not as a mention.
  const isMention = (item: (typeof connected)[number]) =>
    item.kind !== "plan" || item.passages.length > 0;
  // Reference order (T-KQ1 before T-KQ3), not the order the links were recorded in.
  const mentions = connected
    .filter(isMention)
    .sort((a, b) =>
      a.label.localeCompare(b.label, undefined, { numeric: true }),
    );
  const detailsButton = useRef<HTMLButtonElement>(null);
  // Details sits beside a reader of 760px or more; a narrower one opens it in a popover.
  const [detailsSide, setDetailsSide] = useState(false);
  useLayoutEffect(() => {
    if (panel !== "details" || compact || !scroller) return;
    const article = scroller.closest(".document-workspace") ?? scroller;
    const measure = () => setDetailsSide(article.clientWidth >= 760);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(article);
    return () => observer.disconnect();
  }, [panel, compact, scroller]);
  const sideDetails = panel === "details" && !compact && detailsSide;
  const closePanel = () => {
    setPanel(null);
    detailsButton.current?.focus();
  };
  const linkedPlans = row?.plans ?? [];
  const linkedTickets = row?.tickets ?? [];
  // The mentions stay unmounted until first opened: a long Document can have dozens of passages.
  const [mentionsOpen, setMentionsOpen] = useState(false);
  const [mentionsSeen, setMentionsSeen] = useState(false);
  const mentionedBy = (kind: string, one: string, many: string) => {
    const count = mentions.filter((item) => item.kind === kind).length;
    return count > 0 ? plural(count, one, many) : "";
  };
  const mentionedLabel = `Mentioned in ${[
    mentionedBy("ticket", "ticket", "tickets"),
    mentionedBy("document", "Document", "Documents"),
    mentionedBy("plan", "Plan", "Plans"),
  ]
    .filter(Boolean)
    .join(" and ")}`;
  const passages = [
    ...new Set(mentions.flatMap((item) => item.passages)),
  ].filter((passage) => !bareLinkLabel(passage));
  const passageView = (passage: string) => (
    <DocumentNavigation.Provider
      key={passage}
      value={onOpenDocument ? (id) => navigate(() => onOpenDocument(id)) : null}
    >
      <PlanNavigation.Provider
        value={onOpenPlan ? (id) => navigate(() => onOpenPlan(id)) : null}
      >
        <div className="document-passage">
          <MarkdownDocument
            revision={workspaceRevision}
            source={passage}
            select={
              onOpenTicket
                ? (reference) => navigate(() => onOpenTicket(reference))
                : undefined
            }
          />
        </div>
      </PlanNavigation.Provider>
    </DocumentNavigation.Provider>
  );
  const connectionRow = (item: (typeof connected)[number]) => (
    <li key={`${item.kind}-${item.id}`}>
      <Button
        variant="ghost"
        onClick={() => {
          if (item.kind === "document")
            navigate(() => onOpenDocument?.(item.id));
          else if (item.kind === "ticket")
            navigate(() => onOpenTicket?.(item.label));
          else if (item.kind === "plan") navigate(() => onOpenPlan?.(item.id));
        }}
      >
        <ConnectedLabel item={item} />
      </Button>
      {item.attached && item.passages.length === 0 && item.kind !== "plan" && (
        <p className="document-direction">
          {item.to ? "Attached Document" : `Attached to ${item.label}`}
        </p>
      )}
    </li>
  );
  const updatedAt = savedDocument?.updated_at ?? initial?.updated_at ?? "";
  const createdAt = savedDocument?.created_at ?? initial?.created_at ?? "";
  const panelLabel =
    panel === "link"
      ? "Link a Document"
      : panel === "ticket"
        ? "Create ticket from this"
        : "Details";
  const changeTag = async (tag: string, present: boolean) => {
    if (!reader || locked) return;
    onDirtyEdit?.();
    try {
      await documents.setOrdinaryTag(reader.id, tag, present);
    } catch (error) {
      await rowRead.retry();
      throw error;
    }
    await wrote();
  };
  const changeTagGroup = async (
    groupId: string,
    expectedTagId: string | null,
    nextTagId: string | null,
  ) => {
    if (!reader || locked) return;
    onDirtyEdit?.();
    try {
      const tags = await documents.setTagGroupValue(
        reader.id,
        groupId,
        expectedTagId,
        nextTagId,
      );
      void wrote({
        fills: [
          updateRead(documentRowRead, reader.id, (row) => ({ ...row, tags })),
        ],
      });
    } catch (error) {
      await rowRead.retry();
      throw error;
    }
  };
  const applyTagGroup = useSavedItemTagGroupChange(changeTagGroup);
  const removeTag = async (name: string) => {
    setTagRemovalError(null);
    const { vocabulary } = tagDisplay;
    const tag = vocabulary?.tags.find((tag) => tag.name === name);
    const group =
      tag && vocabulary?.groups.find((group) => group.id === tag.group_id);
    try {
      if (tag && group)
        await applyTagGroup({
          kind: "group",
          group,
          previous: tag,
          next: null,
        });
      else await changeTag(name, false);
    } catch (error) {
      const failure = describeFailure(error, `remove the tag ${name}`);
      const needsReview = !!group || toFailure(error).kind === "conflict";
      if (needsReview && !group) await tagDisplay.retry();
      setTagRemovalError(
        needsReview
          ? {
              failure: {
                ...failure,
                sentence: `${failure.sentence} Review the current tags and choose again.`,
              },
            }
          : { failure, retryName: name },
      );
    }
  };
  const panelContent = initial && panel && (
    <>
      {panel === "details" && (
        <DocumentDetails
          document={initial}
          createdAt={createdAt}
          updatedAt={updatedAt}
          plans={row?.plans ?? []}
          tickets={linkedTickets}
          onOpenTicket={(reference) =>
            navigate(() => onOpenTicket?.(reference))
          }
        />
      )}
      {panel === "link" && (
        <DocumentPicker
          rows={0}
          exclude={[initial.id]}
          onPick={(picked) => {
            const link = documentLinkMarkdown(picked.id, picked.heading);
            const next = draft.current.body
              ? `${draft.current.body}\n\n${link}`
              : link;
            draft.current = { ...draft.current, body: next };
            setBody(next);
            onDirtyEdit?.();
            setLinkError(null);
            setPanel(null);
          }}
        />
      )}
      {panel === "ticket" && (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            event.stopPropagation();
            if (locked || !ticketTitle.trim() || creatingTicket.current) return;
            if (
              !ticketRequest.current ||
              ticketRequest.current.title !== ticketTitle
            )
              ticketRequest.current = {
                title: ticketTitle,
                id: crypto.randomUUID(),
              };
            creatingTicket.current = true;
            setTicketCreationPending(true);
            setCreateError(null);
            void documents
              .createTicket(initial.id, ticketTitle, ticketRequest.current.id)
              .then((ticket) => {
                if (activeTicketSource.current !== ticketSource) return;
                setPanel(null);
                navigate(() => {
                  if (activeTicketSource.current === ticketSource)
                    onOpenTicket?.(ticket.reference);
                });
              })
              .catch((error: unknown) => {
                if (activeTicketSource.current === ticketSource)
                  setCreateError(describeFailure(error, "create the ticket"));
              })
              .finally(() => {
                creatingTicket.current = false;
                setTicketCreationPending(false);
              });
          }}
        >
          <PopoverBody>
            <div className="document-panel-form">
              <Field>
                <FieldLabel htmlFor="ticket-from-document">
                  New ticket title
                </FieldLabel>
                <Input
                  id="ticket-from-document"
                  ref={ticketTitleInput}
                  autoFocus
                  disabled={locked}
                  readOnly={ticketCreationPending}
                  value={ticketTitle}
                  onChange={(event) => setTicketTitle(event.target.value)}
                />
              </Field>
              {createError && (
                <FailureAlert size="compact" failure={createError} />
              )}
            </div>
          </PopoverBody>
          <PopoverFooter
            leading={
              ticketTitle.trim() ? (
                <Button
                  type="button"
                  variant="ghost"
                  size="compact"
                  disabled={locked || ticketCreationPending}
                  onClick={() => {
                    setTicketTitle("");
                    setCreateError(null);
                    ticketTitleInput.current?.focus();
                  }}
                >
                  Clear
                </Button>
              ) : undefined
            }
            trailing={
              <Button
                type="submit"
                size="compact"
                disabled={locked || !ticketTitle.trim()}
                busy={ticketCreationPending}
              >
                Create ticket
              </Button>
            }
          />
        </form>
      )}
    </>
  );
  const saveOverExternal = () => {
    if (!external || externalRef.current !== external) return;
    saved.current = external;
    revision.current = externalRevision.current;
    pending.current = null;
    externalRef.current = null;
    setExternal(null);
    setCompareEdits(false);
    setBlockedLeaving(false);
    void save();
    refocusEditor();
  };
  const editorFeedback = (
    <>
      {saveError}
      {external && (
        <Alert ref={noticeRef} tabIndex={-1} tone="attention">
          <AlertDescription>
            Saved content changed while you were editing. Your draft is still
            here, and nothing is saved until you choose.
            {blockedLeaving && " Resolve the conflict before leaving."}
          </AlertDescription>
          <AlertActions
            leading={
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={() => {
                  setDiscarded(draft.current);
                  saved.current = external;
                  revision.current = externalRevision.current;
                  draft.current = external;
                  pending.current = null;
                  externalRef.current = null;
                  setExternal(null);
                  setBlockedLeaving(false);
                  setTitle(external.title);
                  setSummary(external.summary);
                  setBody(external.body);
                  setSuggestion(null);
                  setFailed(false);
                  setStatus("Loaded saved content");
                  refocusEditor();
                }}
              >
                Reload saved content
              </Button>
            }
            trailing={
              <Button
                ref={compareTrigger}
                type="button"
                size="sm"
                onClick={
                  modalCapture ? saveOverExternal : () => setCompareEdits(true)
                }
              >
                {modalCapture ? "Save my draft" : "Compare and resolve"}
              </Button>
            }
          />
        </Alert>
      )}
      {discarded && (
        <Alert role="status" size="compact">
          <AlertDescription>Your draft was discarded.</AlertDescription>
          <Button
            type="button"
            variant="outline"
            onClick={() => {
              draft.current = discarded;
              setTitle(discarded.title);
              setSummary(discarded.summary);
              setBody(discarded.body);
              setDiscarded(null);
              refocusEditor();
            }}
          >
            Undo
          </Button>
        </Alert>
      )}
    </>
  );
  const captureFeedback =
    capture && (saveError || external || discarded) && editorFeedback;
  const actionsMenu = reader && (
    <Popover
      open={panel !== null && !sideDetails}
      onOpenChange={(open) => {
        if (!open && !creatingTicket.current) setPanel(null);
      }}
    >
      <PopoverAnchor asChild>
        <span className="document-more">
          {/* Kept in Trash too, with Restore, so the header never changes shape (DR-10). */}
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <IconButton
                ref={actionsTrigger}
                label="Document actions"
                size={compact ? "icon-compact" : "icon-sm"}
                disabled={transitioning || ticketCreationPending}
              >
                <DesktopIcon name="MoreHorizontal" />
              </IconButton>
            </DropdownMenuTrigger>
            <DropdownMenuContent
              align="end"
              sideOffset={4}
              onCloseAutoFocus={(event) => {
                // A panel the menu opened keeps focus.
                if (panel || tagPickerOpen) event.preventDefault();
              }}
            >
              {!locked && role?.kind === "workflow_guide" && workflowGuide && (
                <>
                  <DropdownMenuGroup>
                    {workflowGuide.menuItem}
                  </DropdownMenuGroup>
                  <DropdownMenuSeparator />
                </>
              )}
              <DropdownMenuItem onSelect={() => setPanel("details")}>
                <DesktopIcon name="Info" />
                Details
              </DropdownMenuItem>
              <DropdownMenuItem
                disabled={locked}
                onSelect={() => setTagPickerOpen(true)}
              >
                <DesktopIcon name="Tag" />
                Add tags…
              </DropdownMenuItem>
              <DropdownMenuItem
                disabled={locked}
                onSelect={() => setPanel("link")}
              >
                <DesktopIcon name="Link2" />
                Link a Document…
              </DropdownMenuItem>
              <DropdownMenuSeparator />
              <DocumentActionRows
                actions={{
                  ...(onOpenGraph && {
                    onOpenGraph: () => navigate(() => onOpenGraph(reader.id)),
                  }),
                  onHistory: () => setHistoryOpen(true),
                  createTicketDisabled: locked,
                  onCreateTicket: () => {
                    // One step creates: the title starts as the Document's heading.
                    if (!ticketTitle.trim()) setTicketTitle(heading);
                    setPanel("ticket");
                  },
                  onCopyLink: () => copyLink(reader.id, heading),
                  onExport: () => void markdownExport.run(),
                  exportBusy: markdownExport.busy,
                  ...(!instructionLocked && {
                    trash: { trashed, toggle: toggleTrash },
                  }),
                }}
              />
            </DropdownMenuContent>
          </DropdownMenu>
        </span>
      </PopoverAnchor>
      <PopoverContent
        align="end"
        {...(panel === "link" && { sideOffset: 14 })}
        variant={
          panel === "link"
            ? "list"
            : panel === "ticket"
              ? "form-footer"
              : "form"
        }
        aria-label={panelLabel}
        {...(panel === "link" && { className: "document-link-pick" })}
        onEscapeKeyDown={(event) => {
          if (creatingTicket.current) event.preventDefault();
        }}
        onInteractOutside={(event) => {
          // The Details button closes its own panel: dismissing first would reopen it.
          if (
            creatingTicket.current ||
            detailsButton.current?.contains(event.target as Node)
          )
            event.preventDefault();
        }}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          actionsTrigger.current?.focus();
        }}
      >
        {panelContent}
      </PopoverContent>
    </Popover>
  );
  const compactStatus = external ? (
    <span
      role="status"
      aria-label="Document save status"
      className="document-reader-status"
      data-tone="attention"
    >
      Unsaved draft
    </span>
  ) : failed ? (
    <span
      role="status"
      aria-label="Document save status"
      className="document-reader-status"
      data-tone="error"
    >
      Not saved{" "}
      <Button variant="link" size="inline" onClick={retry}>
        Retry
      </Button>
    </span>
  ) : reviewRequired ? (
    <span
      role="status"
      aria-label="Document save status"
      className="document-reader-status"
      data-tone="attention"
    >
      Needs review
    </span>
  ) : isSaved ? (
    <span
      role="status"
      aria-label="Document save status"
      className="document-reader-status"
    >
      {sync === "synced" ? "Synced to Drive" : "Saved"}
    </span>
  ) : (
    <span
      role="status"
      aria-label="Document save status"
      className="document-reader-status"
    >
      {status}
    </span>
  );
  return (
    <DocumentSurface
      capture={capture}
      compact={compact}
      workspaceRef={workspaceRef}
      modalCapture={modalCapture}
      initialFocus={modalCapture ? initialEditorFocus : undefined}
      open={presence.dialog.open}
      onExitComplete={presence.dialog.onExitComplete}
      onClose={requestClose}
      // Cancel, the X and Escape leave as every way out does: after a failed
      // save the draft is kept by draft recovery and the dialog closes, or,
      // when recovery can't keep it, the failure offers Discard and close
      // (plans DR-08, set ER-05).
      onDismiss={requestClose}
      footer={
        suggestion ? (
          <Badge variant="linked">
            <DesktopIcon name="Link2" />
            Linked to <Reference>{suggestion}</Reference>
            <IconButton
              type="button"
              label={`Remove connection to ${suggestion}`}
              size="icon-card"
              onClick={() => {
                draft.current = { ...draft.current, suggestion: null };
                setSuggestion(null);
                refocusEditor();
              }}
            >
              <DesktopIcon name="X" />
            </IconButton>
          </Badge>
        ) : null
      }
      note={
        <>
          {statusLine}
          {capture && <span ref={setSessionHost} />}
          {modalCapture?.headerActions && (
            <ModalCaptureActions
              render={modalCapture.headerActions}
              afterSave={runAfterSave}
            />
          )}
        </>
      }
      error={
        (captureFeedback || modalCapture?.feedback) && (
          <>
            {captureFeedback}
            {modalCapture?.feedback}
          </>
        )
      }
    >
      {external && compareBase && compareEdits && (
        <Suspense>
          <CompareDialog
            base={compareBase}
            draft={{ title, summary, body }}
            saved={external}
            returnFocus={compareTrigger}
            onClose={() => setCompareEdits(false)}
            onSave={(merged) => {
              draft.current = { ...draft.current, ...merged };
              setTitle(merged.title);
              setSummary(merged.summary);
              setBody(merged.body);
              saveOverExternal();
            }}
          />
        </Suspense>
      )}
      {reader && compact && (
        <header
          className="ui-reader-bar document-reader-bar"
          data-document-reader-bar=""
        >
          <span className="document-reader-bar-identity">
            <DesktopIcon name="FileText" size={15} />
            <span className="ui-reader-bar-title document-reader-bar-title">
              Document
            </span>
          </span>
          <div className="document-reader-bar-actions">
            {compactStatus}
            {discussions.button}
            {actionsMenu}
            {!instructionLocked &&
              (writing ? (
                <Button
                  type="button"
                  variant="default"
                  size="compact"
                  aria-keyshortcuts="Escape"
                  disabled={transitioning}
                  onClick={(event) => {
                    const { currentTarget, detail } = event;
                    finishEditing(
                      detail === 0 &&
                        currentTarget.ownerDocument.activeElement ===
                          currentTarget
                        ? currentTarget
                        : null,
                    );
                  }}
                >
                  Done
                </Button>
              ) : (
                <Button
                  ref={editTrigger}
                  type="button"
                  variant="outline"
                  size="compact"
                  aria-keyshortcuts="E"
                  disabled={transitioning || trashed}
                  onClick={() => setEditing(true)}
                >
                  <DesktopIcon name="Pencil" size={14} />
                  Edit
                </Button>
              ))}
          </div>
          {markdownExport.element}
        </header>
      )}
      {reader && !compact && (
        <header className="document-bar" data-expanded={expanded || undefined}>
          {reading && expanded && (
            <span className="document-show-list">
              <IconButton
                ref={showListButton}
                label="Show the Documents list"
                onClick={() => {
                  toggled.current = true;
                  reading.onExpandedChange(false);
                }}
              >
                <DesktopIcon name="PanelLeftOpen" />
              </IconButton>
            </span>
          )}
          <span
            className="document-return"
            data-preferred={preferReturnCrumb || undefined}
          >
            <Button
              variant="ghost"
              size="sm"
              aria-label={backLabel}
              onClick={requestClose}
            >
              <DesktopIcon name="ArrowLeft" size="inherit" />
              <span className="document-crumb-name">
                {backLabel.replace(/^Back to /, "")}
              </span>
            </Button>
          </span>
          {crumbPlan && (
            <span className="document-plan-crumb">
              <Button
                variant="ghost"
                size="sm"
                aria-label={`Open Plan ${crumbPlan.name}`}
                onClick={() => navigate(() => onOpenPlan?.(crumbPlan.id))}
              >
                <DesktopIcon name="Layers" size={14} />
                <span className="document-plan-crumb-name">
                  {crumbPlan.name}
                </span>
              </Button>
            </span>
          )}
          {/* A slash separates two crumbs: with nothing before it (full width, no Plan) it is not drawn. */}
          {(preferReturnCrumb || crumbPlan || !expanded) && (
            <span aria-hidden="true" className="document-crumb-sep">
              /
            </span>
          )}
          <span className="document-crumb-title">{heading}</span>
          <div className="document-actions">
            {reading && !expanded && (
              <span className="document-expand">
                <IconButton
                  ref={expandButton}
                  label="Read full width"
                  onClick={() => {
                    toggled.current = true;
                    reading.onExpandedChange(true);
                  }}
                >
                  <DesktopIcon name="Maximize2" />
                </IconButton>
              </span>
            )}
            {reading && expanded && (
              // The slot stays when the Document is not in the list, so the icons never move.
              <div
                className="document-position"
                role="group"
                aria-label="Position in the list"
              >
                <span className="document-position-text">
                  {reading.place
                    ? `${reading.place.index} of ${reading.place.total}`
                    : "–"}
                </span>
                <IconButton
                  ref={previousButton}
                  label="Previous Document"
                  disabled={!reading.previous}
                  onClick={() =>
                    reading.previous &&
                    navigate(() =>
                      reading.onStep(reading.previous!, "previous"),
                    )
                  }
                >
                  <DesktopIcon name="ChevronUp" />
                </IconButton>
                <IconButton
                  ref={nextButton}
                  label="Next Document"
                  disabled={!reading.next}
                  onClick={() =>
                    reading.next &&
                    navigate(() => reading.onStep(reading.next!, "next"))
                  }
                >
                  <DesktopIcon name="ChevronDown" />
                </IconButton>
              </div>
            )}
            {!instructionLocked && (
              <Button
                ref={editTrigger}
                variant="ghost"
                size="sm"
                aria-keyshortcuts="E"
                disabled={transitioning || writing || trashed}
                onClick={() => setEditing(true)}
              >
                Edit
                <Kbd aria-hidden="true">E</Kbd>
              </Button>
            )}
            {onTogglePin && (
              <IconButton
                label={pinned ? "Unpin Document" : "Pin Document"}
                aria-pressed={pinned}
                disabled={pinDisabled || instructionLocked}
                onClick={onTogglePin}
              >
                <DesktopIcon name="Pin" />
              </IconButton>
            )}
            {discussions.button}
            <IconButton
              ref={detailsButton}
              label="Document details"
              aria-pressed={panel === "details"}
              disabled={transitioning || ticketCreationPending}
              onClick={() => setPanel(panel === "details" ? null : "details")}
            >
              <DesktopIcon name="Info" />
            </IconButton>
            {actionsMenu}
          </div>
          {markdownExport.element}
        </header>
      )}
      {reader && !writing && (
        <DocumentFind
          key={reader.id}
          scroller={scroller}
          onUnfold={() => keepPlace(folds.unfoldAll)}
        />
      )}
      {reader && historyOpen && (
        <RecordHistory
          kind="document"
          id={reader.id}
          subtitle={heading}
          onClose={() => setHistoryOpen(false)}
          // Their own restore is not news to them.
          onRestored={() =>
            void refreshStored()?.then(() => setOpenedBody(null))
          }
        />
      )}
      {sideDetails && (
        <aside
          aria-label="Details"
          className="knowledge-document-details"
          onKeyDown={(event) => {
            if (event.key !== "Escape") return;
            event.stopPropagation();
            closePanel();
          }}
        >
          <div className="knowledge-document-details-header">
            <h2>Details</h2>
            <IconButton
              label="Close Details"
              size="icon-compact"
              onClick={closePanel}
            >
              <DesktopIcon name="X" />
            </IconButton>
          </div>
          {panelContent}
        </aside>
      )}
      {/* The ticks come before the text in the tab order (right after the bar); they are positioned, so they stay where they are drawn. */}
      {reader &&
        !compact &&
        !writing &&
        scroller &&
        !railShown &&
        !sideDetails &&
        !discussions.panel &&
        showsOutline(outline) && (
          <DocumentOutline
            headings={outline}
            current={currentAnchor}
            folds={{
              folded: folds.folded.size + folds.introFolded.size,
              allFolded: folds.allFolded,
              foldAll: () => keepPlace(folds.foldAll),
              unfoldAll: () => keepPlace(folds.unfoldAll),
            }}
            onChoose={(heading) => {
              // A folded section has nothing to scroll to until it is open.
              flushSync(() => folds.reveal(heading.id));
              goTo(heading.id);
            }}
          />
        )}
      {/* The Discussion panel takes the margin the rail stands in. */}
      {!compact &&
        railShown &&
        !sideDetails &&
        !discussions.panel &&
        scroller && (
          <DocumentRail
            headings={outline}
            current={currentAnchor}
            scroller={scroller}
            folds={{
              folded: folds.folded.size + folds.introFolded.size,
              allFolded: folds.allFolded,
              foldAll: () => keepPlace(folds.foldAll),
              unfoldAll: () => keepPlace(folds.unfoldAll),
            }}
            onChoose={(heading) => {
              // A folded section has nothing to scroll to until it is open.
              flushSync(() => folds.reveal(heading.id));
              goTo(heading.id);
            }}
          >
            {(linkedPlans.length > 0 || linkedTickets.length > 0) && (
              <section
                aria-label="Linked"
                className="document-rail-linked q-scroll"
              >
                <h2>Linked</h2>
                <LinkedItems
                  limited
                  plans={linkedPlans}
                  tickets={linkedTickets}
                  onOpenPlan={(id) => navigate(() => onOpenPlan?.(id))}
                  onOpenTicket={(reference) =>
                    navigate(() => onOpenTicket?.(reference))
                  }
                />
              </section>
            )}
            {row && (
              <LinkedArtifacts owner={{ kind: "document", record: row.id }} />
            )}
          </DocumentRail>
        )}
      {since && !writing && !external && (
        <div className="floating-edit-position">
          <div className="floating-edit-bar document-live" role="status">
            <span>
              {since.changes} {since.changes === 1 ? "change" : "changes"}
              <span className="document-live-since"> since you opened it</span>
            </span>
            <Button
              variant="ghost"
              size="compact"
              onClick={() => showNextChange(scroller)}
            >
              Next change
            </Button>
            <IconButton
              label="Dismiss changes"
              size="icon-compact"
              onClick={() => setOpenedBody(null)}
            >
              <DesktopIcon name="X" />
            </IconButton>
          </div>
        </div>
      )}
      <div
        className="document-main q-scroll"
        ref={setScroller}
        data-rail={
          (!compact &&
            railRoom &&
            !sideDetails &&
            !discussions.panel &&
            scroller) ||
          undefined
        }
        data-details={sideDetails || undefined}
        data-writing={writing || undefined}
      >
        {reader && <NeedsReviewNotice kind="document" id={reader.id} />}
        {(readOnlyReason || instructionProject?.archived) && (
          <div className="document-trash-notice">
            <Alert role="status" size="compact">
              <AlertDescription>
                {readOnlyReason ??
                  `${instructionProject?.name} is archived. Reactivate this Project to edit its instructions.`}
              </AlertDescription>
            </Alert>
          </div>
        )}
        {trashed && (
          <div className="document-trash-notice">
            <Alert role="status">
              <AlertDescription>In Trash</AlertDescription>
              {!instructionLocked && (
                <AlertActions
                  trailing={
                    <Button
                      type="button"
                      size="compact"
                      disabled={transitioning}
                      onClick={toggleTrash}
                    >
                      <DesktopIcon name="RotateCcw" size={14} />
                      Restore
                    </Button>
                  }
                />
              )}
            </Alert>
          </div>
        )}
        {reader && compact && writing && (
          <div
            role="group"
            aria-label="Edit controls"
            className="document-compact-toolbar"
            data-density="tools"
          >
            <span ref={setSessionHost} className="floating-edit-tools" />
          </div>
        )}
        {reader &&
          (writing ? (
            // The title edits in place at the heading's size, without a box.
            <div className="document-title" data-value={titleValue}>
              {titleInput}
            </div>
          ) : (
            <h1 className="document-title">{heading}</h1>
          ))}
        {reader && (
          // Reading metadata stays in place; editing tools float outside the body.
          // A Document in a Tab starts at its text, as Design v4 draws it: the
          // line shows only when there is something to read or change on it.
          <>
            {(!compact || roleMetadata || (row?.tags?.length ?? 0) > 0) && (
              <DocumentMeta
                row={row}
                role={roleMetadata}
                updatedAt={updatedAt}
                minutes={minutes}
                storage={!compact && (isSaved || reviewRequired) && statusLine}
                tags={tagDisplay.tagsFor(row?.tags ?? [])}
                tagsLocked={locked}
                onRemoveTag={(tag) => void removeTag(tag)}
                tagEditor={
                  !instructionLocked && (
                    <SavedItemTagPicker
                      collection="documents"
                      names={row?.tags ?? []}
                      open={tagPickerOpen && !locked}
                      onOpenChange={setTagPickerOpen}
                      onToggle={changeTag}
                      onGroupChange={changeTagGroup}
                    >
                      <Button
                        type="button"
                        variant="ghost"
                        size="compact-caption"
                        className="h-6"
                        disabled={locked}
                      >
                        <DesktopIcon
                          name="Tag"
                          size={14}
                          data-icon="inline-start"
                        />
                        {row?.tags?.length ? "Edit tags" : "Add tags"}
                      </Button>
                    </SavedItemTagPicker>
                  )
                }
                onOpenPlan={(id) => navigate(() => onOpenPlan?.(id))}
                onOpenTicket={(reference) =>
                  navigate(() => onOpenTicket?.(reference))
                }
              />
            )}
            {writing && !(compact && !summary) ? (
              // The author's one-line summary edits in the place it is read.
              // `data-value` mirrors the text so the field is as tall as the whole summary.
              <div className="document-summary" data-value={summary}>
                <Textarea
                  aria-label="Summary"
                  rows={1}
                  placeholder="Add a one-line summary"
                  readOnly={locked}
                  value={summary}
                  onChange={(event) => {
                    // One line of text: a pasted line break becomes a space.
                    const value = event.target.value.replace(/[\r\n]+/g, " ");
                    const changed = value !== draft.current.summary;
                    draft.current = { ...draft.current, summary: value };
                    setSummary(value);
                    if (changed) onDirtyEdit?.();
                  }}
                  onKeyDown={(event) => {
                    if (event.nativeEvent.isComposing) return;
                    if (compact && event.key === "Escape") {
                      event.preventDefault();
                      event.stopPropagation();
                      finishEditing(event.currentTarget);
                      return;
                    }
                    // Enter leaves the field for the text, as it would end a line.
                    if (event.key !== "Enter") return;
                    event.preventDefault();
                    refocusEditor();
                  }}
                />
              </div>
            ) : (
              storedSummary(summary) && (
                <p className="document-summary">{storedSummary(summary)}</p>
              )
            )}
            {tagRemovalError && (
              <FailureAlert
                size="compact"
                failure={tagRemovalError.failure}
                {...(tagRemovalRetry !== undefined && {
                  onRetry: () => void removeTag(tagRemovalRetry),
                })}
              />
            )}
          </>
        )}
        {reader && compact && (saveError || external || discarded) && (
          <div className="document-compact-feedback">{editorFeedback}</div>
        )}
        {reader &&
          !compact &&
          (writing || saveError || external || discarded) && (
            <FloatingEditBar
              feedback={
                saveError || external || discarded ? editorFeedback : null
              }
              status={
                failed && !external ? (
                  <span role="status" aria-label="Document save status">
                    Not saved{" "}
                    <Button variant="link" size="inline" onClick={retry}>
                      Retry
                    </Button>
                  </span>
                ) : isSaved ? (
                  fadedStatus === status ? null : (
                    <span role="status" aria-label="Document save status">
                      <DesktopIcon name="Check" size={12} />
                      Saved
                    </span>
                  )
                ) : (
                  <span role="status" aria-label="Document save status">
                    {status}
                  </span>
                )
              }
              controlsRef={setSessionHost}
              {...(writing && {
                onDone: (event) => {
                  const { currentTarget, detail } = event;
                  finishEditing(
                    detail === 0 &&
                      currentTarget.ownerDocument.activeElement ===
                        currentTarget
                      ? currentTarget
                      : null,
                  );
                },
              })}
            />
          )}
        {!capture && suggestion && (
          <p className="text-muted-foreground">
            Connected to {suggestion}{" "}
            <Button
              variant="ghost"
              aria-label={`Remove connection to ${suggestion}`}
              onClick={() => {
                draft.current = { ...draft.current, suggestion: null };
                setSuggestion(null);
                refocusEditor();
              }}
            >
              Remove
            </Button>
          </p>
        )}
        {capture &&
          (modalCapture?.readOnlyTitle ? (
            <h3 className="capture-fixed-title">{heading}</h3>
          ) : seed ? (
            // A title filled in from a note is marked as New ticket marks its own.
            <div className="seeded-title">{titleInput}</div>
          ) : (
            titleInput
          ))}
        {modalCapture?.metadata && (
          <div className="document-meta">
            {typeof modalCapture.metadata === "function" ? (
              <ModalCaptureActions
                render={modalCapture.metadata}
                afterSave={runAfterSave}
              />
            ) : (
              modalCapture.metadata
            )}
          </div>
        )}
        <div
          className="document-body"
          data-wrap-placeholder={modalCapture?.placeholder ? "" : undefined}
          ref={modalCapture ? initialEditorFocus : setBodyElement}
          {...(modalCapture && { tabIndex: -1 })}
          {...(reader &&
            !writing &&
            chatSource(
              heading,
              { kind: "document", id: reader.id },
              { link: documentLinkMarkdown(reader.id, heading) },
            ))}
        >
          {capture || writing ? (
            <LazyMarkdownEditor
              recoveryOwner={recoveryOwner}
              attachmentTicketReference={currentTicket}
              value={head ? body.slice(head.length) : body}
              onChange={(value) => {
                const next = head + value;
                const changed = next !== draft.current.body;
                draft.current = { ...draft.current, body: next };
                setBody(next);
                if (changed) onDirtyEdit?.();
              }}
              onPendingChange={(pending) => {
                editorPending.current = pending;
                if (pending) onDirtyEdit?.();
              }}
              label={capture ? "Your thought" : "Document"}
              placeholder={
                capture
                  ? (modalCapture?.placeholder ?? "Write a thought…")
                  : "Write — type / for blocks"
              }
              readOnly={locked || restoringCapture}
              autoFocus={
                compact
                  ? writing && active
                  : Boolean(modalCapture) && focusBodyOnLoad
              }
              chrome={capture ? "compact" : "floating"}
              {...(!capture && {
                floatingFallback: (
                  <MarkdownDocument
                    source={head ? body.slice(head.length) : body}
                  />
                ),
              })}
              chromeHost={sessionHost}
              tabTools={compact}
              showAttachmentButton={!modalCapture}
              {...(!capture && {
                onEscape: () =>
                  finishEditing(
                    (editTrigger.current ?? workspaceRef.current)?.ownerDocument
                      .activeElement ?? null,
                  ),
              })}
              focusRequest={focusRequest}
            />
          ) : (
            <DocumentNavigation.Provider
              value={
                onOpenDocument
                  ? (id) => navigate(() => onOpenDocument(id))
                  : null
              }
            >
              <PlanNavigation.Provider
                value={
                  onOpenPlan ? (id) => navigate(() => onOpenPlan(id)) : null
                }
              >
                <MarkdownDocument
                  revision={workspaceRevision}
                  changed={since?.offsets}
                  onChange={
                    locked
                      ? undefined
                      : (value) => {
                          // Their own tick is not news to them.
                          setOpenedBody(null);
                          const next =
                            body.slice(0, body.length - readSource.length) +
                            value;
                          const changed = next !== draft.current.body;
                          draft.current = { ...draft.current, body: next };
                          setBody(next);
                          if (changed) onDirtyEdit?.();
                        }
                  }
                  source={readSource}
                  headings={outline}
                  folding={reader ? folds : undefined}
                  select={
                    onOpenTicket
                      ? (reference) => navigate(() => onOpenTicket(reference))
                      : undefined
                  }
                />
              </PlanNavigation.Provider>
            </DocumentNavigation.Provider>
          )}
        </div>

        {reader && (
          <aside className="document-end" aria-label="Document details">
            {rowRead.failure && (
              <FailureAlert
                size="compact"
                failure={rowRead.failure}
                onRetry={() => void rowRead.retry()}
              />
            )}
            {linkError && (
              <FailureAlert
                size="compact"
                failure={linkError}
                onRetry={() => {
                  setLinkError(null);
                  refreshLinks();
                }}
              />
            )}
            {(linkedPlans.length > 0 || linkedTickets.length > 0) && (
              <section aria-label="Linked">
                <h2>Linked</h2>
                <LinkedItems
                  limited
                  plans={linkedPlans}
                  tickets={linkedTickets}
                  onOpenPlan={(id) => navigate(() => onOpenPlan?.(id))}
                  onOpenTicket={(reference) =>
                    navigate(() => onOpenTicket?.(reference))
                  }
                />
              </section>
            )}
            {row && (
              <LinkedArtifacts owner={{ kind: "document", record: row.id }} />
            )}
            {mentions.length > 0 && (
              <section aria-label="Mentions">
                <Disclosure
                  iconSize={14}
                  label={mentionedLabel}
                  open={mentionsOpen}
                  onOpenChange={(open) => {
                    setMentionsOpen(open);
                    if (open) setMentionsSeen(true);
                  }}
                >
                  {mentionsSeen && (
                    <>
                      {links.some((group) => group.length === 100) && (
                        <p>Showing the first 100 items in each direction.</p>
                      )}
                      <FirstFew items={mentions}>
                        {(shown) => (
                          <ul className="document-mentions">
                            {shown.map((item) => connectionRow(item))}
                          </ul>
                        )}
                      </FirstFew>
                      {passages.length > 0 && (
                        <FirstFew items={passages}>
                          {(shown) => (
                            <ul className="document-passages">
                              {shown.map((passage) => (
                                <li key={passage}>
                                  <p className="document-passage-source">
                                    From{" "}
                                    {mentions
                                      .filter((item) =>
                                        item.passages.includes(passage),
                                      )
                                      .map((item) => item.label)
                                      .join(", ")}
                                  </p>
                                  {passageView(passage)}
                                </li>
                              ))}
                            </ul>
                          )}
                        </FirstFew>
                      )}
                    </>
                  )}
                </Disclosure>
              </section>
            )}
            {typeof children === "function" ? children({ trashed }) : children}
            {discussions.index}
          </aside>
        )}
      </div>
      {discussions.panel}
      {discussions.marks}
    </DocumentSurface>
  );
}

/** A passage that is only a link says nothing but its target's title: name it instead of quoting it. */
function bareLinkLabel(passage: string) {
  return /^\s*\[([^\]]+)\]\([^)]*\)\s*$/.exec(passage)?.[1] ?? null;
}

type Connection = {
  kind: string;
  id: string;
  label: string;
  trashed: boolean;
  to: boolean;
  from: boolean;
  passages: string[];
  /** A person attached the Document to the ticket; there is no passage to quote. */
  attached: boolean;
  /** A Plan attachment link (the spec or a supporting Document), which has no passage. */
  attachment: boolean;
};
/** One row per connected item, however many links or directions join it to this Document. */
function groupConnections(links: Awaited<ReturnType<typeof documents.links>>) {
  const rows = new Map<string, Connection>();
  links.forEach((group, direction) => {
    for (const link of group) {
      const out = direction === 0;
      const kind = out ? link.target_kind : link.source_kind;
      const id = out ? link.target_id : link.source_id;
      const key = `${kind}-${id}`;
      const row = rows.get(key) ?? {
        kind,
        id,
        label: out ? link.target_label : link.source_label,
        trashed: out ? link.target_trashed : link.source_trashed,
        to: false,
        from: false,
        passages: [],
        attached: false,
        attachment: false,
      };
      if (link.explicit) row.attached = true;
      if (kind === "plan" && !link.passage) row.attachment = true;
      if (out) row.to = true;
      else row.from = true;
      if (link.passage && !row.passages.includes(link.passage))
        row.passages.push(link.passage);
      rows.set(key, row);
    }
  });
  return [...rows.values()];
}
/** Looked-up ticket summaries by reference, so reopening a Document does not refetch them. */
const ticketSummaries = new Map<
  string,
  { title: string; status: string; project_status?: Ticket["project_status"] }
>();
/** Tickets show their status and title beside the reference; Plans using this Document read "Spec of …". */
function ConnectedLabel({ item }: { item: Connection }) {
  const [, refresh] = useState(0);
  const [unresolved, setUnresolved] = useState(false);
  const ticket =
    item.kind === "ticket" ? ticketSummaries.get(item.label) : undefined;
  // A ticket whose summary is still on its way shows a skeleton, not a generic icon and a bare reference.
  const loading = item.kind === "ticket" && !ticket && !unresolved;
  useEffect(() => {
    if (item.kind !== "ticket" || ticketSummaries.has(item.label)) return;
    let current = true;
    void client.showTicket(item.label).then(
      (found) => {
        ticketSummaries.set(item.label, {
          title: found.title,
          status: found.status,
          project_status: found.project_status,
        });
        if (current) refresh((n) => n + 1);
      },
      () => {
        if (current) setUnresolved(true);
      },
    );
    return () => {
      current = false;
    };
  }, [item.kind, item.label]);
  const text =
    item.attachment && item.passages.length === 0
      ? item.label
      : ticket?.title
        ? `${item.label} · ${ticket.title}`
        : item.label;
  const shown = item.trashed ? `${text} (Trash)` : text;
  return (
    <>
      {item.kind === "ticket" ? (
        ticket ? (
          <StatusIcon
            status={ticket.status}
            own={ticket.project_status}
            size={14}
            decorative
          />
        ) : loading ? (
          <Skeleton
            aria-hidden="true"
            shape="circle"
            className="size-4 shrink-0"
          />
        ) : (
          <DesktopIcon name="CircleDashed" size={14} />
        )
      ) : item.kind === "plan" ? (
        <DesktopIcon name="Layers" size={14} />
      ) : (
        <DesktopIcon name="FileText" size={14} />
      )}
      <Tooltip content={shown} overflowOnly>
        <span className="connected-label">{shown}</span>
      </Tooltip>
      {loading && <Skeleton aria-hidden="true" className="h-3 w-24 shrink-0" />}
    </>
  );
}
