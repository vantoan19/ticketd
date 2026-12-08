import { Fragment, useEffect, useMemo, useRef } from "react";
import {
  highlightedCode,
  useSyntaxHighlighting,
} from "@/features/markdown/use-syntax-highlighting";
import type { ChatFileDiff } from "./client";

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

/** The host computed the patch. Display its exact text, including its hunk boundaries. */
export function InlineDiffView({
  diff,
  targetLine,
  jumpId,
}: {
  diff: ChatFileDiff;
  targetLine?: number | undefined;
  jumpId?: number | undefined;
}) {
  const containerRef = useRef<HTMLDivElement>(null);
  const extension =
    diff.path.split("/").at(-1)?.split(".").at(-1)?.toLowerCase() ?? "";
  const language = languages.get(extension) ?? extension;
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
        return { line, oldLine, newLine, displayLine };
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
  if (diff.baseline_missing)
    return (
      <p className="p-4 text-muted-foreground">
        No previous version is available for this diff.
      </p>
    );
  if (diff.binary)
    return <p className="p-4 text-muted-foreground">Binary file changed.</p>;
  if (!diff.hunks.length)
    return (
      <p className="p-4 text-muted-foreground">No textual changes to show.</p>
    );
  return (
    <div
      ref={containerRef}
      className="min-h-0 min-w-0 flex-1 overflow-auto"
      role="region"
      aria-label={`Unified diff for ${diff.path}`}
      tabIndex={0}
    >
      <pre className="chat-unified-diff min-w-max p-3 font-mono text-(length:--text-code) leading-(--text-ui-line)">
        <span className="block text-muted-foreground">{`--- ${diff.change === "added" ? "/dev/null" : `a/${diff.path}`}`}</span>
        <span className="block text-muted-foreground">{`+++ ${diff.change === "deleted" ? "/dev/null" : `b/${diff.path}`}`}</span>
        {diff.hunks.map((hunk, index) => (
          <Fragment key={index}>
            <span className="block bg-accent text-foreground">{`@@ -${hunk.old_start},${hunk.old_count} +${hunk.new_start},${hunk.new_count} @@`}</span>
            {hunk.lines.map((line, lineIndex) => {
              const info = numberedHunks.mapped[index]?.[lineIndex];
              const isTarget =
                numberedHunks.match?.hunk === index &&
                numberedHunks.match?.line === lineIndex;
              return (
                <Fragment key={lineIndex}>
                  <span
                    data-kind={line.kind}
                    data-line={info?.displayLine}
                    data-target-line={isTarget ? "" : undefined}
                    className="block data-[kind=add]:text-icon-positive data-[kind=remove]:text-(--error-foreground) data-[target-line]:bg-accent"
                  >
                    {prefix[line.kind]}
                    {tokens?.[index]?.[lineIndex] ?? line.text}
                  </span>
                  {line.no_newline && (
                    <span className="block text-muted-foreground">
                      {"\\ No newline at end of file"}
                    </span>
                  )}
                </Fragment>
              );
            })}
          </Fragment>
        ))}
      </pre>
    </div>
  );
}
