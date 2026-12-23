/**
 * Discussions on a record: the button, the panel beside the text and the marks on
 * commented passages. Writing a comment starts no Chat.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { MessageSquare, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import {
  discussions,
  type Discussion,
  type DiscussionSource,
} from "@/lib/api/discussions";
import { agentRequests } from "@/lib/api/agent-requests";
import { useChatFeature } from "@/features/chats/use-chats";
import { AskComposer } from "./AskComposer";
import { useKept } from "./kept";
import { showPassage, useMarks } from "./marks";
import { readSelection } from "./passage";
import { returned, useReturnedDiscussion } from "./return-to";
import { useDiscussionList } from "./use-discussion-list";
import { Thread } from "./Thread";
import {
  askOn,
  recordOf,
  sameSource,
  type Surface,
  type Target,
} from "./surface";
import "./discussions.css";

function isAt(selection: Selection, range: Range) {
  const now = selection.rangeCount ? selection.getRangeAt(0) : null;
  return (
    now?.startContainer === range.startContainer &&
    now.startOffset === range.startOffset &&
    now.endContainer === range.endContainer &&
    now.endOffset === range.endOffset
  );
}

export function useDocumentDiscussions({
  documentId,
  body,
  ...options
}: {
  /** Null while there is nothing to discuss, such as a Document not yet saved. */
  documentId: string | null;
  /** Changes when the stored Document does, so passages are looked for again. */
  reloadKey: string;
  body: HTMLElement | null;
  readOnly: boolean;
  /** Saves what is on screen, so a selection can be found in the stored text. */
  beforeWrite: () => Promise<void>;
  compact?: boolean;
  /** False while the Document is kept mounted out of view. */
  active?: boolean;
  onOpenTicket?: ((reference: string) => void) | undefined;
}) {
  const source = useMemo<DiscussionSource | null>(
    () => (documentId ? { kind: "document", id: documentId } : null),
    [documentId],
  );
  const surface = useMemo<Surface>(
    () => ({
      sourceAt: (node) =>
        source && body?.contains(node) ? { source, element: body } : null,
      elementOf: () => body,
    }),
    [source, body],
  );
  return useDiscussions({
    ...options,
    source,
    root: body,
    surface,
    whole: "Document",
  });
}

