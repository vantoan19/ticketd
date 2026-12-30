/**
 * Discussions on a record: the button, the panel beside the text and the marks on
 * commented passages. Writing a comment starts no Chat.
 */
import { use, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  discussions,
  type Discussion,
  type DiscussionSource,
  type NewSelection,
} from "@/lib/api/discussions";
import { agentRequests } from "@/lib/api/agent-requests";
import { ChatFeatureContext } from "@/features/chats/use-chats";
import { useVisible } from "@/lib/workspace-reads";
import { AskComposer } from "./AskComposer";
import { DiscussionIndex } from "./DiscussionIndex";
import { quotedWords } from "./row-words";
import { DiscussionPanel, type PanelView } from "./DiscussionPanel";
import { unlessSent, useKept } from "./kept";
import {
  headingOf,
  showPassage,
  useChips,
  useMarks,
  type Marked,
} from "./marks";
import { NewDiscussion } from "./NewDiscussion";
import { PassageChips } from "./PassageChips";
import type { PanelChrome, Quote } from "./PanelShell";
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

/** A new comment's passage, marked before its discussion exists. */
const unstarted = (source: DiscussionSource, anchor: NewSelection): Marked => ({
  id: "new",
  source,
  anchor,
  anchor_state: { state: "attached", occurrence: 0 },
  resolved_at: null,
  entry_count: 0,
});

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
  title: string;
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
  // A heading names a place only where there is more than one.
  const placeOf = useCallback(
    (at: DiscussionSource, passage: Marked) =>
      body && body.querySelectorAll("h1, h2, h3, h4, h5, h6").length > 1
        ? headingOf(surface.elementOf(at), passage)
        : null,
    [body, surface],
  );
  return useDiscussions({
    indexed: true,
    placeOf,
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
  title,
  placeOf,
  readOnly,
  beforeWrite,
  compact = false,
  active = true,
  onReturnToUpdate,
  onOpenTicket,
  indexed = false,
}: {
  /** Whether the source lists its discussions under its own content. */
  indexed?: boolean;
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
  /** The record's own title, which its quotes are filed under. */
  title: string;
  /** Names the part of the record a passage is in, when it has parts. */
  placeOf?: (source: DiscussionSource, passage: Marked) => string | null;
  readOnly: boolean;
  beforeWrite: () => Promise<void>;
  compact?: boolean;
  active?: boolean;
  onOpenTicket?: ((reference: string) => void) | undefined;
}) {
  const visible = useVisible();
  const [open, setOpen] = useState(false);
  // Also moves when an Agent's Chat does, so pickup is shown as it happens.
  // Skip subscribing while closed or hidden so live Chat streaming never redraws idle surfaces.
  const revision =
    source && open && active && visible ? use(ChatFeatureContext).revision : 0;
  const [draft, setDraft] = useKept(`comment:${source ? source.id : ""}`, "");
  // The words' place is kept with them.
  const [target, setTarget] = useKept<Target | null>(
    `place:comment:${source ? source.id : ""}`,
    null,
  );
  const written = draft.trim() !== "";
  const [view, setView] = useState<PanelView>(null);
  const [viewed, setViewed] = useState(source?.id);
  if (viewed !== source?.id) {
    setViewed(source?.id);
    setView(null);
  }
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
    returning: back,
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

  // The discussion on screen, when one is: the panel picks the only one by itself.
  const current =
    items.find((item) => item.id === view) ??
    (view === null && items.length === 1 ? items[0] : undefined);
  // A new selection is for a new comment, unless a discussion is waiting to move there.
  const lost =
    current?.anchor_state.state === "ambiguous" ||
    current?.anchor_state.state === "missing";

  // The last passage selected in the body stays chosen while the person types here.
  useEffect(() => {
    if (!root) return;
    const owner = root.ownerDocument;
    const read = () => {
      const now = owner.getSelection();
      if (!now?.anchorNode || !root.contains(now.anchorNode)) return;
      // Looking at a discussion's passage does not take the words' place away either.
      const showing = !!shown.current && isAt(now, shown.current);
      if (written && showing) return;
      const at = surface.sourceAt(now.anchorNode);
      const selection = at && readSelection(at.element);
      // With the panel closed, a click in the text does not take the words' place away.
      if (!selection && !open && written) return;
      setTarget(at && selection ? { source: at.source, selection } : null);
      if (selection && !showing && !lost) setView("new");
    };
    owner.addEventListener("selectionchange", read);
    return () => owner.removeEventListener("selectionchange", read);
  }, [root, surface, open, written, lost, setTarget]);

  // The words a new comment is about are marked like the commented ones.
  const starting =
    open && (view === "new" || (view === null && !items.length))
      ? target
      : null;
  const marked = useMemo<Marked[]>(
    () =>
      starting?.selection
        ? [...items, unstarted(starting.source, starting.selection)]
        : items,
    [items, starting],
  );
  useMarks(root, marked, surface.elementOf);
  const chips = useChips(root, marked, surface.elementOf, surface.inlineCounts);

  // Coming back from the Chat: the panel opens at the passage it is about.
  if (back && back !== focus) {
    setFocus(back);
    // The one asked for may be resolved.
    setResolved(true);
    setView(back);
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
    let made: string | null = null;
    const saved = await write(
      JSON.stringify(["start", on, passage, words]),
      "add the comment",
      async (requestId) => {
        made = (await discussions.start(on, passage, words, requestId))?.id;
      },
    );
    if (saved) {
      // Words typed since keep their place.
      if (!setDraft(unlessSent(words))) setTarget(null);
      setView(made);
    }
    return saved;
  };

  const ask = async (agentId: string, excluded: string[]) => {
    const words = draft.trim();
    if (!source || !words) return false;
    const on = target?.source ?? source;
    const passage = target?.selection ?? null;
    let made: string | null = null;
    const sent = await write(
      JSON.stringify(["ask", on, passage, agentId, excluded, words]),
      "send to the Agent",
      async (requestId) => {
        const request = await agentRequests.send(
          { discussionId: null, ...askOn(on), selection: passage },
          { requestId, agentId, question: words, excluded },
        );
        made = request?.discussion_id ?? null;
      },
    );
    if (sent) {
      // Words typed since keep their place.
      if (!setDraft(unlessSent(words))) setTarget(null);
      setView(made);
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
      setView("new");
      setOpen(true);
    },
    [setTarget],
  );
  const elsewhere = target && source && !sameSource(target.source, source);

  const button = source && (
    <Button
      ref={toggle}
      type="button"
      variant="ghost-foreground"
      size={compact ? "compact" : "control"}
      aria-pressed={open}
      aria-label={unresolved ? `Discussion (${count})` : "Discussion"}
      onClick={() => {
        setView(null);
        setOpen((value) => !value);
      }}
    >
      <DesktopIcon name="MessagesSquare" />
      {compact ? unresolved > 0 && count : "Discussion"}
    </Button>
  );

  const quoteOf = (item: Discussion): Quote => {
    const { anchor, anchor_state: state } = item;
    if (!anchor)
      return {
        label: title,
        text:
          item.source.kind === "ticket_update"
            ? "Whole update"
            : `Whole ${whole}`,
        plain: true,
      };
    const gone = state.state === "ambiguous" || state.state === "missing";
    return {
      label: gone
        ? "Original passage"
        : (placeOf?.(item.source, item) ?? title),
      text: anchor.original_quote,
      lost: gone,
      onShow: state.state === "attached" ? () => show(item) : undefined,
    };
  };

  const fresh = (chrome: PanelChrome) => (
    <NewDiscussion
      chrome={chrome}
      quote={
        target?.selection
          ? {
              label:
                placeOf?.(
                  target.source,
                  unstarted(target.source, target.selection),
                ) ?? title,
              text: target.selection.quote,
            }
          : {
              label: title,
              text: elsewhere ? "Whole update" : `Whole ${whole}`,
              plain: true,
            }
      }
      clear={
        target && (target.selection || elsewhere)
          ? {
              label: "Back",
              run: () => {
                setTarget(null);
                setView(null);
              },
            }
          : null
      }
      composer={(contextSlot) => (
        <AskComposer
          keptKey={`${source!.kind}:${source!.id}`}
          target={{
            discussionId: null,
            ...askOn(target?.source ?? source!),
            selection: target?.selection ?? null,
          }}
          label="New comment"
          comment="Comment"
          value={draft}
          onChange={setDraft}
          onComment={start}
          onAsk={ask}
          contextSlot={contextSlot}
          about={{ title, text: target?.selection?.quote }}
        />
      )}
    />
  );

  const panel = source && open && (
    <DiscussionPanel
      groups={[{ label: `On the ${whole}`, items }]}
      words={quotedWords}
      view={view}
      onView={setView}
      // Unsent words on a passage need a way back to their box.
      indexed={indexed && !(written && target)}
      active={active}
      failure={failure}
      onRetry={reload}
      resolved={resolved}
      onResolved={setResolved}
      more={next === null ? undefined : loadMore}
      onClose={close}
      fresh={readOnly ? null : fresh}
      thread={(item, chrome) => (
        <Thread
          discussion={item}
          chrome={chrome}
          readOnly={readOnly}
          selection={
            target && sameSource(target.source, item.source)
              ? target.selection
              : null
          }
          whole={whole}
          quote={quoteOf(item)}
          title={title}
          reloadKey={`${threadKey}:${revision}`}
          write={write}
          onResolved={() => {
            setResolved(true);
            setView(item.id);
          }}
          onSaved={reload}
          onOpenTicket={onOpenTicket}
        />
      )}
    />
  );

  const openItem = (item: Discussion) => {
    setOpen(true);
    setView(item.id);
    show(item);
  };
  const index = source && indexed && (items.length > 0 || open) && (
    <DiscussionIndex
      items={items}
      words={quotedWords}
      whole={whole}
      onOpen={openItem}
      onWhole={() => {
        setTarget(null);
        setView("new");
        setOpen(true);
      }}
      footer={
        <>
          {next !== null && (
            <Button
              type="button"
              variant="ghost"
              size="control"
              onClick={loadMore}
            >
              Show more
            </Button>
          )}
          <Button
            type="button"
            variant="ghost"
            size="control"
            aria-pressed={resolved}
            onClick={() => setResolved(!resolved)}
          >
            Show resolved
          </Button>
        </>
      }
    />
  );
  const marks = (
    <PassageChips
      root={root}
      chips={chips}
      inline={surface.inlineCounts ?? false}
      onOpen={(id) => {
        const item = items.find((candidate) => candidate.id === id);
        if (item) openItem(item);
      }}
    />
  );

  /** The discussion on the whole record, or the box that starts it. */
  const onWhole = items.find(
    (item) =>
      !item.anchor &&
      !item.resolved_at &&
      !!source &&
      sameSource(item.source, source),
  );
  const openWhole = () => {
    if (onWhole) return openItem(onWhole);
    setTarget(null);
    setView("new");
    setOpen(true);
  };

  return {
    button,
    panel,
    index,
    marks,
    comment,
    openWhole: source && (!readOnly || onWhole) ? openWhole : null,
  };
}
