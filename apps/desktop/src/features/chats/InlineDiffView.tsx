import { Fragment } from "react";
import type { ChatFileDiff } from "./client";

const prefix = { context: " ", add: "+", remove: "-" } as const;

/** The host computed the patch. Display its exact text, including its hunk boundaries. */
export function InlineDiffView({ diff }: { diff: ChatFileDiff }) {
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
      <pre className="min-w-max p-3 font-mono text-(length:--text-code) leading-(--text-ui-line)">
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
                  {prefix[line.kind] + line.text}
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
