import { StatusIcon } from "@/features/tickets/StatusIcon";
import { diffWords } from "./text-diff";

/**
 * One field's value as the comparison shows it. With `against`, the words this
 * value has that the other lacks are marked: `ins` underlines them, `del`
 * strikes them through for a value that was since replaced.
 */
export function FieldValue({
  field,
  value,
  against,
  imagePng,
  mark = "ins",
}: {
  field: string;
  value: string;
  against?: string;
  imagePng?: string | undefined;
  mark?: "ins" | "del";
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
