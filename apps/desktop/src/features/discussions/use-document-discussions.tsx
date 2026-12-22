/**
 * Discussions on a Document: the bar button, the panel beside the text and the marks on
 * commented passages. Writing a comment starts no Chat.
 */
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { MessageSquare, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import {
  discussions,
  type Discussion,
  type NewSelection,
} from "@/lib/api/discussions";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWorkspaceChange } from "@/lib/workspace-change";
import {
  onDiscussionRequest,
  pendingDiscussionRequest,
  takeDiscussionRequest,
} from "./focus";
import { agentRequests } from "@/lib/api/agent-requests";
import { useChatFeature } from "@/features/chats/use-chats";
import { AskComposer } from "./AskComposer";
import { useKept } from "./kept";
import { showPassage, useMarks } from "./marks";
import { readSelection } from "./passage";
import { returned, useReturnedDiscussion } from "./return-to";
import { Thread } from "./Thread";
import "./discussions.css";

export function useDocumentDiscussions({
  documentId,
  reloadKey,
  body,
  readOnly,
  beforeWrite,
  compact = false,
  onOpenTicket,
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
  onOpenTicket?: ((reference: string) => void) | undefined;
}) {
  const changes = useWorkspaceChange();
  const requested = useSyncExternalStore(
    onDiscussionRequest,
    pendingDiscussionRequest,
  );
  // Also moves when an Agent's Chat does, so pickup is shown as it happens.
  const { revision } = useChatFeature();
  const [open, setOpen] = useState(false);
  const [resolved, setResolved] = useState(false);
  const [focus, setFocus] = useState<string | null>(null);
  if (requested && requested.documentId === documentId) {
    setFocus(requested.discussionId);
    setOpen(true);
    // The one asked for may be resolved.
    setResolved(true);
  }
  useEffect(() => {
    if (requested && requested.documentId === documentId)
      takeDiscussionRequest();
  }, [requested, documentId]);
  const [items, setItems] = useState<Discussion[]>([]);
  const [next, setNext] = useState<number | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [version, setVersion] = useState(0);
  const [selection, setSelection] = useState<NewSelection | null>(null);
  const [draft, setDraft] = useKept(`comment:${documentId}`, "");
  const back = useReturnedDiscussion(documentId);
  const request = useRef<{ key: string; id: string } | null>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  const reload = useCallback(() => setVersion((value) => value + 1), []);

  useEffect(() => {
    if (!documentId) return;
    let stale = false;
    discussions.list(documentId, resolved).then(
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
  }, [documentId, resolved, reloadKey, changes, version]);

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

  // Coming back from the Chat: the panel opens at the passage it is about.
  if (back && !open) setOpen(true);
  useEffect(() => {
    const item = items.find((candidate) => candidate.id === back);
    if (!item || !body) return;
    showPassage(body, item);
    returned();
  }, [back, items, body]);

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
      // A send can be saved and then fail to start; show where it stands.
      reload();
      return false;
    }
  };

  const loadMore = async () => {
    if (!documentId || next === null) return;
    try {
      const page = await discussions.list(documentId, resolved, next);
      setItems((current) => [...current, ...page.discussions]);
      setNext(page.next_offset);
    } catch (reason) {
      setFailure(describeFailure(reason, "load the comments"));
    }
  };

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

  const ask = async (agentId: string, excluded: string[]) => {
    const words = draft.trim();
    if (!documentId || !words) return false;
    const passage = selection;
    const sent = await write(
      JSON.stringify(["ask", passage, agentId, excluded, words]),
      "send to the Agent",
      (requestId) =>
        agentRequests.send(
          { discussionId: null, documentId, selection: passage },
          { requestId, agentId, question: words, excluded },
        ),
    );
    if (sent) {
      setDraft("");
      setSelection(null);
    }
    return sent;
  };

  const close = () => {
    setFocus(null);
    setOpen(false);
    toggle.current?.focus();
  };
  const unresolved = items.filter((item) => !item.resolved_at).length;
  const count = next === null ? String(unresolved) : `${unresolved}+`;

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
        <AskComposer
          keptKey={`document:${documentId}`}
          target={{ discussionId: null, documentId, selection }}
          label="New comment"
          comment="Comment"
          value={draft}
          onChange={setDraft}
          onComment={start}
          onAsk={ask}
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
        </AskComposer>
      )}
      <ul className="document-discussions-list">
        {items.map((item) => (
          <Thread
            key={item.id}
            discussion={item}
            readOnly={readOnly}
            selection={selection}
            reloadKey={`${changes}:${version}:${revision}`}
            write={write}
            onShow={() => showPassage(body, item)}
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

  return { button, panel };
}