export function useDiscussions({
  source,
  reloadKey,
  root,
  surface,
  whole,
  readOnly,
  beforeWrite,
  compact = false,
  active = true,
  onReturnToUpdate,
  onOpenTicket,
}: {
  /** Brings an update into view when a return from Chat leads to it. */
  onReturnToUpdate?: ((activityId: string) => void) | undefined;
  /** The record whose discussions are listed and commented on. */
  source: DiscussionSource | null;
  reloadKey: string;
  /** Holds every text a passage can be selected in. */
  root: HTMLElement | null;
  surface: Surface;
  /** What a discussion on no passage is on, such as "Document". */
  whole: string;
  readOnly: boolean;
  beforeWrite: () => Promise<void>;
  compact?: boolean;
  active?: boolean;
  onOpenTicket?: ((reference: string) => void) | undefined;
}) {
  // Also moves when an Agent's Chat does, so pickup is shown as it happens.
  const { revision } = useChatFeature();
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useKept(`comment:${source ? source.id : ""}`, "");
  // The words' place is kept with them.
  const [target, setTarget] = useKept<Target | null>(
    `place:comment:${source ? source.id : ""}`,
    null,
  );
  const written = draft.trim() !== "";
  const back = useReturnedDiscussion(source ? recordOf(source) : null);
  const [focus, setFocus] = useState<string | null>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  // Only called while there is a source.
  const load = useCallback(
    (_id: string, includeResolved: boolean, ...offset: [number?]) =>
      discussions.list(source!, includeResolved, ...offset),
    [source],
  );
  const {
    items,
    next,
    failure,
    resolved,
    setResolved,
    reload,
    reloadKey: threadKey,
    write,
    loadMore,
    unresolved,
    count,
  } = useDiscussionList({
    sourceId: source?.id ?? null,
    load,
    reloadKey,
    beforeWrite,
    onScreen: open && active,
  });

  // Where showing a discussion last left the selection.
  const shown = useRef<Range | null>(null);
  const show = useCallback(
    (item: Discussion) => {
      showPassage(surface.elementOf(item.source), item);
      const now = root?.ownerDocument.getSelection();
      shown.current = now?.rangeCount ? now.getRangeAt(0).cloneRange() : null;
    },
    [root, surface],
  );

  // The last passage selected in the body stays chosen while the person types here.
  useEffect(() => {
    if (!root) return;
    const owner = root.ownerDocument;
    const read = () => {
      const now = owner.getSelection();
      if (!now?.anchorNode || !root.contains(now.anchorNode)) return;
      // Looking at a discussion's passage does not take the words' place away either.
      if (written && shown.current && isAt(now, shown.current)) return;
      const at = surface.sourceAt(now.anchorNode);
      const selection = at && readSelection(at.element);
      // With the panel closed, a click in the text does not take the words' place away.
      if (!selection && !open && written) return;
      setTarget(at && selection ? { source: at.source, selection } : null);
    };
    owner.addEventListener("selectionchange", read);
    return () => owner.removeEventListener("selectionchange", read);
  }, [root, surface, open, written, setTarget]);

  useMarks(root, items, surface.elementOf);

  // Coming back from the Chat: the panel opens at the passage it is about.
  if (back && back !== focus) {
    setFocus(back);
    // The one asked for may be resolved.
    setResolved(true);
  }
  if (back && !open) setOpen(true);
  useEffect(() => {
    const item = items.find((candidate) => candidate.id === back);
    if (!item || !root) return;
    if (item.source.kind === "ticket_update")
      onReturnToUpdate?.(
        item.source.id.slice(recordOf(item.source).length + 1),
      );
    show(item);
    returned();
  }, [back, items, root, show, onReturnToUpdate]);

  const start = async () => {
    const words = draft.trim();
    if (!source || !words) return false;
    const on = target?.source ?? source;
    const passage = target?.selection ?? null;
    const saved = await write(
      JSON.stringify(["start", on, passage, words]),
      "add the comment",
      (requestId) => discussions.start(on, passage, words, requestId),
    );
    if (saved) {
      setDraft("");
      setTarget(null);
    }
    return saved;
  };

  const ask = async (agentId: string, excluded: string[]) => {
    const words = draft.trim();
    if (!source || !words) return false;
    const on = target?.source ?? source;
    const passage = target?.selection ?? null;
    const sent = await write(
      JSON.stringify(["ask", on, passage, agentId, excluded, words]),
      "send to the Agent",
      (requestId) =>
        agentRequests.send(
          { discussionId: null, ...askOn(on), selection: passage },
          { requestId, agentId, question: words, excluded },
        ),
    );
    if (sent) {
      setDraft("");
      setTarget(null);
    }
    return sent;
  };

  const close = () => {
    setFocus(null);
    setOpen(false);
    toggle.current?.focus();
  };
  /** Opens the panel to comment on another source in view, such as an update. */
  const comment = useCallback(
    (on: DiscussionSource) => {
      setTarget({ source: on, selection: null });
      setOpen(true);
    },
    [setTarget],
  );
  const elsewhere = target && source && !sameSource(target.source, source);

  const button = source && (
    <Button
      ref={toggle}
      type="button"
      variant="ghost"
      size={compact ? "compact" : "sm"}
      aria-pressed={open}
      aria-label={unresolved ? `Comments (${count})` : "Comments"}
      onClick={() => setOpen((value) => !value)}
    >
      <MessageSquare aria-hidden="true" />
      {unresolved > 0 && count}
    </Button>
  );

  const panel = source && open && (
    <aside
      className="document-discussions"
      aria-label="Comments"
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.preventDefault();
        event.stopPropagation();
        close();
      }}
    >
      <header className="document-discussions-head">
        <h2>Comments</h2>
        <Button
          type="button"
          variant="ghost"
          size="compact"
          aria-pressed={resolved}
          onClick={() => setResolved((value) => !value)}
        >
          Show resolved
        </Button>
        <IconButton label="Close comments" size="icon-compact" onClick={close}>
          <X />
        </IconButton>
      </header>
      {failure && (
        <FailureAlert size="compact" failure={failure} onRetry={reload} />
      )}
      {!readOnly && (
        <AskComposer
          keptKey={`${source.kind}:${source.id}`}
          target={{
            discussionId: null,
            ...askOn(target?.source ?? source),
            selection: target?.selection ?? null,
          }}
          label="New comment"
          comment="Comment"
          value={draft}
          onChange={setDraft}
          onComment={start}
          onAsk={ask}
          placeholder={
            target?.selection
              ? "Comment on this passage"
              : elsewhere
                ? "Comment on this update"
                : `Comment on the ${whole}, or select text first`
          }
        >
          {target && (target.selection || elsewhere) && (
            <div className="document-discussions-target">
              {target.selection ? (
                <q>{target.selection.quote}</q>
              ) : (
                <span>On an update</span>
              )}
              <IconButton
                label={
                  whole === "Document"
                    ? "Comment on the whole Document instead"
                    : `Comment on the ${whole} instead`
                }
                size="icon-compact"
                onClick={() => setTarget(null)}
              >
                <X />
              </IconButton>
            </div>
          )}
        </AskComposer>
      )}
      <ul className="document-discussions-list">
        {items.map((item) => (
          <Thread
            key={item.id}
            discussion={item}
            readOnly={readOnly}
            selection={
              target && sameSource(target.source, item.source)
                ? target.selection
                : null
            }
            whole={whole}
            reloadKey={`${threadKey}:${revision}`}
            write={write}
            onShow={() => show(item)}
            focused={item.id === focus}
            onSaved={reload}
            onOpenTicket={onOpenTicket}
          />
        ))}
      </ul>
      {next !== null && (
        <Button type="button" variant="ghost" size="compact" onClick={loadMore}>
          Show more
        </Button>
      )}
    </aside>
  );

  return { button, panel, comment };
}
