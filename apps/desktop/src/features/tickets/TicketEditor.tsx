import { Check, Circle } from "@/lib/icons";
import { Spinner } from "@/components/ui/spinner";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { ticketDraftKey } from "./ticket-draft";
import { TITLE_MAX_LENGTH } from "@/lib/limits";
import { Tooltip } from "@/components/ui/tooltip";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import { EmptyState } from "@/components/ui/empty-state";
import { Kbd } from "@/components/ui/kbd";
import { Alert, AlertActions, AlertDescription } from "@/components/ui/alert";
import "./description.css";
import { TicketDescription } from "./TicketDescription";
import { SectionHeader } from "@/components/ui/section-header";
import {
  TICKET_DESCRIPTION_REVEAL,
  revealTicketDescription,
  type TicketDescriptionReveal,
} from "./description-navigation";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import { chatSource } from "@/features/chats/quotes";
import { LazyMarkdownEditor } from "@/features/markdown/LazyMarkdownEditor";
import {
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { FieldError } from "@/components/ui/field";
import { toFailure } from "@/lib/api/bridge-failure";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { FloatingEditBar } from "@/features/markdown/FloatingEditBar";
import { client, type Ticket } from "@/lib/api/client";
import { charSpanToUtf16, mentionStillAt, withoutBom } from "./mention-passage";
import { revealInDetail } from "./detail-scroll";
import { z } from "zod";
import {
  DraftRecoveryGate,
  useDraftRecovery,
} from "@/lib/draft-recovery-context";

/**
 * A backlink's passage, and the span of its mention as the core reports it: chars
 * into the description without a leading byte order mark.
 */
export type Mention = {
  passage: string;
  mentioned: string;
  start: number;
  end: number;
  key: number;
};
type Content = Pick<Ticket, "title" | "body">;

/**
 * An unsaved title or description draft, with the saved text it was written
 * against, so a reload can tell whether the stored ticket changed meanwhile.
 */
type StoredDraft = Content & { baseTitle: string; baseBody: string };
const storedDraftSchema = z.object({
  title: z.string(),
  body: z.string(),
  baseTitle: z.string(),
  baseBody: z.string(),
});
const draftKey = ticketDraftKey;

function storeDraft(id: string, draft: Content, saved: Content) {
  try {
    if (draft.title === saved.title && draft.body === saved.body)
      localStorage.removeItem(draftKey(id));
    else
      localStorage.setItem(
        draftKey(id),
        JSON.stringify({
          ...draft,
          baseTitle: saved.title,
          baseBody: saved.body,
        } satisfies StoredDraft),
      );
  } catch {
    /* A draft that cannot be kept on this device is still kept in the editor. */
  }
}

/** The editor's starting text: the ticket, plus any draft left behind on this device. */
function restore(
  ticket: Ticket,
  retained?: StoredDraft | null,
  coreActive = false,
): { draft: Content; saved: Content } {
  const current = { title: ticket.title, body: ticket.body };
  try {
    const raw = coreActive ? null : localStorage.getItem(draftKey(ticket.id));
    const value: unknown = retained ?? (raw ? JSON.parse(raw) : null);
    if (typeof value === "object" && value !== null) {
      const stored = value as Partial<StoredDraft>;
      const titleDirty =
        typeof stored.title === "string" &&
        typeof stored.baseTitle === "string" &&
        stored.title !== stored.baseTitle;
      const bodyDirty =
        typeof stored.body === "string" &&
        typeof stored.baseBody === "string" &&
        stored.body !== stored.baseBody;
      return {
        draft: {
          title: titleDirty ? (stored.title ?? current.title) : current.title,
          body: bodyDirty ? (stored.body ?? current.body) : current.body,
        },
        // Judge the draft against the text it was written over.
        saved: {
          title: titleDirty
            ? (stored.baseTitle ?? current.title)
            : current.title,
          body: bodyDirty ? (stored.baseBody ?? current.body) : current.body,
        },
      };
    }
  } catch {
    /* Start from the ticket. */
  }
  return { draft: current, saved: current };
}

const ACTIVE_OVERLAYS = [
  "[role=dialog]",
  "[role=alertdialog]",
  "[role=menu]",
  "[role=listbox]",
  "[data-slot=popover-content]",
]
  .map(
    (selector) =>
      `${selector}:not([data-state="closed"], [data-state="closed"] *)`,
  )
  .join(", ");

type TicketEditorProps = {
  ticket: Ticket;
  /** False when cached in a background or leaving TicketPage. */
  active?: boolean;
  /** Keep the saved copy's geometry while a fresh read is pending. */
  readOnly?: boolean;
  onSaved: (ticket: Ticket) => void;
  /** The ticket context and card between the title and description. */
  children?: ReactNode;
  select?: (
    reference: string,
    options?: import("@/features/tabs/record-tab-navigation").RecordClickOptions,
  ) => void;
  revision?: number;
  /** A description passage the person navigated here to read; null once they move on. */
  mention?: Mention | null;
};

/** Opens once stored recovery has loaded, so an unsaved draft comes back with it. */
export function TicketEditor(props: TicketEditorProps) {
  return (
    <DraftRecoveryGate>
      <RecoveredTicketEditor {...props} />
    </DraftRecoveryGate>
  );
}

function RecoveredTicketEditor({
  ticket,
  active = true,
  readOnly = false,
  onSaved,
  children,
  select,
  revision,
  mention = null,
}: TicketEditorProps) {
  const recovery = useDraftRecovery();
  const recoveryOwner = `ticket:${ticket.id}`;
  const workspace = useWorkspaceState();
  const workspaceBlockedReason = editingBlockedReason(workspace);
  const blockedReason = readOnly
    ? "Loading the latest ticket."
    : workspaceBlockedReason;
  const [restored] = useState(() =>
    restore(
      ticket,
      recovery.read(recoveryOwner, storedDraftSchema),
      recovery.active,
    ),
  );
  const [draft, setDraft] = useState<Content>(restored.draft);
  const [editorPending, setEditorPending] = useState(false);
  const titleRef = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    const title = titleRef.current;
    if (!title) return;
    const fitTitle = () => {
      if (!title.clientWidth) return;
      title.style.height = "auto";
      title.style.height = `${title.scrollHeight}px`;
    };
    fitTitle();
    void document.fonts?.ready.then(fitTitle);
    document.fonts?.addEventListener("loadingdone", fitTitle);
    if (typeof ResizeObserver === "undefined")
      return () => document.fonts?.removeEventListener("loadingdone", fitTitle);
    let width = title.clientWidth;
    const observer = new ResizeObserver(([entry]) => {
      if (!entry || entry.contentRect.width === width) return;
      width = entry.contentRect.width;
      fitTitle();
    });
    observer.observe(title);
    return () => {
      observer.disconnect();
      document.fonts?.removeEventListener("loadingdone", fitTitle);
    };
  }, [draft.title]);
  const [saved, setSaved] = useState<Content>(restored.saved);
  const [confirmSaved, setConfirmSaved] = useState(false);
  // After "Use saved text", what the save state says instead of "saved".
  const [adopted, setAdopted] = useState<string | null>(null);
  // Keep the unsaved text on this device, and write it once more as the page goes away.
  const ticketId = ticket.id;
  const latest = useRef({ draft, saved });
  useEffect(() => {
    latest.current = { draft, saved };
    if (recovery.active) {
      const dirty = draft.title !== saved.title || draft.body !== saved.body;
      void recovery
        .put(
          recoveryOwner,
          dirty
            ? { ...draft, baseTitle: saved.title, baseBody: saved.body }
            : null,
          dirty ? [draft.body] : [],
        )
        .catch(() => {});
    } else storeDraft(ticketId, draft, saved);
  }, [draft, saved, ticketId, recovery, recoveryOwner]);
  useEffect(() => {
    const flush = () => {
      if (!recovery.active)
        storeDraft(ticketId, latest.current.draft, latest.current.saved);
    };
    window.addEventListener("pagehide", flush);
    document.addEventListener("visibilitychange", flush);
    return () => {
      window.removeEventListener("pagehide", flush);
      document.removeEventListener("visibilitychange", flush);
    };
  }, [ticketId, recovery]);
  // "idle" until something is saved, so an untouched ticket doesn't say "Saved".
  const [state, setState] = useState<"idle" | "saved" | "pending" | "failed">(
    "idle",
  );
  const [error, setError] = useState<FailureDescription | null>(null);
  const [retry, setRetry] = useState(0);
  // "Saved" says so for 3s, then the state line's time is enough (P6).
  useEffect(() => {
    if (state !== "saved") return;
    const timer = window.setTimeout(() => setState("idle"), 3000);
    return () => window.clearTimeout(timer);
  }, [state]);
  // The floating bar hosts the editor's existing formatting controls.
  const [sessionHost, setSessionHost] = useState<HTMLSpanElement | null>(null);
  // "Keep my draft" saves at once instead of waiting out the typing delay.
  const immediate = useRef(false);
  const [bodyFocus, setBodyFocus] = useState(0);
  const [bodyCaret, setBodyCaret] = useState<string | undefined>();
  const [bodyMode, setBodyMode] = useState<
    "unopened" | "editing" | "editing-from-action" | "reading"
  >("unopened");
  const editingBody =
    bodyMode === "editing" || bodyMode === "editing-from-action";
  // The rail's Documents offer "Edit description" for a Document the description mentions.
  const reference = ticket.reference;
  useEffect(() => {
    const edit = (event: Event) => {
      const detail = (
        event as CustomEvent<{ reference: string; documentId?: string }>
      ).detail;
      if (detail.reference === reference && !blockedReason) {
        setBodyCaret(detail.documentId);
        setBodyMode("editing");
        setBodyFocus((count) => count + 1);
      }
    };
    window.addEventListener("ticketd:edit-description", edit);
    return () => window.removeEventListener("ticketd:edit-description", edit);
  }, [reference, blockedReason]);
  const editButton = useRef<HTMLElement>(null);
  const visibleEditButton = useRef<HTMLButtonElement>(null);
  // E edits the description of the ticket in view, unless typing or another dialog has focus.
  useEffect(() => {
    if (!active) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "e" || event.metaKey || event.ctrlKey || event.altKey)
        return;
      const button = editButton.current;
      // A hidden page, or one the dependency graph covers, is not in view.
      if (!button || button.closest("[hidden], [inert], [data-graph]")) return;
      const target = event.target;
      if (
        (target instanceof Element &&
          target.closest(
            `input, textarea, select, [contenteditable], ${ACTIVE_OVERLAYS}`,
          )) ||
        document.querySelector(ACTIVE_OVERLAYS)
      )
        return;
      event.preventDefault();
      if (!blockedReason) setBodyMode("editing");
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, blockedReason]);
  const inFlight = useRef(false);
  const [saving, setSaving] = useState(false);
  // Which field the last save carried, so the status line names it.
  const [savedField, setSavedField] = useState("Changes");
  const bodyRef = useRef<HTMLDivElement>(null);
  const documentRef = useRef<HTMLDivElement>(null);
  const readingTarget = useRef<TicketDescriptionReveal["target"] | null>(null);
  useEffect(() => {
    if (!editingBody) {
      const target = readingTarget.current;
      if (target !== null) {
        readingTarget.current = null;
        revealTicketDescription(ticketId, target);
      }
      return;
    }
    function reveal(event: Event) {
      const { detail } = event as CustomEvent<TicketDescriptionReveal>;
      if (
        detail?.ticketId !== ticketId ||
        !bodyRef.current ||
        bodyRef.current.closest("[hidden], [inert], [data-graph]")
      )
        return;
      // The draft stays in the editor state. The reader can reveal the saved
      // or edited Markdown as soon as it mounts.
      readingTarget.current = detail.target;
      setBodyMode("reading");
    }
    window.addEventListener(TICKET_DESCRIPTION_REVEAL, reveal);
    return () => window.removeEventListener(TICKET_DESCRIPTION_REVEAL, reveal);
  }, [editingBody, ticketId]);
  const noteRef = useRef<HTMLParagraphElement>(null);
  // A mention is revealed once. It is dropped when the person starts editing, when
  // the saved text changes under it, or when the next navigation clears it, so
  // none of those can bring the highlight back.
  const [handledMention, setHandledMention] = useState<number | null>(null);
  const [shown, setShown] = useState<{ mention: Mention; body: string } | null>(
    null,
  );
  if (mention && mention.key !== handledMention) {
    setHandledMention(mention.key);
    // Judge the mention against the saved body the core computed it from.
    setShown({ mention, body: ticket.body });
    // The rendered description is hidden while editing; a mention returns to it.
    if (editingBody) setBodyMode("reading");
  } else if (shown && (!mention || editingBody || shown.body !== ticket.body)) {
    setShown(null);
  }
  // The renderer sees the body without its byte order mark, and the core counts
  // chars; the mark needs UTF-16 offsets into that same text.
  const rendered = withoutBom(draft.body);
  const titleConflict =
    draft.title !== saved.title && ticket.title !== saved.title;
  const bodyConflict = draft.body !== saved.body && ticket.body !== saved.body;
  const span = shown
    ? charSpanToUtf16(rendered, {
        start: shown.mention.start,
        end: shown.mention.end,
      })
    : null;
  const mark =
    shown && span && mentionStillAt(rendered, shown.mention.passage, span)
      ? {
          ...span,
          key: shown.mention.key,
          describedBy: `mention-note-${ticket.id}`,
        }
      : undefined;
  // Scroll to the marked passage and focus it, once per mention. React renders the
  // mark; this only reads the DOM and writes the status text it points to. When no
  // block carries the mark, say so and land on the description instead.
  useEffect(() => {
    if (!shown) {
      if (noteRef.current) {
        noteRef.current.textContent = "";
        noteRef.current.className = "sr-only";
      }
      return;
    }
    const block =
      documentRef.current?.querySelector<HTMLElement>(
        "[data-mention-target]",
      ) ?? null;
    const target = block ?? bodyRef.current;
    const note = noteRef.current;
    if (note) {
      note.textContent = block
        ? `Mentions ${shown.mention.mentioned}`
        : `Couldn't find the mention of ${shown.mention.mentioned} in the rendered description.`;
      note.className = block ? "sr-only" : "mention-missing";
    }
    if (target) {
      revealInDetail(target);
      target.focus({ preventScroll: true });
    }
  }, [shown]);
  const dirty = draft.title !== saved.title || draft.body !== saved.body;
  const titleDirty = draft.title !== saved.title;
  // A ticket always has a title: an empty one is never sent (the core would
  // refuse it), the last saved title stays, and the field says why.
  const titleInvalid = titleDirty && draft.title.trim() === "";
  const unsent = (titleDirty && !titleInvalid) || draft.body !== saved.body;
  // Typing the editor has not reported yet counts as an edit, so an outside
  // change never replaces it.
  const bodyDirty = draft.body !== saved.body || editorPending;
  const externalChange =
    (titleDirty && ticket.title !== saved.title) ||
    (bodyDirty && ticket.body !== saved.body);
  // Refresh untouched fields independently while retaining a draft in the other field.
  if (
    !saving &&
    ((!titleDirty && ticket.title !== saved.title) ||
      (!bodyDirty && ticket.body !== saved.body))
  ) {
    const content = {
      title: titleDirty ? saved.title : ticket.title,
      body: bodyDirty ? saved.body : ticket.body,
    };
    setSaved(content);
    setDraft({
      title: titleDirty ? draft.title : content.title,
      body: bodyDirty ? draft.body : content.body,
    });
  }

  useEffect(() => {
    if (
      blockedReason ||
      !unsent ||
      externalChange ||
      inFlight.current ||
      state === "failed"
    )
      return;
    const delay = immediate.current ? 0 : 500;
    const timer = window.setTimeout(() => {
      immediate.current = false;
      inFlight.current = true;
      setSaving(true);
      setState("pending");
      const patch: { title?: string; body?: string } = {};
      if (draft.title !== saved.title && !titleInvalid)
        patch.title = draft.title;
      if (draft.body !== saved.body) patch.body = draft.body;
      setSavedField(
        patch.title !== undefined && patch.body !== undefined
          ? "Title and description"
          : patch.title !== undefined
            ? "Title"
            : "Description",
      );
      // The core refuses the change if the stored text is no longer what this editor
      // last loaded or saved, so an agent's edit is never silently overwritten.
      const guarded = {
        ...patch,
        ...(patch.title !== undefined && { expected_title: saved.title }),
        ...(patch.body !== undefined && { expected_body: saved.body }),
      };
      void recovery
        .flush()
        .then(() => client.changeTicket(ticket.reference, guarded))
        .then((result) => {
          setSaved({ title: result.title, body: result.body });
          setDraft((current) => ({
            title:
              patch.title !== undefined && current.title === draft.title
                ? result.title
                : current.title,
            body: current.body === draft.body ? result.body : current.body,
          }));
          onSaved(result);
          setError(null);
          setState("saved");
        })
        .catch(async (reason: unknown) => {
          const failure = toFailure(reason);
          if (failure.workspaceFailure) {
            // The Workspace band retries write access. Keep this draft queued for it.
            setError(null);
            setState("pending");
            return;
          }
          if (failure.kind === "conflict") {
            try {
              const latest = await client.showTicket(ticket.reference);
              // The parent adopts the stored ticket, so the notice below compares
              // the draft with it. A field whose draft already equals the stored
              // text has nothing to resolve.
              setSaved((current) => ({
                title:
                  draft.title === latest.title ? latest.title : current.title,
                body: draft.body === latest.body ? latest.body : current.body,
              }));
              onSaved(latest);
              setState("pending");
              return;
            } catch {
              /* Fall through to the ordinary failure. */
            }
          }
          setError(
            describeFailure(
              failure,
              patch.title !== undefined && patch.body !== undefined
                ? "save the title and description"
                : patch.title !== undefined
                  ? "save the title"
                  : "save the description",
            ),
          );
          setState("failed");
        })
        .finally(() => {
          inFlight.current = false;
          setSaving(false);
        });
    }, delay);
    return () => window.clearTimeout(timer);
    // `saving` re-arms the save a conflict choice made while another was still in flight.
  }, [
    blockedReason,
    draft,
    saved,
    unsent,
    titleInvalid,
    externalChange,
    ticket.reference,
    onSaved,
    state,
    retry,
    saving,
    recovery,
  ]);

  /**
   * "Use saved text": only the field in conflict takes the saved text; a
   * draft in the other field stays and keeps saving. Nothing was saved, so
   * the save state says which saved text is now in use.
   */
  function adoptSaved() {
    const next = {
      title: titleConflict ? ticket.title : draft.title,
      body: bodyConflict ? ticket.body : draft.body,
    };
    const base = {
      title: titleConflict ? ticket.title : saved.title,
      body: bodyConflict ? ticket.body : saved.body,
    };
    setDraft(next);
    setSaved(base);
    setConfirmSaved(false);
    const stillDirty = next.title !== base.title || next.body !== base.body;
    setAdopted(
      titleConflict && bodyConflict
        ? "Using the saved title and description"
        : titleConflict
          ? "Using the saved title"
          : "Using the saved description",
    );
    setState(stillDirty ? "pending" : "idle");
    focusEditor();
  }
  /** After a conflict choice the notice goes away; the caret returns to the text in conflict. */
  function focusEditor() {
    if (bodyConflict) {
      setBodyMode("editing");
      setBodyFocus((count) => count + 1);
    } else window.requestAnimationFrame(() => titleRef.current?.focus());
  }
  const conflict = externalChange && dirty;
  const draftHasText =
    (titleConflict && draft.title.trim() !== "") ||
    (bodyConflict && draft.body.trim() !== "");
  // Title and description edits record no author, so only a source ticket can name who changed it.
  const changedBy = ticket.source?.provider_name
    ? ` by ${ticket.source.provider_name}`
    : "";
  const notice = conflict && (
    <Alert tone="attention" role="status" className="editor-conflict">
      <AlertDescription>
        {titleConflict && bodyConflict
          ? "The saved title and description"
          : titleConflict
            ? "The saved title"
            : "The saved description"}{" "}
        changed elsewhere{changedBy} while you were editing.
        {titleConflict && (
          <>
            {" "}
            Saved: <strong>{ticket.title}</strong>
          </>
        )}
      </AlertDescription>
      <AlertActions
        leading={
          confirmSaved ? (
            <span className="editor-conflict-question">
              Discard your draft?
            </span>
          ) : (
            <Button
              variant="ghost"
              size="sm"
              type="button"
              onClick={() =>
                draftHasText ? setConfirmSaved(true) : adoptSaved()
              }
            >
              Use saved text
            </Button>
          )
        }
        trailing={
          confirmSaved ? (
            <>
              <Button
                variant="ghost"
                size="sm"
                type="button"
                onClick={() => {
                  setConfirmSaved(false);
                  focusEditor();
                }}
              >
                Cancel
              </Button>
              <Button
                variant="destructive"
                size="sm"
                type="button"
                onClick={() => adoptSaved()}
                autoFocus
              >
                Discard draft
              </Button>
            </>
          ) : (
            <Button
              size="sm"
              type="button"
              onClick={() => {
                immediate.current = true;
                setSaved({ title: ticket.title, body: ticket.body });
                setState("pending");
                focusEditor();
              }}
            >
              Keep my draft
            </Button>
          )
        }
      />
    </Alert>
  );
  function edit(next: Content) {
    setDraft(next);
    setAdopted(null);
    setState("pending");
  }
  function finishEditing() {
    const previousFocus = document.activeElement;
    const preferVisibleEdit = bodyMode === "editing-from-action";
    setBodyMode("reading");
    // A control outside Description editing can keep focus, including a Send back form.
    if (
      previousFocus !== document.body &&
      !bodyRef.current?.contains(previousFocus) &&
      !previousFocus?.closest(".floating-edit-position")
    )
      return;
    window.requestAnimationFrame(() => {
      // Closing hides the editor and can leave focus on the body. Respect any
      // newer focus choice, and keep the pane at its current reading position.
      if (
        document.activeElement === document.body ||
        document.activeElement === previousFocus
      ) {
        const target =
          (preferVisibleEdit ? visibleEditButton.current : null) ??
          editButton.current;
        target?.focus({ preventScroll: true });
      }
    });
  }
  const onEscapeEditing = useEffectEvent((event: KeyboardEvent) => {
    if (
      event.key !== "Escape" ||
      event.defaultPrevented ||
      event.repeat ||
      event.isComposing ||
      event.keyCode === 229
    )
      return;
    const body = bodyRef.current;
    if (!body || body.closest("[hidden], [inert], [data-graph]")) return;
    const pane =
      body.closest(".ticket-detail") ??
      body.closest("#detail") ??
      body.closest(".ticket-editor");
    if (!pane) return;
    const target = event.target;
    if (!(target instanceof Element)) return;
    const inPane =
      pane.contains(target) ||
      (target === document.body &&
        Boolean(
          pane.closest(
            ".ticket-workspace.expanded, .ticket-workspace[data-peek], .ticket-workspace[data-chat-beside]",
          ),
        ));
    if (!inPane) return;
    // Markdown needs to flush changes and dismiss its own caret menu first.
    if (body.contains(target) && target.closest(".markdown-editor")) return;
    if (
      target.closest(ACTIVE_OVERLAYS) ||
      document.querySelector(ACTIVE_OVERLAYS)
    )
      return;
    event.preventDefault();
    event.stopPropagation();
    finishEditing();
  });
  useEffect(() => {
    if (!active || !editingBody) return;
    // While Description is editing, lower Ticket forms receive the next Escape.
    document.addEventListener("keydown", onEscapeEditing, true);
    return () => document.removeEventListener("keydown", onEscapeEditing, true);
  }, [active, editingBody]);
  // A save a full disk could not write stays in the edit bar; the Workspace
  // band above offers the retry. "Done" leaves the quieter caption.
  const unwritten =
    workspace?.problem === "disk_full" && unsent && state === "pending";
  const [dismissedUnwritten, setDismissedUnwritten] = useState(false);
  if (dismissedUnwritten && !unwritten) setDismissedUnwritten(false);
  const notSaved = unwritten && !dismissedUnwritten;
  const saveState = saving
    ? "Saving…"
    : conflict
      ? "Unsaved — choose a version"
      : unsent && state !== "failed"
        ? "Pending save"
        : state === "failed"
          ? `${savedField} not saved`
          : state === "saved"
            ? `${savedField} saved`
            : (adopted ?? "");
  return (
    <div
      className="ticket-editor"
      data-ticket-editing-body={active && editingBody ? "" : undefined}
    >
      <h1 className="editor-title" aria-label={draft.title}>
        <span className="sr-only">Title</span>
        <textarea
          ref={titleRef}
          aria-label="Title"
          disabled={Boolean(blockedReason)}
          rows={1}
          maxLength={TITLE_MAX_LENGTH}
          value={draft.title}
          aria-invalid={titleInvalid || undefined}
          aria-describedby={
            titleInvalid ? `title-error-${ticket.id}` : undefined
          }
          // A title is one line: pasted line breaks become spaces, and Enter
          // does not add one (the core refuses a multi-line title).
          onChange={(event) =>
            edit({
              ...draft,
              title: event.target.value.replace(/\s*[\r\n]+\s*/g, " "),
            })
          }
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.nativeEvent.isComposing)
              event.preventDefault();
          }}
        />
      </h1>
      {titleInvalid && (
        <div className="editor-title-error">
          <FieldError id={`title-error-${ticket.id}`}>
            A ticket needs a title.
          </FieldError>
        </div>
      )}
      {titleConflict && !bodyConflict && notice}
      {children}
      <div className="ticket-title-feedback">
        {!editingBody && state !== "failed" && !notSaved && (
          <span role="status" className="editor-save-state">
            {saveState}
          </span>
        )}
      </div>
      {(editingBody || state === "failed" || notSaved) && (
        <FloatingEditBar
          active={active}
          controlsRef={setSessionHost}
          onDone={() => {
            setDismissedUnwritten(true);
            finishEditing();
          }}
          status={
            <span role="status" data-save={state}>
              {state === "failed" ? (
                <Circle
                  className="size-2 fill-current text-status-blocked"
                  aria-hidden="true"
                />
              ) : notSaved ? (
                <Circle
                  className="size-2 text-status-blocked"
                  aria-hidden="true"
                />
              ) : !blockedReason && !conflict && (saving || unsent) ? (
                <Spinner size={12} aria-hidden="true" />
              ) : state === "saved" ? (
                <Check className="size-3" aria-hidden="true" />
              ) : null}
              {state === "failed" || notSaved
                ? "Not saved"
                : conflict
                  ? "Choose a version"
                  : saving || unsent
                    ? blockedReason
                      ? "Pending save"
                      : "Saving…"
                    : state === "saved"
                      ? "Saved"
                      : ""}
              {state === "failed" && (
                <Button
                  variant="link"
                  size="inline"
                  onClick={() => {
                    setState("pending");
                    setRetry((value) => value + 1);
                  }}
                >
                  Retry
                </Button>
              )}
            </span>
          }
        />
      )}
      <div
        className="editor-body"
        data-conflict={bodyConflict ? "true" : undefined}
        ref={bodyRef}
        tabIndex={-1}
        role="group"
        aria-labelledby={`body-${ticket.id}`}
      >
        {/* Always present, so a screen reader announces text written into it. */}
        <p
          ref={noteRef}
          id={`mention-note-${ticket.id}`}
          aria-live="polite"
          aria-atomic="true"
          className="sr-only"
        />
        {bodyConflict && notice}
        <span id={`body-${ticket.id}`} className="sr-only">
          Description
        </span>
        <div className={bodyConflict ? "conflict-dock" : undefined}>
          {bodyConflict && (
            <div className="conflict-block conflict-saved">
              <p className="conflict-block-label">Saved text</p>
              <div className="markdown-preview description-document">
                {ticket.body.trim() ? (
                  <MarkdownDocument
                    source={withoutBom(ticket.body)}
                    select={select}
                    revision={revision}
                  />
                ) : (
                  <EmptyState size="hint" title="No description." />
                )}
              </div>
            </div>
          )}
          <div
            className={
              bodyConflict ? "conflict-block conflict-draft-section" : undefined
            }
          >
            {bodyConflict ? (
              <p className="conflict-block-label">Your unsaved draft</p>
            ) : null}
            {/* The heading stays above the field while you write. */}
            {editingBody && (
              <div
                key="body-label"
                className="ticket-description ticket-description-editing"
              >
                <SectionHeader
                  title="Description"
                  level={2}
                  variant="compact"
                />
              </div>
            )}
            {bodyMode !== "unopened" && (
              <div key="body-editor" hidden={!editingBody}>
                <LazyMarkdownEditor
                  value={draft.body}
                  readOnly={Boolean(blockedReason)}
                  recoveryOwner={recoveryOwner}
                  attachmentTicketReference={ticket.reference}
                  onChange={(body) => edit({ ...draft, body })}
                  onPendingChange={setEditorPending}
                  label="Description"
                  placeholder="Add a description — type / for blocks"
                  chrome="floating"
                  floatingFallback={<MarkdownDocument source={draft.body} />}
                  chromeHost={editingBody ? sessionHost : null}
                  onEscape={finishEditing}
                  autoFocus={editingBody}
                  focusRequest={bodyFocus}
                  {...(bodyCaret ? { focusLink: bodyCaret } : {})}
                />
              </div>
            )}
            {!editingBody &&
              (rendered.trim() ? (
                <Tooltip
                  content={blockedReason ?? "Edit description"}
                  shortcut="E"
                >
                  <div
                    className="description-reading"
                    ref={(element) => {
                      editButton.current = element;
                    }}
                    role="group"
                    tabIndex={0}
                    aria-label="Read description"
                    aria-keyshortcuts="E"
                    aria-disabled={Boolean(blockedReason)}
                    onKeyDown={(event) => {
                      if (
                        event.target === event.currentTarget &&
                        (event.key === "Enter" || event.key === " ")
                      ) {
                        event.preventDefault();
                        if (!blockedReason) setBodyMode("editing");
                      }
                    }}
                    onClick={(event) => {
                      if (
                        blockedReason ||
                        !event.currentTarget.contains(event.target as Node) ||
                        window.getSelection()?.toString()
                      )
                        return;
                      if (
                        event.target instanceof Element &&
                        event.target.closest("a, button, input, [role=search]")
                      )
                        return;
                      setBodyMode("editing");
                    }}
                  >
                    <div
                      ref={documentRef}
                      className={`markdown-preview description-document${bodyConflict ? " conflict-draft" : ""}`}
                      {...chatSource(
                        `${ticket.reference} · Description`,
                        { kind: "ticket", id: ticket.id },
                        {
                          link: `[${ticket.reference}](ticketd://ticket/${ticket.reference})`,
                          project: ticket.project_id,
                        },
                      )}
                    >
                      <TicketDescription
                        ticketId={ticket.id}
                        source={rendered}
                        {...(!blockedReason && {
                          editAction: (
                            <Button
                              type="button"
                              ref={visibleEditButton}
                              variant="ghost"
                              size="quiet"
                              aria-label="Edit description"
                              onClick={() => setBodyMode("editing-from-action")}
                            >
                              <DesktopIcon name="Pencil" size={14} />
                              Edit
                            </Button>
                          ),
                          onChange: (body: string) =>
                            edit({
                              ...draft,
                              body: draft.body.startsWith("\uFEFF")
                                ? `\uFEFF${body}`
                                : body,
                            }),
                        })}
                        select={select}
                        revision={revision}
                        mention={mark}
                      />
                    </div>
                  </div>
                </Tooltip>
              ) : (
                // One quiet line that becomes the editor in place (detA DS-06).
                <Tooltip
                  content={blockedReason ?? "Edit description"}
                  {...(!blockedReason && { shortcut: "E" })}
                >
                  <span
                    className="description-edit-control"
                    tabIndex={blockedReason ? 0 : undefined}
                    aria-disabled={blockedReason ? true : undefined}
                  >
                    <button
                      disabled={Boolean(blockedReason)}
                      type="button"
                      ref={(element) => {
                        editButton.current = element;
                      }}
                      className="description-add"
                      aria-keyshortcuts={blockedReason ? undefined : "E"}
                      onClick={() => setBodyMode("editing")}
                    >
                      Add a description
                      {!blockedReason && <Kbd aria-hidden="true">E</Kbd>}
                    </button>
                  </span>
                </Tooltip>
              ))}
          </div>
        </div>
      </div>
      {state === "failed" && error && (
        <div className="ticket-save-error">
          <FailureAlert size="compact" failure={error} />
        </div>
      )}
    </div>
  );
}
