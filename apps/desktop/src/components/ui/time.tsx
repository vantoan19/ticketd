import { Tooltip } from "@/components/ui/tooltip";
import {
  agoInWords,
  agoSentence,
  compactAgo,
  formatDateTime,
  relativeDateTime,
} from "@/lib/format";
import { useNow } from "@/lib/use-now";

/**
 * A stored time as people read it: `sentence` ("5 h ago", the default),
 * `ago` ("5h ago", "Yesterday") or `compact` for trailing columns ("5h"), both a short date after a week, or
 * `words` ("5 hr ago", "Yesterday", then a short date). The
 * exact local time is in a tooltip on the focusable `<time>`. Not for a time
 * inside a row that is itself a button (nested focus): use the format helpers
 * there.
 */
export function Time({
  value,
  format = "sentence",
  focusable = true,
  className,
}: {
  value: string;
  format?: "sentence" | "compact" | "ago" | "words";
  /** Use false for metadata on a row that already provides a keyboard stop. */
  focusable?: boolean;
  className?: string;
}) {
  const now = useNow();
  const text =
    format === "compact"
      ? (compactAgo(value, now) ?? value)
      : format === "ago"
        ? agoSentence(value, now)
        : format === "words"
          ? agoInWords(value, now)
          : relativeDateTime(value, now);
  const exact = formatDateTime(value);
  if (exact === value) return <span className={className}>{value}</span>;
  return (
    <Tooltip content={exact}>
      <time
        dateTime={value}
        tabIndex={focusable ? 0 : -1}
        className={className}
      >
        {text}
      </time>
    </Tooltip>
  );
}
