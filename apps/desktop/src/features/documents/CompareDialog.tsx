import { useMemo, useState, type ReactNode, type RefObject } from "react";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import {
  readMarkdown,
  writeMarkdown,
} from "@/features/markdown/plate-markdown";
import { bySide, compareMarkdown, type Passage } from "./compare-passages";

type Text = { title: string; summary: string; body: string };

/** Passages shown before the rest fold into one button. */
const FIRST = 5;
const WORDS = ["", "one", "two", "three", "four", "five", "six"];

/**
 * One block as the editor would write it. A block the rich editor cannot keep (a link
 * definition, a footnote, raw HTML) has no such form, so it is compared as written.
 */
function blockKey(block: string): string {
  const read = readMarkdown(block);
  return (!read.reasons.length && writeMarkdown(read.value)) || block;
}

/** `text` with the run that `other` does not have marked. */
function marked(text: string, other: string): ReactNode {
  if (!other) return text;
  let start = 0;
  while (start < text.length && text[start] === other[start]) start++;
  let end = text.length;
  let otherEnd = other.length;
  while (
    end > start &&
    otherEnd > start &&
    text[end - 1] === other[otherEnd - 1]
  ) {
    end--;
    otherEnd--;
  }
  if (!text.slice(start, end).trim()) return text;
  return (
    <>
      {text.slice(0, start)}
      <mark>{text.slice(start, end)}</mark>
      {text.slice(end)}
    </>
  );
}

function field(
  name: "Title" | "Summary",
  base: string,
  draft: string,
  saved: string,
): Passage[] {
  if (draft === saved) return [];
  const side = draft === base ? "saved" : saved === base ? "draft" : "both";
  return [{ side, trail: [], name, saved, draft }];
}

function count(passages: number, where: string) {
  return `${passages} ${passages === 1 ? "passage" : "passages"} ${where}`;
}

function summaryOf(passages: Passage[]) {
  const of = (side: Passage["side"]) =>
    passages.filter((passage) => passage.side === side).length;
  const parts = [
    [of("both"), "changed on both sides"],
    [of("saved"), "only in the saved Document"],
    [of("draft"), "only in your draft"],
  ] as const;
  const said = parts
    .filter(([amount]) => amount)
    .map(([amount, where], index) =>
      index ? `${amount} ${where}` : count(amount, `${where}`),
    );
  return `${said.join(", ")}.`;
}

function consequence(passages: Passage[]) {
  const saved = passages.filter((passage) => passage.side === "saved").length;
  const mine = passages.length - saved;
  if (!saved) return "Saving keeps your text.";
  if (!mine) return "Saving keeps your draft and adds the saved changes.";
  const first =
    mine === 1 ? "first passage" : `first ${WORDS[mine] ?? mine} passages`;
  const rest = `the other ${WORDS[saved] ?? saved}`;
  return `Saving keeps your text in the ${first} and the saved text in ${rest}.`;
}

export default function CompareDialog({
  base,
  draft,
  saved,
  onClose,
  onSave,
  returnFocus,
}: {
  base: Text;
  draft: Text;
  saved: Text;
  onClose: () => void;
  onSave: (merged: Text) => void;
  returnFocus: RefObject<HTMLButtonElement | null>;
}) {
  const [all, setAll] = useState(false);
  const { passages, merged, same } = useMemo(() => {
    const body = compareMarkdown(base.body, draft.body, saved.body, blockKey);
    const fields = [
      ...field("Title", base.title, draft.title, saved.title),
      ...field("Summary", base.summary, draft.summary, saved.summary),
    ];
    const pick = (key: "title" | "summary") =>
      draft[key] === base[key] ? saved[key] : draft[key];
    return {
      passages: [...fields, ...body.passages].sort(bySide),
      merged: {
        title: pick("title"),
        summary: pick("summary"),
        body: body.merged,
      },
      same: body.same,
    };
  }, [base, draft, saved]);
  return (
    <DialogShell
      open
      onOpenChange={(open) => !open && onClose()}
      title="Compare your draft with the saved Document"
      description={summaryOf(passages)}
      size="lg"
      cancelLabel="Keep editing"
      primaryLabel="Save"
      footerNote={consequence(passages)}
      initialFocus="cancel"
      blockedReason={null}
      onSubmit={() => onSave(merged)}
      returnFocus={returnFocus}
    >
      <div className="document-compare">
        {(all ? passages : passages.slice(0, FIRST)).map((passage, index) => (
          <section key={index} aria-label={passage.name}>
            <h3>
              {passage.trail.length > 0 && (
                <span>{passage.trail.join(" / ")} /</span>
              )}{" "}
              {passage.name}
              {passage.side === "both" && <em>Both of you changed this</em>}
            </h3>
            <div>
              <div>
                <b>Saved content</b>
                <p>
                  {passage.added !== undefined &&
                    `A new part with ${WORDS[passage.added] ?? passage.added} ${passage.added === 1 ? "paragraph" : "paragraphs"}: `}
                  {passage.saved ? (
                    marked(passage.saved, passage.draft)
                  ) : (
                    <i>Not in the saved Document</i>
                  )}
                </p>
              </div>
              <div>
                <b>Your draft</b>
                <p>
                  {passage.draft ? (
                    passage.side === "both" ? (
                      marked(passage.draft, passage.saved)
                    ) : (
                      passage.draft
                    )
                  ) : (
                    <i>Not in your draft</i>
                  )}
                </p>
              </div>
            </div>
          </section>
        ))}
        {!all && passages.length > FIRST && (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            onClick={() => setAll(true)}
          >
            Show {passages.length - FIRST} more
          </Button>
        )}
        {same > 0 && (
          <p className="document-compare-rest">
            {same} other {same === 1 ? "heading is" : "headings are"} the same.
          </p>
        )}
      </div>
    </DialogShell>
  );
}
