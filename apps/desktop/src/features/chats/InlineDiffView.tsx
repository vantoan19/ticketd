import { Fragment, useMemo } from "react";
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
export function InlineDiffView({ diff }: { diff: ChatFileDiff }) {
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
            {hunk.lines.map((line, lineIndex) => (
              <Fragment key={lineIndex}>
                <span
                  data-kind={line.kind}
                  className="block data-[kind=add]:text-icon-positive data-[kind=remove]:text-(--error-foreground)"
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
            ))}
          </Fragment>
        ))}
      </pre>
    </div>
  );
}
