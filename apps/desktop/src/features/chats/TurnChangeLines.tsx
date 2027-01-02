import { useLayoutEffect, type CSSProperties, type ReactNode } from "react";
import { useNearViewport } from "@/features/attachments/use-near-viewport";
import { diffWords } from "@/features/sync-review/text-diff";
import { plural } from "@/lib/format";
import { ChevronRight } from "@/lib/icons";
import type { ChatFileDiff } from "./client";
import type { CommentLocation } from "./comment-anchors";
import type { useLineCommentRows } from "./line-comment-rows";

type Hunk = ChatFileDiff["hunks"][number];
type DiffLine = Hunk["lines"][number];
type NumberedLine = {
  line: DiffLine;
  number: number;
  side: "old" | "new";
  peer?: DiffLine;
};
type LineReview = {
  location: Omit<CommentLocation, "line" | "side">;
  comments: NonNullable<ReturnType<typeof useLineCommentRows>>;
};
type Row = { left: NumberedLine | undefined; right?: NumberedLine | undefined };
type HighlightLine = (
  text: string,
  renderText?: (text: string) => ReactNode,
) => ReactNode;

function changeGroups(hunk: Hunk, columns: boolean) {
  const groups: { context: boolean; rows: Row[] }[] = [];
  let oldLine = hunk.old_start;
  let newLine = hunk.new_start;
  let removed: NumberedLine[] = [];
  let added: NumberedLine[] = [];

  function addRow(context: boolean, row: Row) {
    let group = groups.at(-1);
    if (group?.context !== context) {
      group = { context, rows: [] };
      groups.push(group);
    }
    group.rows.push(row);
  }

  function finishChange() {
    for (
      let index = 0;
      index < Math.max(removed.length, added.length);
      index++
    ) {
      const left = removed[index];
      const right = added[index];
      if (left && right) {
        left.peer = right.line;
        right.peer = left.line;
      }
      if (columns) addRow(false, { left, right });
    }
    if (!columns) {
      for (const left of removed) addRow(false, { left });
      for (const left of added) addRow(false, { left });
    }
    removed = [];
    added = [];
  }

  for (const line of hunk.lines) {
    if (line.kind === "context" || (line.kind === "remove" && added.length))
      finishChange();
    if (line.kind === "remove")
      removed.push({ line, number: oldLine++, side: "old" });
    else if (line.kind === "add")
      added.push({ line, number: newLine++, side: "new" });
    else {
      const left = { line, number: oldLine++, side: "old" as const };
      const right = { line, number: newLine++, side: "new" as const };
      addRow(true, columns ? { left, right } : { left: right });
    }
  }
  finishChange();
  return groups;
}

function lineContent({ line, peer }: NumberedLine, highlight?: HighlightLine) {
  if (!peer) return highlight ? highlight(line.text) : line.text;
  const parts =
    line.kind === "remove"
      ? diffWords(line.text, peer.text).before
      : diffWords(peer.text, line.text).after;
  let partIndex = 0;
  let partOffset = 0;
  // Walk the word diff as the syntax renderer visits each leaf in source order.
  const renderText = (text: string) => {
    const pieces: ReactNode[] = [];
    let offset = 0;
    while (offset < text.length) {
      const part = parts[partIndex];
      if (!part) return [...pieces, text.slice(offset)];
      const end = Math.min(text.length, offset + part.text.length - partOffset);
      const piece = text.slice(offset, end);
      pieces.push(part.changed ? <mark key={partIndex}>{piece}</mark> : piece);
      partOffset += end - offset;
      offset = end;
      if (partOffset === part.text.length) {
        partIndex++;
        partOffset = 0;
      }
    }
    return pieces;
  };
  return highlight ? highlight(line.text, renderText) : renderText(line.text);
}

