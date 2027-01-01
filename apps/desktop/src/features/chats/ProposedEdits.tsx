import { useContext } from "react";
import { Button } from "@/components/ui/button";
import { plural } from "@/lib/format";
import { PanelTopOpen } from "@/lib/icons";
import { CurrentFileOpener } from "./chat-file-tabs";
import type { ChatFileDiff } from "./client";
import { PathText } from "./FileName";
import { TurnChangeLines } from "./TurnChangeLines";

const PREVIEW_LINES = 8;

export function ProposedEditPreview({
  requestId,
  edits,
  showLineNumbers,
}: {
  requestId: string;
  edits: ChatFileDiff[];
  showLineNumbers: boolean;
}) {
  const open = useContext(CurrentFileOpener);
  if (!edits.length)
    return (
      <p className="chat-request-reason">
        The agent app did not provide a complete edit preview.
      </p>
    );

  const files = [];
  let added = 0;
  let removed = 0;
  for (const edit of edits) {
    const visible = added + removed < PREVIEW_LINES;
    const hunks = [];
    for (const hunk of edit.hunks) {
      const lines = [];
      for (const line of hunk.lines) {
        if (added + removed < PREVIEW_LINES) lines.push(line);
        if (line.kind === "add") added++;
        if (line.kind === "remove") removed++;
      }
      if (lines.length) hunks.push({ ...hunk, lines });
    }
    if (visible) files.push({ edit, hunks });
  }
  const hidden = added + removed - PREVIEW_LINES;
  return (
    <section
      aria-label="Proposed file changes"
      className="min-w-0 rounded-md border"
    >
      <div className="flex items-center justify-between gap-2 border-b px-2 py-1">
        <div className="flex items-center gap-2">
          <span>
            {plural(new Set(edits.map((edit) => edit.path)).size, "file")} to
            change
          </span>
          {added + removed > 0 &&
            edits.every((edit) => !edit.baseline_missing) && (
              <span className="flex gap-1 tabular-nums">
                <span className="sr-only">
                  {added} lines to add, {removed} to remove
                </span>
                {added > 0 && (
                  <span aria-hidden className="text-icon-positive">
                    +{added.toLocaleString()}
                  </span>
                )}
                {removed > 0 && (
                  <span aria-hidden className="text-(--error-foreground)">
                    −{removed.toLocaleString()}
                  </span>
                )}
              </span>
            )}
        </div>
        {open && (
          <Button
            type="button"
            variant="ghost"
            size="compact-caption"
            onClick={(event) =>
              open(
                {
                  kind: "turn-changes",
                  title: "Proposed Changes",
                  scope: JSON.stringify(["proposal", requestId]),
                  proposalId: requestId,
                },
                event.currentTarget,
              )
            }
          >
            <PanelTopOpen data-icon="inline-start" aria-hidden /> Open in tab
          </Button>
        )}
      </div>
      <div
        className="diff-review-scroller q-scroll overflow-x-auto [&_code]:whitespace-pre"
        data-variant="chat"
        role="region"
        aria-label="Proposed edit preview"
        tabIndex={0}
      >
        {files.map(({ edit, hunks }, index) => (
          <div key={index}>
            <div className="truncate px-2 py-1 font-mono">
              <PathText path={edit.path} />
            </div>
            {edit.baseline_missing && (
              <p className="px-2 text-muted-foreground">
                Only the proposed contents are available.
              </p>
            )}
            {hunks.map((hunk, hunkIndex) => (
              <TurnChangeLines
                key={hunkIndex}
                hunk={hunk}
                columns={false}
                showLineNumbers={showLineNumbers}
              />
            ))}
          </div>
        ))}
      </div>
      {hidden > 0 && (
        <p className="border-t px-2 py-1 text-muted-foreground">
          {plural(hidden, "more changed line")}
        </p>
      )}
    </section>
  );
}
