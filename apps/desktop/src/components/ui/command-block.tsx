import { cn } from "cn";
import { DesktopIcon } from "./desktop-icon";
import { IconButton } from "./icon-button";
import { useCopy } from "./use-copy";
import "./command-block.css";

/** ALL_CAPS words of three or more characters, such as PATH or PROJECT_ID. */
const PLACEHOLDER = /\b[A-Z][A-Z0-9_]{2,}\b/g;

function parts(command: string) {
  const out: { text: string; placeholder: boolean }[] = [];
  let last = 0;
  for (const match of command.matchAll(PLACEHOLDER)) {
    if (match.index > last)
      out.push({ text: command.slice(last, match.index), placeholder: false });
    out.push({ text: match[0], placeholder: true });
    last = match.index + match[0].length;
  }
  if (last < command.length)
    out.push({ text: command.slice(last), placeholder: false });
  return out;
}

/**
 * A terminal command as arguments: each whitespace-separated token stays together
 * (a browser would otherwise break after the dashes of `--evidence`), so a
 * long command wraps only between arguments. An inline block is one unit for
 * line breaking, and still breaks inside itself when it alone is wider than
 * the block (a long path).
 */
function tokens(command: string) {
  return command.split(/(\s+)/).map((token, index) =>
    /^\s+$/.test(token) || token === "" ? (
      token
    ) : (
      <span key={index} className="inline-block max-w-full">
        {parts(token).map((part, at) =>
          part.placeholder ? (
            <span key={at} data-placeholder className="text-(--syntax-keyword)">
              {part.text}
            </span>
          ) : (
            part.text
          ),
        )}
      </span>
    ),
  );
}

/**
 * A command to run in a terminal, in a recessed mono block with a muted `$`
 * prompt that is neither selectable nor copied. ALL_CAPS words (PATH, TICKET,
 * FOLDER) are placeholders shown in the keyword color; say so near the block.
 * The icon button copies `command` and a status says "Copied". `copyLabel` is
 * its accessible name, such as "Copy the export command".
 */
export function CommandBlock({
  command,
  copyLabel,
  className,
  plain = false,
}: {
  command: string;
  copyLabel: string;
  className?: string;
  /**
   * For text to paste into an agent rather than run in a terminal: no `$`, and
   * no words colored as placeholders.
   */
  plain?: boolean;
}) {
  const { copied, error, copy } = useCopy();
  return (
    <div
      data-slot="command-block"
      className={cn(
        "grid min-h-10 min-w-0 grid-cols-1 content-center items-center gap-x-2 rounded-(--radius) bg-(--recessed) py-1 pr-1 pl-3",
        className,
      )}
    >
      <code className="font-mono text-(length:--text-code) leading-5 wrap-anywhere">
        {!plain && (
          <span
            aria-hidden="true"
            className="text-(--disabled-foreground) select-none"
          >
            {"$ "}
          </span>
        )}
        {plain ? command : tokens(command)}
      </code>
      <IconButton
        type="button"
        label={copyLabel}
        onClick={() => void copy("command", command)}
      >
        <DesktopIcon name={copied ? "Check" : "Copy"} />
      </IconButton>
      <span
        role="status"
        className="col-span-2 text-xs leading-4 text-muted-foreground"
      >
        {copied && "Copied"}
        {error && "Copy unavailable. Select the text."}
      </span>
    </div>
  );
}
