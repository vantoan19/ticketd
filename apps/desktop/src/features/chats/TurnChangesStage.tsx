import {
  useContext,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuMeta,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { languageOf } from "@/features/markdown/code-language";
import {
  highlightedCode,
  useSyntaxHighlighting,
} from "@/features/markdown/use-syntax-highlighting";
import { ChevronDown, ChevronRight, File } from "@/lib/icons";
import { commandMayHaveChangedFiles } from "./chat-git";
import { PathText } from "./FileName";
import { CurrentFileOpener, openFileLineTarget } from "./chat-file-tabs";
import type { TurnChanges } from "./client";
import { lineCount } from "./model";
import { TurnChangeLines } from "./TurnChangeLines";
import { useLineCommentRows } from "./line-comment-rows";

const TWO_COLUMNS_WIDTH = 900;
const FOLD_REASON = {
  font: "Font",
  generated: "Generated file",
  lock_file: "Lock file",
};

function focusFileHeading(heading: HTMLElement | null) {
  heading?.scrollIntoView?.({ block: "start" });
  heading?.focus({ preventScroll: true });
}

function comparisonCounts(files: TurnChanges["files"]) {
  let added = 0;
  let removed = 0;
  const labels = files.map((file) => {
    // Separate fragments can overlap, so only count a complete patch.
    const patch = file.diffs[0];
    if (
      file.incomplete ||
      file.diffs.length !== 1 ||
      !patch ||
      patch.binary ||
      !patch.hunks.length
    )
      return null;
    let plus = 0;
    let minus = 0;
    for (const hunk of patch.hunks) {
      for (const line of hunk.lines) {
        if (line.kind === "add") plus++;
        if (line.kind === "remove") minus++;
      }
    }
    added += plus;
    removed += minus;
    return { added: plus, removed: minus };
  });
  return {
    labels,
    total: labels.includes(null) ? null : { added, removed },
  };
}

export function ChangeCounts({
  counts,
}: {
  counts: { added: number; removed: number };
}) {
  return (
    <span className="chat-file-counts whitespace-nowrap tabular-nums">
      <span className="text-icon-positive">+{lineCount(counts.added)}</span>
      {counts.removed > 0 && (
        <>
          {" "}
          <span className="text-(--error-foreground)">
            −{lineCount(counts.removed)}
          </span>
        </>
      )}
    </span>
  );
}

export function TurnChangesStage({
  changes,
  path,
  jumpId,
  onShowUncommitted,
  allowCurrentFile = true,
  proposed = false,
  showLineNumbers = true,
  comparisonControls,
  commentChatId,
  commentToolId,
  onShowDraft,
}: {
  changes: TurnChanges;
  path: string | undefined;
  jumpId: number | undefined;
  onShowUncommitted?: (() => void) | undefined;
  allowCurrentFile?: boolean;
  proposed?: boolean;
  showLineNumbers?: boolean;
  comparisonControls?: ReactNode;
  commentChatId?: string | undefined;
  commentToolId?: string | undefined;
  onShowDraft?: (() => void) | undefined;
}) {
  const target = useRef<HTMLHeadingElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const chosenHeading = useRef<HTMLElement | null>(null);
  const open = useContext(CurrentFileOpener);
  const comments = useLineCommentRows(commentChatId, onShowDraft);
  const commentScope = changes.selected ?? null;
  const [folded, setFolded] = useState<ReadonlyMap<string, boolean>>(
    () => new Map(),
  );
  const [wide, setWide] = useState(false);
  const [preferColumns, setPreferColumns] = useState(true);
  const columns = wide && preferColumns;
  const highlighter = useSyntaxHighlighting(changes.files.length > 0);
  const stageId = useId();
  const counts = useMemo(
    () => comparisonCounts(changes.files),
    [changes.files],
  );
  const repositoryComparison =
    changes.selected &&
    !changes.selected.startsWith("turn:") &&
    changes.selected !== "chat";
  const hasTarget =
    path !== undefined &&
    changes.files.some((file) => file.paths.includes(path));
  useLayoutEffect(() => {
    const node = stage.current;
    if (!node) return;
    setWide(node.clientWidth >= TWO_COLUMNS_WIDTH);
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => {
      if (entry) setWide(entry.contentRect.width >= TWO_COLUMNS_WIDTH);
    });
    observer.observe(node);
    return () => observer.disconnect();
  }, []);
  useLayoutEffect(() => {
    if (!hasTarget || jumpId === undefined) return;
    focusFileHeading(target.current);
  }, [hasTarget, path, jumpId]);

  return (
    <div
      ref={stage}
      className="flex min-h-0 min-w-0 flex-1 flex-col bg-(--surface)"
      role="region"
      aria-label={proposed ? "Proposed file changes" : "Recorded file changes"}
    >
      {(comparisonControls || wide || changes.files.length > 0) && (
        <div className="file-stage-toolbar flex-wrap">
          {comparisonControls}
          {changes.files.length === 1 && (
            <span className="shrink-0 text-muted-foreground">1 file</span>
          )}
          {changes.files.length > 1 && (
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button type="button" variant="ghost" size="compact">
                  {changes.files.length} files
                  <ChevronDown aria-hidden />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent
                align="start"
                aria-label="Jump to a changed file"
                className="w-64 max-w-(--radix-dropdown-menu-content-available-width)"
                onCloseAutoFocus={(event) => {
                  const heading = chosenHeading.current;
                  chosenHeading.current = null;
                  if (heading && stage.current?.contains(heading)) {
                    event.preventDefault();
                    focusFileHeading(heading);
                  }
                }}
              >
                {changes.files.map((file, index) => (
                  <DropdownMenuItem
                    key={file.anchor ?? file.path}
                    textValue={file.path}
                    onSelect={() => {
                      chosenHeading.current =
                        stage.current?.ownerDocument.getElementById(
                          `${stageId}-${index}-heading`,
                        ) ?? null;
                    }}
                  >
                    <span className="min-w-0 truncate">
                      <PathText path={file.path} />
                    </span>
                    {counts.labels[index] && (
                      <DropdownMenuMeta>
                        <ChangeCounts counts={counts.labels[index]} />
                      </DropdownMenuMeta>
                    )}
                  </DropdownMenuItem>
                ))}
              </DropdownMenuContent>
            </DropdownMenu>
          )}
          {!changes.incomplete && changes.files.length > 0 && counts.total && (
            <ChangeCounts counts={counts.total} />
          )}
          {wide && (
            <Button
              type="button"
              variant="ghost"
              size="compact"
              className="ml-auto"
              aria-pressed={columns}
              onClick={() => setPreferColumns((current) => !current)}
            >
              Two columns
            </Button>
          )}
        </div>
      )}
      <div
        className="attachment-preview-stage diff-review-scroller q-scroll min-h-0 min-w-0 flex-1 overflow-auto"
        data-variant="chat"
        role="group"
        aria-label="Changed files"
        tabIndex={0}
      >
        {changes.incomplete && (
          <p className="border-b px-3 py-2 text-muted-foreground">
            {repositoryComparison
              ? "Some changes could not be shown."
              : "Some file paths were not recorded."}
          </p>
        )}
        {!changes.incomplete && changes.files.length === 0 && (
          <p className="p-4 text-muted-foreground">
            No file changes in this comparison.
          </p>
        )}
        {comments?.detached((source) =>
          source.kind === "comparison" && source.scope === commentScope
            ? changes.files.find(
                (file) => (file.anchor ?? file.path) === source.file,
              )?.diffs[source.patch]?.revision
            : undefined,
        )}
        {changes.files.map((file, index) => {
          const key = file.anchor ?? file.path;
          const change = file.change ?? file.diffs.at(-1)?.change;
          const collapsed =
            folded.get(key) ??
            (!proposed &&
              (file.fold_reason !== undefined || change === "deleted"));
          const bodyId = `${stageId}-${index}`;
          return (
            <section key={key}>
              <div className="sticky top-0 z-10 flex items-center gap-1 border-b bg-(--recessed) px-2 py-1">
                <IconButton
                  type="button"
                  variant="ghost"
                  size="icon-compact"
                  label={`${collapsed ? "Unfold" : "Fold"} ${file.path}`}
                  aria-expanded={!collapsed}
                  aria-controls={bodyId}
                  onClick={() =>
                    setFolded((previous) =>
                      new Map(previous).set(key, !collapsed),
                    )
                  }
                >
                  {collapsed ? <ChevronRight /> : <ChevronDown />}
                </IconButton>
                <h3
                  id={`${bodyId}-heading`}
                  ref={
                    path !== undefined && file.paths.includes(path)
                      ? target
                      : undefined
                  }
                  tabIndex={-1}
                  className="min-w-0 flex-1 wrap-anywhere text-(length:--text-ui) focus-visible:outline-2 focus-visible:outline-ring"
                >
                  <PathText path={file.path} />
                </h3>
                {counts.labels[index] && (
                  <ChangeCounts counts={counts.labels[index]} />
                )}
                {change === "deleted" && (
                  <span className="text-muted-foreground">
                    {proposed ? "Delete" : "Deleted"}
                  </span>
                )}
                {file.fold_reason && (
                  <span className="text-muted-foreground">
                    {FOLD_REASON[file.fold_reason]}
                  </span>
                )}
                {allowCurrentFile && open && change !== "deleted" && (
                  <IconButton
                    size="icon-compact"
                    label={`Open current file ${file.path}`}
                    onClick={(event) =>
                      openFileLineTarget(
                        file.path,
                        undefined,
                        open,
                        event.currentTarget,
                        event.nativeEvent,
                      )
                    }
                  >
                    <File aria-hidden />
                  </IconButton>
                )}
              </div>
              {file.changed_again && (
                <p className="px-3 py-1 text-muted-foreground">
                  Changed again in a later Turn
                </p>
              )}
              {proposed && file.diffs.some((diff) => diff.baseline_missing) && (
                <p className="px-3 py-1 text-muted-foreground">
                  Only the proposed contents are available.
                </p>
              )}
              {file.from && (
                <p className="px-3 py-1 text-muted-foreground">
                  Moved from {file.from}
                </p>
              )}
              {file.incomplete && (
                <p className="px-3 py-1 text-muted-foreground">
                  {repositoryComparison
                    ? "File contents are unavailable for this comparison."
                    : file.diffs.length
                      ? "Some edits could not be joined. Recorded changes are shown separately."
                      : "The edit contents were not recorded."}
                </p>
              )}
              <div id={bodyId} hidden={collapsed}>
                {!collapsed && file.pictures && (
                  <div className="grid grid-cols-2 divide-x">
                    {(["before", "after"] as const).map((side) => (
                      <figure
                        key={side}
                        className="flex min-w-0 flex-col gap-2 p-3"
                      >
                        <figcaption className="capitalize text-muted-foreground">
                          {side}
                        </figcaption>
                        <img
                          alt={side === "before" ? "Before" : "After"}
                          className="max-h-80 max-w-full self-center object-contain"
                          decoding="async"
                          loading="lazy"
                          src={file.pictures?.[side]}
                        />
                      </figure>
                    ))}
                  </div>
                )}
                {!collapsed &&
                  !file.pictures &&
                  file.diffs.map((diff, patchIndex) => (
                    <div
                      key={patchIndex}
                      className="wrap-anywhere font-mono text-(length:--text-code) leading-(--text-ui-line)"
                      role={
                        columns && !change && !diff.change && diff.hunks.length
                          ? "group"
                          : undefined
                      }
                      aria-label={
                        columns && !change && !diff.change && diff.hunks.length
                          ? "Before and after"
                          : undefined
                      }
                    >
                      {diff.binary ? (
                        <p className="px-3 py-1 text-muted-foreground">
                          Binary file changed.
                        </p>
                      ) : !diff.hunks.length ? (
                        <p className="px-3 py-1 text-muted-foreground">
                          No textual changes.
                        </p>
                      ) : (
                        diff.hunks.map((hunk, hunkIndex) => (
                          <TurnChangeLines
                            key={hunkIndex}
                            hunk={hunk}
                            columns={columns && !change && !diff.change}
                            showLineNumbers={showLineNumbers}
                            highlight={(text, renderText) => {
                              const language = languageOf(diff.path);
                              // Keep syntax work bounded even when one line is enormous.
                              return highlightedCode(
                                text.length <= 2_000 &&
                                  highlighter?.registered(language)
                                  ? highlighter
                                  : undefined,
                                language,
                                text,
                                renderText,
                              );
                            }}
                            review={
                              comments && diff.revision
                                ? {
                                    comments,
                                    location: {
                                      path: diff.path,
                                      revision: diff.revision,
                                      hunk: hunkIndex,
                                      source: {
                                        kind: "comparison",
                                        toolId: commentToolId ?? null,
                                        scope: commentScope,
                                        file: key,
                                        patch: patchIndex,
                                      },
                                    },
                                  }
                                : undefined
                            }
                          />
                        ))
                      )}
                    </div>
                  ))}
              </div>
            </section>
          );
        })}
      </div>
      {changes.commands.some(commandMayHaveChangedFiles) && (
        <p className="flex flex-wrap items-baseline gap-x-2 gap-y-1 border-t px-3 py-2 text-muted-foreground">
          <span>A command may have changed more files.</span>
          {onShowUncommitted && (
            <Button
              type="button"
              variant="link"
              size="inline"
              onClick={onShowUncommitted}
            >
              See everything not committed
            </Button>
          )}
        </p>
      )}
    </div>
  );
}
