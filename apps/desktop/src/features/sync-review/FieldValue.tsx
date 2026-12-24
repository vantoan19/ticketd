import { StatusIcon } from "@/features/tickets/StatusIcon";
import { diffLines, diffWords, foldLines } from "./text-diff";
import { Fragment } from "react";
import { plural } from "@/lib/format";

/**
 * One field's value as the comparison shows it. With `against`, the words this
 * value has that the other lacks are marked: `ins` underlines them, `del`
 * strikes them through for a value that was since replaced.
 */
/** A longer text shows only the lines that changed. */
const foldFrom = 8;

export function FieldValue({
  field,
  value,
  against,
  imagePng,
  mark = "ins",
  comparing,
}: {
  field: string;
  value: string;
  against?: string;
  imagePng?: string | undefined;
  mark?: "ins" | "del";
  /**
   * The two-computer comparison: it folds only runs of three or more equal
   * lines, and `full` opens them.
   */
  comparing?: { full: boolean };
}) {
  // Choosing an empty value clears the other side's text: say so, never a blank card.
  if (!value.trim())
    return <span className="sync-value text-muted-foreground">Empty</span>;
  if (field === "status")
    return (
      <span className="sync-value">
        <StatusIcon status={value} decorative />
        {value}
      </span>
    );
  if (field !== "body")
    return (
      <span className="sync-value">
        {imagePng && (
          <img
            alt=""
            draggable={false}
            className="size-8 shrink-0 object-contain"
            src={`data:image/png;base64,${imagePng}`}
          />
        )}
        {value}
      </span>
    );
  const Mark = mark;
  const folded =
    against !== undefined && comparing && !comparing.full
      ? foldLines(value, against)
      : null;
  if (folded) {
    return (
      <span className="sync-body">
        {folded.map((line, index) => {
          if (line.kind === "folded")
            return (
              <span key={index} className="sync-same">
                {plural(line.count, "line")} are the same
              </span>
            );
          const marked = line.parts.some(
            (part) => part.changed && part.text.trim(),
          );
          const words = line.parts.map((part, at) =>
            part.changed && part.text.trim() ? (
              <Mark key={at}>{part.text}</Mark>
            ) : (
              part.text
            ),
          );
          return marked ? (
            <span key={index} className="sync-diff">
              {words}
            </span>
          ) : (
            <Fragment key={index}>
              {words}
              {"\n"}
            </Fragment>
          );
        })}
      </span>
    );
  }
  if (
    !comparing &&
    against !== undefined &&
    value.split("\n").length > foldFrom
  ) {
    return (
      <span className="sync-body" data-lines="">
        {diffLines(value, against).before.map((line, index) =>
          line.kind === "same" ? (
            <span key={index} className="sync-same">
              {plural(line.count, "line")} the same
            </span>
          ) : (
            <span key={index} className="sync-line">
              {line.parts.map((part, at) =>
                part.changed && part.text.trim() ? (
                  <Mark key={at}>{part.text}</Mark>
                ) : (
                  part.text
                ),
              )}
            </span>
          ),
        )}
      </span>
    );
  }
  const parts =
    against === undefined
      ? [{ text: value, changed: false }]
      : diffWords(value, against).before;
  return (
    // ponytail: Markdown source with the changed words marked, not rendered
    // Markdown; render it once a diff over the rendered tree is worth building.
    <span className="sync-body">
      {parts.map((part, index) =>
        part.changed && part.text.trim() ? (
          <Mark key={index}>{part.text}</Mark>
        ) : (
          part.text
        ),
      )}
    </span>
  );
}
