import { useContext } from "react";
import { Button } from "@/components/ui/button";
import { plural } from "@/lib/format";
import { PanelTopOpen } from "@/lib/icons";
import { CurrentFileOpener } from "./chat-file-tabs";
import type { ChatFileDiff } from "./client";
import { PathText } from "./FileName";

const PREVIEW_LINES = 8;

export function ProposedEditPreview({
  requestId,
  edits,
}: {
  requestId: string;
  edits: ChatFileDiff[];
}) {
  const open = useContext(CurrentFileOpener);
  if (!edits.length)
    return (
      <p className="chat-request-reason">
        The agent app did not provide a complete edit preview.
      </p>
    );

  const files = [];
  let total = 0;
  for (const edit of edits) {
    const lines = edit.hunks.flatMap((hunk) =>
      hunk.lines.filter((line) => line.kind !== "context"),
    );
    if (total < PREVIEW_LINES) {
      files.push({ edit, lines: lines.slice(0, PREVIEW_LINES - total) });
    }
    total += lines.length;
  }
  return (
    <section
      aria-label="Proposed file changes"
      className="min-w-0 rounded-md border"
    >
      <div className="flex items-center justify-between gap-2 border-b px-2 py-1">
        <span>
          {plural(new Set(edits.map((edit) => edit.path)).size, "file")} to
          change
        </span>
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
        className="q-scroll overflow-x-auto"
        role="region"
        aria-label="Proposed edit preview"
        tabIndex={0}
      >
        {files.map(({ edit, lines }, index) => (
          <div key={index} className="px-2 py-1">
            <div className="font-mono wrap-anywhere">
              <PathText path={edit.path} />
            </div>
            {edit.baseline_missing && (
              <p className="text-muted-foreground">
                Only the proposed contents are available.
              </p>
            )}
            {lines.map((line, lineIndex) => (
              <code
                key={lineIndex}
                data-kind={line.kind}
                className="block whitespace-pre data-[kind=add]:text-icon-positive data-[kind=remove]:text-(--error-foreground)"
              >
                <span aria-hidden>{line.kind === "add" ? "+ " : "− "}</span>
                <span className="sr-only">
                  {line.kind === "add" ? "Added " : "Removed "}
                </span>
                {line.text}
              </code>
            ))}
          </div>
        ))}
      </div>
      {total > PREVIEW_LINES && (
        <p className="border-t px-2 py-1 text-muted-foreground">
          {plural(total - PREVIEW_LINES, "more changed line")}
        </p>
      )}
    </section>
  );
}
