/**
 * Asks the app to open New ticket with a passage already in its body: Create
 * ticket from selection. The title stays empty and nothing is saved until
 * Create (the dialog keeps it as an ordinary draft).
 */
export type NewTicketSeed = {
  /** The body to start with: the quoted passage and its source link. */
  body: string;
  /** The project the ticket starts in, when the source names one. */
  project?: string | null;
  /** The source ticket, to find its project when `project` is not given. */
  reference?: string | null;
};

type Handler = (seed: NewTicketSeed) => void;
let handler: Handler | null = null;

/** The app registers the one handler that opens the dialog; null when it goes away. */
export function setNewTicketHandler(next: Handler | null) {
  handler = next;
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

/** A passage as a Markdown block quote, with where it came from beneath it. */
export function quotedPassage(text: string, link: string | null): string {
  const quote = markdownQuote(text);
  return link ? `${quote}\n\nSource: ${link}\n` : `${quote}\n`;
}
