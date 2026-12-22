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
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { showPassage, useMarks } from "./marks";
import { readSelection } from "./passage";
import { Composer, Thread } from "./Thread";
import { sameSource, type Surface, type Target } from "./surface";
import "./discussions.css";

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
}: {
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
}) {
  const changes = useWorkspaceChange();
  const [open, setOpen] = useState(false);
  const [resolved, setResolved] = useState(false);
  const [items, setItems] = useState<Discussion[]>([]);
  const [next, setNext] = useState<number | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [version, setVersion] = useState(0);
  const [target, setTarget] = useState<Target | null>(null);
  const [draft, setDraft] = useState("");
  const request = useRef<{ key: string; id: string } | null>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  const reload = useCallback(() => setVersion((value) => value + 1), []);

  useEffect(() => {
    if (!source) return;
    let stale = false;
    discussions.list(source, resolved).then(
      (page) => {
        if (stale) return;
        setItems(page.discussions);
        setNext(page.next_offset);
        setFailure(null);
      },
      (reason: unknown) => {
        if (!stale) setFailure(describeFailure(reason, "load the comments"));
      },
    );
    return () => {
      stale = true;
    };
  }, [source, resolved, reloadKey, changes, version]);

  // The last passage selected in the body stays chosen while the person types here.
  useEffect(() => {
    if (!root) return;
    const owner = root.ownerDocument;
    const read = () => {
      const now = owner.getSelection();
      if (!now?.anchorNode || !root.contains(now.anchorNode)) return;
      const at = surface.sourceAt(now.anchorNode);
      const selection = at && readSelection(at.element);
      setTarget(at && selection ? { source: at.source, selection } : null);
    };
    owner.addEventListener("selectionchange", read);
    return () => owner.removeEventListener("selectionchange", read);
  }, [root, surface]);

  useMarks(root, items, surface.elementOf);

  /** Runs one write. A retry of the same words reuses its request ID. */
  const write = async (
    key: string,
    action: string,
    run: (requestId: string) => Promise<unknown>,
  ) => {
    if (request.current?.key !== key)
      request.current = { key, id: crypto.randomUUID() };
    try {
      await beforeWrite();
      await run(request.current.id);
      request.current = null;
      setFailure(null);
      reload();
      return true;
    } catch (reason) {
      setFailure(describeFailure(reason, action, { readable: true }));
      return false;
    }
  };

  const loadMore = async () => {
    if (!source || next === null) return;
    try {
      const page = await discussions.list(source, resolved, next);
      setItems((current) => [...current, ...page.discussions]);
      setNext(page.next_offset);
    } catch (reason) {
      setFailure(describeFailure(reason, "load the comments"));
    }
  };

  const start = async () => {
    const words = draft.trim();
    if (!source || !words) return;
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
  };

  const close = () => {
    setOpen(false);
    toggle.current?.focus();
  };
  const unresolved = items.filter((item) => !item.resolved_at).length;
  const count = next === null ? String(unresolved) : `${unresolved}+`;

  /** Opens the panel to comment on another source in view, such as an update. */
  const comment = useCallback((on: DiscussionSource) => {
    setTarget({ source: on, selection: null });
    setOpen(true);
  }, []);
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
        <Composer
          label="New comment"
          submit="Comment"
          value={draft}
          onChange={setDraft}
          onSubmit={start}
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
        </Composer>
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
            reloadKey={`${changes}:${version}`}
            write={write}
            onShow={() => showPassage(surface.elementOf(item.source), item)}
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
