import { relativeDateTime } from "@/lib/format";

/**
 * Asks the app to open New ticket with a passage already in its body: Create
 * ticket from selection. The title stays empty and nothing is saved until
 * Create (the dialog keeps it as an ordinary draft). A note fills in the title
 * and tags too.
 */
export type NewTicketSeed = {
  /** The body to start with: the quoted passage and its source link. */
  body: string;
  /** The project the ticket starts in, when the source names one. */
  project?: string | null;
  /** The source ticket, to find its project when `project` is not given. */
  reference?: string | null;
  title?: string;
  /** The Today to-do this ticket takes the place of after creation. */
  todayRow?: string;
  tags?: string[];
  /** The note the ticket is made from: it is linked once the ticket exists. */
  note?: string;
  onLinked?: (reference: string) => void;
};

type Handler = (seed: NewTicketSeed) => void;
let handler: Handler | null = null;
let blockedReason: string | null = null;

/** The app registers the one handler that opens the dialog; null when it goes away. */
export function setNewTicketHandler(
  next: Handler | null,
  blocked: string | null = null,
) {
  handler = next;
  blockedReason = next ? blocked : null;
}

/** Why New ticket cannot open right now, if creating tickets is blocked. */
export function newTicketBlockedReason(): string | null {
  return blockedReason;
}

/** False when nothing can open New ticket now. */
export function requestNewTicket(seed: NewTicketSeed): boolean {
  if (!handler) return false;
  handler(seed);
  return true;
}

/** The text as a Markdown block quote. */
export const markdownQuote = (text: string) =>
  text
    .split("\n")
    .map((line) => `> ${line}`.trimEnd())
    .join("\n");

/**
 * A passage as a Markdown block quote, with where it came from beneath it:
 * `From T-UB566`, then ` · Update by codex, 16 h ago` when it came from an update
 * (` · Update, 16 h ago` for the person's own update: saved text never says "You").
 */
export function quotedPassage(
  text: string,
  link: string | null,
  update: { author: string; at: string } | null = null,
  now = Date.now(),
): string {
  const quote = markdownQuote(text);
  if (!link) return `${quote}\n`;
  const by = update
    ? ` · Update${update.author ? ` by ${update.author}` : ""}, ${relativeDateTime(update.at, now)}`
    : "";
  return `${quote}\n\nFrom ${link}${by}\n`;
}
