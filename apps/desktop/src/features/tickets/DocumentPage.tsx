import { useEffect, useState } from "react";
import { documents } from "@/features/documents/api";
import { plainText } from "@/lib/plain-text";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { useVisible } from "@/lib/workspace-reads";

/** Lines of the first page a card's paper shows; the rest is cropped by the frame anyway. */
const LINES = 9;

/** The first lines of a Document's body as plain text: no title, rules, fences or table dividers. */
function firstLines(body: string, title: string): string[] {
  const lines: string[] = [];
  let fenced = false;
  let skippedTitle = false;
  for (const raw of body.split("\n")) {
    if (/^\s*(```|~~~)/.test(raw)) {
      fenced = !fenced;
      continue;
    }
    const text = plainText(fenced ? raw : raw.replace(/^\s*[-*+]\s+/, ""));
    if (!text || /^[-=_:| ]+$/.test(text)) continue;
    // The title is the body's first line when the Document has no title of its own.
    if (!skippedTitle) {
      skippedTitle = true;
      if (text === title) continue;
    }
    lines.push(text);
    if (lines.length === LINES) break;
  }
  return lines;
}

/**
 * A Document's first page for a card's frame: its title and first lines as
 * text on white paper (the same paper as a PDF's first page). Read once the
 * card is near the viewport, and again when the Workspace changes (an edit of the
 * Document shows without showing the ticket again); a Document that cannot be read
 * keeps the tile.
 */
export function DocumentPage({
  id,
  title,
  wanted,
  paper = true,
}: {
  id: string;
  title: string;
  wanted: boolean;
  /** False where the page follows the theme instead of staying white. */
  paper?: boolean;
}) {
  const [page, setPage] = useState<{ id: string; lines: string[] } | null>(
    null,
  );
  const visible = useVisible();
  const follow = wanted && visible;
  const incomingChange = useWorkspaceChange(follow);
  const [change, setChange] = useState(incomingChange);
  if (follow && change !== incomingChange) setChange(incomingChange);
  useEffect(() => {
    if (!follow) return;
    let current = true;
    documents
      .show(id)
      .then((document) => {
        const lines = firstLines(document.body, title);
        // An unchanged first page keeps its element, so a busy Workspace repaints nothing.
        if (current)
          setPage((had) =>
            had?.id === id &&
            had.lines.length === lines.length &&
            had.lines.every((line, index) => line === lines[index])
              ? had
              : { id, lines },
          );
      })
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [follow, id, title, change]);
  if (page?.id !== id) return null;
  // Paper stays white in the dark theme.
  return (
    <span
      className="file-card-page"
      data-paper=""
      data-theme-preview={paper ? "light" : undefined}
      aria-hidden="true"
    >
      <strong>{title}</strong>
      {page.lines.map((line, index) => (
        <span key={index}>{line}</span>
      ))}
    </span>
  );
}
