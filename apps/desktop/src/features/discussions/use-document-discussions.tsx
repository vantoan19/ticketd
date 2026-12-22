/**
 * Discussions on a Document: the bar button, the panel beside the text and the marks on
 * commented passages. Writing a comment starts no Chat.
 */
import { useEffect, useRef, useState } from "react";
import { MessageSquare, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { discussions, type NewSelection } from "@/lib/api/discussions";
import { showPassage, useMarks } from "./marks";
import { readSelection } from "./passage";
import { useDiscussionList } from "./use-discussion-list";
import { Composer, Thread } from "./Thread";
import "./discussions.css";

export function useDocumentDiscussions({
  documentId,
  reloadKey,
  body,
  readOnly,
  beforeWrite,
  compact = false,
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
  const [open, setOpen] = useState(false);
  const [selection, setSelection] = useState<NewSelection | null>(null);
  const [draft, setDraft] = useState("");
  const toggle = useRef<HTMLButtonElement>(null);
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
    sourceId: documentId,
    load: discussions.list,
    reloadKey,
    beforeWrite,
  });

  // The last passage selected in the body stays chosen while the person types here.
  useEffect(() => {
    if (!body) return;
    const owner = body.ownerDocument;
    const read = () => {
      const now = owner.getSelection();
      if (!now?.anchorNode || !body.contains(now.anchorNode)) return;
      setSelection(readSelection(body));
    };
    owner.addEventListener("selectionchange", read);
    return () => owner.removeEventListener("selectionchange", read);
  }, [body]);

  useMarks(body, items);

  const start = async () => {
    const words = draft.trim();
    if (!documentId || !words) return;
    const passage = selection;
    const saved = await write(
      JSON.stringify(["start", passage, words]),
      "add the comment",
      (requestId) => discussions.start(documentId, passage, words, requestId),
    );
    if (saved) {
      setDraft("");
      setSelection(null);
    }
  };

  const close = () => {
    setOpen(false);
    toggle.current?.focus();
  };
  const button = documentId && (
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

  const panel = documentId && open && (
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
            selection
              ? "Comment on this passage"
              : "Comment on the Document, or select text first"
          }
        >
          {selection && (
            <div className="document-discussions-target">
              <q>{selection.quote}</q>
              <IconButton
                label="Comment on the whole Document instead"
                size="icon-compact"
                onClick={() => setSelection(null)}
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
            selection={selection}
            reloadKey={threadKey}
            write={write}
            onShow={() => showPassage(body, item)}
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

  return { button, panel };
}
