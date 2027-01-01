import {
  Fragment,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { Plus, RefreshCw, X } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import {
  highlightedCode,
  useSyntaxHighlighting,
} from "@/features/markdown/use-syntax-highlighting";
import { attachQuietScroll } from "@/features/tickets/detail-scroll";
import { plural } from "@/lib/format";
import { useChatClient, type ChatClient, type ChatFileDiff } from "./client";
import {
  addReviewComment,
  removeReviewComment,
  useDiffReviewComments,
  type DiffReviewComment,
  type DiffReviewSide,
} from "./diff-review-drafts";
import { addQuote } from "./quotes";
import "./diff-review.css";

const prefix = { context: " ", add: "+", remove: "-" } as const;
const languages = new Map([
  ["ts", "typescript"],
  ["tsx", "typescript"],
  ["js", "javascript"],
  ["jsx", "javascript"],
  ["mjs", "javascript"],
  ["cjs", "javascript"],
  ["rs", "rust"],
  ["py", "python"],
  ["md", "markdown"],
  ["sh", "bash"],
  ["html", "xml"],
  ["svg", "xml"],
]);

export function languageOf(path: string) {
  const extension =
    path.split(/[/\\]/).at(-1)?.split(".").at(-1)?.toLowerCase() ?? "";
  return languages.get(extension) ?? extension;
}

type OpenDraft = {
  line: number;
  side: DiffReviewSide;
  lineText: string;
  hunkKey: string;
  body: string;
};

// The Tabs panel unmounts its stages when returning to a one-pane Chat.
const typedDraftsByClient = new WeakMap<ChatClient, Map<string, OpenDraft>>();

function lineLocationLabel(line: number, side: DiffReviewSide) {
  return `Line ${line} (${side === "old" ? "removed" : "new"})`;
}

function DiffCommentDraftForm({
  chatId,
  path,
  openDraft,
  draftInputRef,
  onMirrorBody,
  onCommit,
  onDismiss,
  onQuote,
}: {
  chatId: string;
  path: string;
  openDraft: OpenDraft;
  draftInputRef: RefObject<HTMLTextAreaElement | null>;
  onMirrorBody: (value: string) => void;
  onCommit: (body: string) => void;
  onDismiss: () => void;
  onQuote: () => void;
}) {
  const [body, setBody] = useState(openDraft.body);
  const [trackedDraft, setTrackedDraft] = useState(openDraft);
  if (trackedDraft !== openDraft) {
    setTrackedDraft(openDraft);
    setBody(openDraft.body);
  }
  const draftInputLabel =
    openDraft.side === "old"
      ? `Review comment for line ${openDraft.line} (removed)`
      : `Review comment for line ${openDraft.line}`;

  return (
    <form
      className="diff-comment-draft"
      onSubmit={(event) => {
        event.preventDefault();
        onCommit(body);
      }}
      onKeyDown={(event) => {
        if (event.key === "Escape" && !event.nativeEvent.isComposing) {
          event.preventDefault();
          event.stopPropagation();
          event.nativeEvent.stopPropagation();
          onDismiss();
        }
      }}
    >
      <div className="diff-comment-draft-head">
        <span>{lineLocationLabel(openDraft.line, openDraft.side)}</span>
      </div>
      <div className="diff-comment-draft-body">
        <textarea
          ref={draftInputRef}
          className="diff-comment-draft-input"
          rows={2}
          aria-label={draftInputLabel}
          placeholder="Write a review comment…"
          value={body}
          onChange={(event) => {
            const next = event.target.value;
            setBody(next);
            onMirrorBody(next);
          }}
          onKeyDown={(event) => {
            if (
              event.key === "Enter" &&
              (event.metaKey || event.ctrlKey) &&
              !event.nativeEvent.isComposing
            ) {
              event.preventDefault();
              onCommit(body);
            }
          }}
        />
      </div>
      <div className="diff-comment-draft-footer">
        <Button
          type="button"
          variant="ghost"
          size="compact"
          onClick={() => {
            addQuote(chatId, {
              source: `${path}:${openDraft.line}`,
              text: openDraft.lineText,
              record: null,
            });
            onQuote();
          }}
        >
          Quote in composer
        </Button>
        <div className="diff-comment-draft-actions">
          <Button
            type="button"
            variant="ghost"
            size="compact"
            onClick={onDismiss}
          >
            Cancel
          </Button>
          <Button
            type="submit"
            variant="default"
            size="compact"
            disabled={!body.trim()}
          >
            Add comment
          </Button>
        </div>
      </div>
    </form>
  );
}

function DiffLineAnnotations({
  chatId,
  path,
  displayLine,
  lineComments,
  lineText,
  openDraft,
  draftInputRef,
  onMirrorBody,
  onCommit,
  onDismiss,
  onQuote,
}: {
  chatId: string;
  path: string;
  displayLine: number | undefined;
  lineComments: readonly DiffReviewComment[] | undefined;
  /** What the line says now. */
  lineText: string;
  openDraft: OpenDraft | null;
  draftInputRef: RefObject<HTMLTextAreaElement | null>;
  onMirrorBody: (value: string) => void;
  onCommit: (body: string) => void;
  onDismiss: () => void;
  onQuote: () => void;
}) {
  if ((!lineComments || lineComments.length === 0) && !openDraft) return null;

  return (
    <div className="diff-line-slot">
      {lineComments && lineComments.length > 0 && (
        <div
          className="diff-review-thread"
          role="group"
          aria-label={`Review comments on line ${displayLine}`}
        >
          {lineComments.map((comment) => (
            <div key={comment.id} className="diff-review-comment">
              <div className="diff-review-comment-head">
                <span className="diff-review-meta">
                  Line {comment.line}
                  {comment.side === "old" && " (removed)"}
                </span>
                <IconButton
                  type="button"
                  variant="ghost"
                  size="icon-compact"
                  label={
                    comment.side === "old"
                      ? `Remove review comment on line ${comment.line} (removed)`
                      : `Remove review comment on line ${comment.line}`
                  }
                  onClick={() => removeReviewComment(chatId, comment.id)}
                >
                  <X aria-hidden />
                </IconButton>
              </div>
              {comment.lineText !== lineText && (
                <>
                  <p className="diff-review-moved">
                    <RefreshCw size={14} aria-hidden />
                    This line changed after you wrote this. It was
                  </p>
                  <code className="diff-review-was">{comment.lineText}</code>
                </>
              )}
              <p className="diff-review-body">{comment.body}</p>
            </div>
          ))}
        </div>
      )}
      {openDraft && (
        <DiffCommentDraftForm
          chatId={chatId}
          path={path}
          openDraft={openDraft}
          draftInputRef={draftInputRef}
          onMirrorBody={onMirrorBody}
          onCommit={onCommit}
          onDismiss={onDismiss}
          onQuote={onQuote}
        />
      )}
    </div>
  );
}

/** Lines left out before a hunk: from the start of the file, or from the hunk before it. */
function unchangedBefore(hunks: ChatFileDiff["hunks"], index: number) {
  const hunk = hunks[index];
  const previous = hunks[index - 1];
  // A hunk that only adds names the line before it.
  const start = (at: NonNullable<typeof hunk>) =>
    at.old_count > 0 ? at.old_start : at.old_start + 1;
  if (!hunk) return 0;
  const from = previous ? start(previous) + previous.old_count : 1;
  return Math.max(0, start(hunk) - from);
}

/** The host computed the patch. Display its exact lines; one row counts the lines between hunks. */
export function InlineDiffView({
  diff,
  chatId,
  canReview = true,
  showFileHeaders = true,
  variant,
  targetLine,
  jumpId,
}: {
  diff: ChatFileDiff;
  chatId?: string | undefined;
  canReview?: boolean | undefined;
  showFileHeaders?: boolean;
  variant?: "chat";
  targetLine?: number | undefined;
  jumpId?: number | undefined;
}) {
  const client = useChatClient();
  const reviewEnabled = Boolean(chatId) && canReview;
  const containerRef = useRef<HTMLDivElement>(null);
  const attachScroller = useCallback((element: HTMLDivElement | null) => {
    containerRef.current = element;
    if (!element) return;
    const detachQuietScroll = attachQuietScroll(element);
    return () => {
      detachQuietScroll();
      containerRef.current = null;
    };
  }, []);
  const draftInputRef = useRef<HTMLTextAreaElement>(null);
  const gutterRefs = useRef(new Map<string, HTMLButtonElement>());
  const scopeKey = `${chatId ?? ""}\0${diff.path}`;
  const [draft, setDraft] = useState(
    () => typedDraftsByClient.get(client)?.get(scopeKey) ?? null,
  );
  const [trackedScope, setTrackedScope] = useState({ client, scopeKey });
  if (trackedScope.client !== client || trackedScope.scopeKey !== scopeKey) {
    setTrackedScope({ client, scopeKey });
    setDraft(typedDraftsByClient.get(client)?.get(scopeKey) ?? null);
  }

  const comments = useDiffReviewComments(reviewEnabled ? chatId : undefined);
  const commentsByLine = useMemo(() => {
    if (!reviewEnabled || comments.length === 0) return null;
    const map = new Map<string, DiffReviewComment[]>();
    for (const comment of comments) {
      if (comment.path !== diff.path) continue;
      const key = `${comment.side}:${comment.line}`;
      const bucket = map.get(key);
      if (bucket) bucket.push(comment);
      else map.set(key, [comment]);
    }
    return map.size > 0 ? map : null;
  }, [comments, diff.path, reviewEnabled]);

  const language = languageOf(diff.path);
  const highlighter = useSyntaxHighlighting(
    !diff.binary && !!diff.hunks.length,
  );
  const tokens = useMemo(() => {
    // Match the shared code-block limit across the patch, including its line breaks.
    const size = diff.hunks.reduce(
      (total, hunk) =>
        total +
        hunk.lines.reduce((count, line) => count + line.text.length + 1, 0),
      0,
    );
    if (!highlighter?.registered(language) || size > 50_000) return null;
    return diff.hunks.map((hunk) =>
      hunk.lines.map((line) =>
        highlightedCode(highlighter, language, line.text),
      ),
    );
  }, [diff.hunks, highlighter, language]);
  const numberedHunks = useMemo(() => {
    const mapped = diff.hunks.map((hunk) => {
      let oldCursor = hunk.old_start;
      let newCursor = hunk.new_start;
      return hunk.lines.map((line) => {
        const oldLine = line.kind !== "add" ? oldCursor++ : undefined;
        const newLine = line.kind !== "remove" ? newCursor++ : undefined;
        const displayLine = line.kind === "remove" ? oldLine : newLine;
        const side: DiffReviewSide = line.kind === "remove" ? "old" : "new";
        return { line, oldLine, newLine, displayLine, side };
      });
    });
    let match: { hunk: number; line: number } | undefined;
    if (targetLine !== undefined) {
      // Prefer the new-file line on context/add lines; fall back to removed old-file lines.
      outerNew: for (let h = 0; h < mapped.length; h++) {
        const rows = mapped[h] ?? [];
        for (let l = 0; l < rows.length; l++) {
          const row = rows[l];
          if (row && row.line.kind !== "remove" && row.newLine === targetLine) {
            match = { hunk: h, line: l };
            break outerNew;
          }
        }
      }
      if (!match) {
        outerOld: for (let h = 0; h < mapped.length; h++) {
          const rows = mapped[h] ?? [];
          for (let l = 0; l < rows.length; l++) {
            const row = rows[l];
            if (row && row.oldLine === targetLine) {
              match = { hunk: h, line: l };
              break outerOld;
            }
          }
        }
      }
    }
    return { mapped, match };
  }, [diff.hunks, targetLine]);
  useEffect(() => {
    if (targetLine === undefined) return;
    const el =
      containerRef.current?.querySelector<HTMLElement>("[data-target-line]");
    el?.scrollIntoView?.({ block: "center" });
  }, [diff, targetLine, jumpId]);

  const hunkKeys = useMemo(
    () => diff.hunks.map((hunk) => JSON.stringify(hunk)),
    [diff.hunks],
  );
  const draftSide = draft?.side;
  const draftLine = draft?.line;
  const draftLineText = draft?.lineText;
  const draftHunkKey = draft?.hunkKey;
  // A shifted duplicate can have the original line's text and coordinates.
  const draftHunkIndex = useMemo(
    () =>
      reviewEnabled &&
      !diff.binary &&
      !diff.baseline_missing &&
      draftSide !== undefined &&
      draftLine !== undefined &&
      draftLineText !== undefined &&
      draftHunkKey !== undefined
        ? numberedHunks.mapped.findIndex(
            (rows, index) =>
              rows.some(
                ({ side, displayLine, line }) =>
                  side === draftSide &&
                  displayLine === draftLine &&
                  line.text === draftLineText,
              ) && hunkKeys[index] === draftHunkKey,
          )
        : -1,
    [
      diff.baseline_missing,
      diff.binary,
      draftHunkKey,
      draftLine,
      draftLineText,
      draftSide,
      hunkKeys,
      numberedHunks.mapped,
      reviewEnabled,
    ],
  );
  const openDraftKey =
    draft && draftHunkIndex >= 0 ? `${draft.side}:${draft.line}` : null;
  useLayoutEffect(() => {
    if (!openDraftKey) return;
    draftInputRef.current?.focus({ preventScroll: true });
  }, [openDraftKey]);

  useEffect(() => {
    if (!openDraftKey) return;
    const inspectorRoot = containerRef.current?.closest(".chat-inspector");
    if (!inspectorRoot) return;
    const onInspectorEscape = (event: Event) => {
      if (event.defaultPrevented) return;
      if (containerRef.current?.closest("[hidden], [inert]")) return;
      event.preventDefault();
      typedDraftsByClient.get(client)?.delete(scopeKey);
      setDraft(null);
      gutterRefs.current.get(openDraftKey)?.focus({ preventScroll: true });
    };
    inspectorRoot.addEventListener(
      "ticketd:inspector-escape",
      onInspectorEscape,
    );
    return () => {
      inspectorRoot.removeEventListener(
        "ticketd:inspector-escape",
        onInspectorEscape,
      );
    };
  }, [client, openDraftKey, scopeKey]);

  const dismissDraft = () => {
    typedDraftsByClient.get(client)?.delete(scopeKey);
    setDraft(null);
    if (openDraftKey) {
      gutterRefs.current.get(openDraftKey)?.focus({ preventScroll: true });
    } else {
      containerRef.current?.focus({ preventScroll: true });
    }
  };

  const mirrorDraftBody = (body: string) => {
    if (!draft) return;
    const drafts = typedDraftsByClient.get(client);
    if (!body) {
      drafts?.delete(scopeKey);
      return;
    }
    const next = { ...draft, body };
    if (drafts) drafts.set(scopeKey, next);
    else typedDraftsByClient.set(client, new Map([[scopeKey, next]]));
  };

  const commitDraft = (rawBody: string) => {
    if (!chatId || !draft) return;
    const body = rawBody.trim();
    if (!body) return;
    addReviewComment(chatId, {
      path: diff.path,
      line: draft.line,
      side: draft.side,
      lineText: draft.lineText,
      body,
    });
    dismissDraft();
  };

  const storedDraftBody = draft
    ? (typedDraftsByClient.get(client)?.get(scopeKey)?.body ?? "")
    : "";
  const detachedDraft = reviewEnabled && !openDraftKey && storedDraftBody && (
    <div className="diff-comment-draft m-3">
      <p className="diff-comment-draft-head">
        The original line changed. Copy your unsent comment to reuse it.
      </p>
      <div className="diff-comment-draft-body">
        <textarea
          ref={draftInputRef}
          className="diff-comment-draft-input"
          aria-label="Unsent review comment"
          value={storedDraftBody}
          rows={2}
          readOnly
        />
      </div>
      <div className="diff-comment-draft-footer">
        <Button
          type="button"
          variant="ghost"
          size="compact"
          onClick={dismissDraft}
        >
          Discard draft
        </Button>
      </div>
    </div>
  );
  const emptyMessage = diff.baseline_missing
    ? "No previous version is available for this diff."
    : diff.binary
      ? "Binary file changed."
      : !diff.hunks.length
        ? "No textual changes to show."
        : null;
  function diffRegion(content: ReactNode) {
    return (
      <div
        ref={attachScroller}
        className="diff-review-scroller q-scroll min-h-0 min-w-0 flex-1 overflow-auto"
        data-reviewable={reviewEnabled ? "" : undefined}
        data-variant={variant}
        role="region"
        aria-label={`Unified diff for ${diff.path}`}
        tabIndex={0}
      >
        {detachedDraft}
        {content}
      </div>
    );
  }
  if (emptyMessage)
    return diffRegion(
      <p className="p-4 text-muted-foreground">{emptyMessage}</p>,
    );

  return diffRegion(
    <div className="chat-unified-diff diff-review-body-wrap min-w-max p-3 font-mono text-(length:--text-code) leading-(--text-ui-line)">
      {(showFileHeaders ||
        diff.change === "added" ||
        diff.change === "deleted") && (
        <>
          <div className="diff-file-header block text-muted-foreground">{`--- ${diff.change === "added" ? "/dev/null" : `a/${diff.path}`}`}</div>
          <div className="diff-file-header block text-muted-foreground">{`+++ ${diff.change === "deleted" ? "/dev/null" : `b/${diff.path}`}`}</div>
        </>
      )}
      {diff.hunks.map((hunk, index) => (
        <Fragment key={index}>
          {unchangedBefore(diff.hunks, index) > 0 && (
            <div className="diff-hunk-header bg-accent text-muted-foreground">
              {plural(unchangedBefore(diff.hunks, index), "unchanged line")}
            </div>
          )}
          {hunk.lines.map((line, lineIndex) => {
            const info = numberedHunks.mapped[index]?.[lineIndex];
            const isTarget =
              numberedHunks.match?.hunk === index &&
              numberedHunks.match?.line === lineIndex;
            const displayLine = info?.displayLine;
            const side = info?.side ?? "new";
            const rowKey = `${side}:${displayLine}`;
            const isDraftOpen =
              draftHunkIndex === index && openDraftKey === rowKey;
            const lineComments =
              displayLine !== undefined
                ? commentsByLine?.get(`${side}:${displayLine}`)
                : undefined;
            const gutterLabel =
              displayLine !== undefined
                ? side === "old"
                  ? `Add review comment on line ${displayLine} (removed)`
                  : `Add review comment on line ${displayLine}`
                : "";

            return (
              <Fragment key={lineIndex}>
                <div
                  className="diff-line-row"
                  data-kind={line.kind}
                  data-comment-open={isDraftOpen ? "" : undefined}
                >
                  {reviewEnabled && displayLine !== undefined && (
                    <button
                      ref={(node) => {
                        if (node) gutterRefs.current.set(rowKey, node);
                        else gutterRefs.current.delete(rowKey);
                      }}
                      type="button"
                      className="diff-line-add"
                      aria-label={gutterLabel}
                      aria-expanded={isDraftOpen}
                      onClick={() => {
                        const hasTypedBody = Boolean(
                          typedDraftsByClient.get(client)?.get(scopeKey)?.body,
                        );
                        if (isDraftOpen || hasTypedBody) {
                          draftInputRef.current?.focus({
                            preventScroll: !!openDraftKey,
                          });
                          return;
                        }
                        setDraft({
                          line: displayLine,
                          side,
                          lineText: line.text,
                          hunkKey: hunkKeys[index] ?? JSON.stringify(hunk),
                          body: "",
                        });
                      }}
                    >
                      <Plus size={12} aria-hidden />
                    </button>
                  )}
                  {(chatId || variant === "chat") &&
                    displayLine !== undefined && (
                      <span
                        className="diff-line-number"
                        aria-hidden={variant !== "chat" || reviewEnabled}
                      >
                        {displayLine}
                      </span>
                    )}
                  <span
                    data-kind={line.kind}
                    data-line={displayLine}
                    data-target-line={isTarget ? "" : undefined}
                    className="diff-line-code block data-[kind=add]:text-icon-positive data-[kind=remove]:text-(--error-foreground) data-[target-line]:bg-accent"
                  >
                    {prefix[line.kind]}
                    {tokens?.[index]?.[lineIndex] ?? line.text}
                  </span>
                </div>
                {line.no_newline && (
                  <div className="diff-no-newline block text-muted-foreground">
                    {"\\ No newline at end of file"}
                  </div>
                )}
                {chatId && reviewEnabled && (
                  <DiffLineAnnotations
                    chatId={chatId}
                    path={diff.path}
                    displayLine={displayLine}
                    lineComments={lineComments}
                    lineText={line.text}
                    openDraft={isDraftOpen ? draft : null}
                    draftInputRef={draftInputRef}
                    onMirrorBody={mirrorDraftBody}
                    onCommit={commitDraft}
                    onDismiss={dismissDraft}
                    onQuote={dismissDraft}
                  />
                )}
              </Fragment>
            );
          })}
        </Fragment>
      ))}
    </div>,
  );
}
