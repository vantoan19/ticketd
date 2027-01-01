import {
  useContext,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { plural } from "@/lib/format";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { ChevronDown, ChevronRight, File } from "@/lib/icons";
import { diffWords, type DiffPart } from "@/features/sync-review/text-diff";
import { commandMayHaveChangedFiles } from "./chat-git";
import { PathText } from "./FileName";
import { CurrentFileOpener, openFileLineTarget } from "./chat-file-tabs";
import type { ChatFileDiff, TurnChanges } from "./client";

type Hunk = ChatFileDiff["hunks"][number];

function changePairs(lines: Hunk["lines"]): Map<number, DiffPart[]> {
  const words = new Map<number, DiffPart[]>();
  let removed: number[] = [];
  let added: number[] = [];
  const compare = () => {
    removed.forEach((index, pair) => {
      const afterIndex = added[pair];
      const before = lines[index];
      const after = afterIndex === undefined ? undefined : lines[afterIndex];
      if (!before || !after || afterIndex === undefined) return;
      const parts = diffWords(before.text, after.text);
      words.set(index, parts.before);
      words.set(afterIndex, parts.after);
    });
    removed = [];
    added = [];
  };
  lines.forEach((line, index) => {
    if (line.kind === "context" || (line.kind === "remove" && added.length))
      compare();
    if (line.kind === "remove") removed.push(index);
    if (line.kind === "add") added.push(index);
  });
  compare();
  return words;
}

function HunkLines({ hunk }: { hunk: Hunk }) {
  const words = changePairs(hunk.lines);
  const groups: { context: boolean; rows: ReactNode[] }[] = [];
  let oldLine = hunk.old_start;
  let newLine = hunk.new_start;
  hunk.lines.forEach((line, index) => {
    const context = line.kind === "context";
    const number = line.kind === "remove" ? oldLine : newLine;
    if (line.kind !== "add") oldLine++;
    if (line.kind !== "remove") newLine++;
    let group = groups.at(-1);
    if (group?.context !== context) {
      group = { context, rows: [] };
      groups.push(group);
    }
    const parts = words.get(index);
    group.rows.push(
      <div key={index} className="diff-line-row px-3" data-kind={line.kind}>
        <span className="diff-line-number">{number}</span>
        <code
          className="min-w-0 flex-1 font-mono wrap-anywhere whitespace-pre-wrap data-[kind=add]:text-icon-positive data-[kind=remove]:text-(--error-foreground)"
          data-kind={line.kind}
        >
          {line.kind === "add" ? "+" : line.kind === "remove" ? "−" : " "}
          {parts
            ? parts.map((part, i) =>
                part.changed ? (
                  <mark
                    key={i}
                    className="bg-accent font-semibold text-current"
                  >
                    {part.text}
                  </mark>
                ) : (
                  part.text
                ),
              )
            : line.text}
          {line.no_newline && (
            <span className="block text-muted-foreground">
              No newline at end of file
            </span>
          )}
        </code>
      </div>,
    );
  });
  return groups.map((group, index) =>
    group.context ? (
      <details key={index}>
        <summary className="cursor-pointer px-3 py-1 text-muted-foreground focus-visible:outline-2 focus-visible:outline-ring">
          {plural(group.rows.length, "unchanged line")}
        </summary>
        {group.rows}
      </details>
    ) : (
      <div key={index}>{group.rows}</div>
    ),
  );
}

export function TurnChangesStage({
  changes,
  path,
  jumpId,
  onShowUncommitted,
  allowCurrentFile = true,
}: {
  changes: TurnChanges;
  path: string | undefined;
  jumpId: number | undefined;
  onShowUncommitted?: (() => void) | undefined;
  allowCurrentFile?: boolean;
}) {
  const target = useRef<HTMLHeadingElement>(null);
  const open = useContext(CurrentFileOpener);
  const [folded, setFolded] = useState<ReadonlySet<string>>(() => new Set());
  const stageId = useId();
  const repositoryComparison =
    changes.selected &&
    !changes.selected.startsWith("turn:") &&
    changes.selected !== "chat";
  const hasTarget =
    path !== undefined &&
    changes.files.some((file) => file.paths.includes(path));
  useLayoutEffect(() => {
    if (!hasTarget || jumpId === undefined) return;
    target.current?.scrollIntoView?.({ block: "start" });
    target.current?.focus({ preventScroll: true });
  }, [hasTarget, path, jumpId]);

  return (
    <div
      className="attachment-preview-stage diff-review-scroller q-scroll min-h-0 min-w-0 flex-1 overflow-auto"
      data-variant="chat"
      role="region"
      aria-label="Recorded file changes"
      tabIndex={0}
    >
      {changes.commands.some(commandMayHaveChangedFiles) && (
        <p className="border-b px-3 py-2 text-muted-foreground">
          A command may have changed more files.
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
      {changes.files.map((file, index) => {
        const key = file.anchor ?? file.path;
        const collapsed = folded.has(key);
        const bodyId = `${stageId}-${index}`;
        return (
          <section key={key} className="border-b">
            <div className="sticky top-0 z-10 flex items-center gap-1 border-y bg-(--recessed) px-3 py-2">
              <IconButton
                type="button"
                variant="ghost"
                size="icon-compact"
                label={`${collapsed ? "Unfold" : "Fold"} ${file.path}`}
                aria-expanded={!collapsed}
                aria-controls={bodyId}
                onClick={() =>
                  setFolded((previous) => {
                    const next = new Set(previous);
                    if (next.has(key)) next.delete(key);
                    else next.add(key);
                    return next;
                  })
                }
              >
                {collapsed ? <ChevronRight /> : <ChevronDown />}
              </IconButton>
              <h3
                ref={
                  path !== undefined && file.paths.includes(path)
                    ? target
                    : undefined
                }
                tabIndex={-1}
                className="min-w-0 flex-1 font-mono wrap-anywhere focus-visible:outline-2 focus-visible:outline-ring"
              >
                <PathText path={file.path} />
              </h3>
              {allowCurrentFile &&
                open &&
                file.diffs.at(-1)?.change !== "deleted" && (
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
              {!collapsed &&
                file.diffs.map((diff, patchIndex) => (
                  <div
                    key={patchIndex}
                    className="wrap-anywhere font-mono text-(length:--text-code) leading-(--text-ui-line)"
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
                        <HunkLines key={hunkIndex} hunk={hunk} />
                      ))
                    )}
                  </div>
                ))}
            </div>
          </section>
        );
      })}
    </div>
  );
}