function LineCell({
  row,
  showLineNumbers,
  highlight,
  review,
}: {
  row: NumberedLine | undefined;
  showLineNumbers: boolean;
  highlight?: HighlightLine | undefined;
  review?: LineReview | undefined;
}) {
  if (!row) return <div className="bg-(--recessed)" aria-hidden />;
  const { line, number, side } = row;
  const anchor = review && {
    ...review.location,
    line: number,
    text: line.text,
    side,
  };
  return (
    <div className="min-w-0">
      <div className="diff-line-row turn-change-row" data-kind={line.kind}>
        {review && anchor && review.comments.action(anchor)}
        {showLineNumbers && (
          <span
            className="diff-line-number self-start whitespace-nowrap"
            style={{ flexBasis: "var(--turn-change-gutter)" }}
          >
            {number}
          </span>
        )}
        <span
          className="w-2 shrink-0 self-start select-none data-[kind=add]:text-icon-positive data-[kind=remove]:text-(--error-foreground)"
          data-kind={line.kind}
        >
          {line.kind === "add" ? "+" : line.kind === "remove" ? "−" : null}
        </span>
        <code className="turn-change-code block min-w-0 flex-1 font-mono wrap-anywhere whitespace-pre-wrap">
          {lineContent(row, highlight)}
          {line.no_newline && (
            <span className="block text-muted-foreground">
              No newline at end of file
            </span>
          )}
        </code>
      </div>
      {review && anchor && review.comments.editor(anchor)}
    </div>
  );
}

const ROWS_PER_CHUNK = 32;
// Match the minimum row height in diff-review.css until wrapped lines are measured.
const ESTIMATED_ROW_HEIGHT = 20;

function ChangeChunk({
  rows,
  columns,
  showLineNumbers,
  highlight,
  review,
}: {
  rows: Row[];
  columns: boolean;
  showLineNumbers: boolean;
  highlight?: HighlightLine | undefined;
  review?: LineReview | undefined;
}) {
  const [ref, near] = useNearViewport<HTMLDivElement>("pane");
  useLayoutEffect(() => {
    const node = ref.current;
    if (!node || !near || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (node.offsetHeight > 0)
        node.style.setProperty(
          "--measured-change-height",
          `${node.offsetHeight}px`,
        );
    });
    observer.observe(node);
    return () => observer.disconnect();
  }, [near, ref]);
  return (
    <div
      ref={ref}
      style={
        near
          ? undefined
          : {
              height: `var(--measured-change-height, ${rows.length * ESTIMATED_ROW_HEIGHT}px)`,
            }
      }
    >
      {near &&
        rows.map(({ left, right }, index) =>
          columns ? (
            <div key={index} className="grid grid-cols-2 divide-x">
              <LineCell
                row={left}
                showLineNumbers={showLineNumbers}
                highlight={highlight}
                review={review}
              />
              <LineCell
                row={right}
                showLineNumbers={showLineNumbers}
                highlight={highlight}
                review={review}
              />
            </div>
          ) : (
            <LineCell
              key={index}
              row={left}
              showLineNumbers={showLineNumbers}
              highlight={highlight}
              review={review}
            />
          ),
        )}
    </div>
  );
}

export function TurnChangeLines({
  hunk,
  columns,
  showLineNumbers,
  highlight,
  review,
}: {
  hunk: Hunk;
  columns: boolean;
  showLineNumbers: boolean;
  highlight?: HighlightLine | undefined;
  review?: LineReview | undefined;
}) {
  const lastNumber = Math.max(
    hunk.old_start + hunk.old_count,
    hunk.new_start + hunk.new_count,
  );
  const gutter = `max(28px, ${String(lastNumber).length}ch)`;
  return (
    <div style={{ "--turn-change-gutter": gutter } as CSSProperties}>
      {changeGroups(hunk, columns).map((group, index) => {
        const chunks = Array.from(
          { length: Math.ceil(group.rows.length / ROWS_PER_CHUNK) },
          (_, chunk) => {
            const start = chunk * ROWS_PER_CHUNK;
            return (
              <ChangeChunk
                key={`${columns}-${chunk}`}
                rows={group.rows.slice(start, start + ROWS_PER_CHUNK)}
                columns={columns}
                showLineNumbers={showLineNumbers}
                highlight={highlight}
                review={review}
              />
            );
          },
        );
        return group.context && group.rows.length > 1 ? (
          <details key={index} className="group">
            <summary className="flex cursor-pointer items-center gap-1 px-3 py-1 font-sans text-(length:--text-caption) text-muted-foreground focus-visible:outline-2 focus-visible:outline-ring">
              <ChevronRight
                className="size-3 group-open:rotate-90"
                aria-hidden
              />
              {plural(group.rows.length, "unchanged line")}
            </summary>
            {chunks}
          </details>
        ) : (
          <div key={index}>{chunks}</div>
        );
      })}
    </div>
  );
}
