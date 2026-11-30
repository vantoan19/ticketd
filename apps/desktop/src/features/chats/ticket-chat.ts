import type { LinkedRecord, Retention } from "@/features/chats/client";
import type { Token } from "@/features/chats/composer-mentions";

export type TicketRecord = Extract<LinkedRecord, { kind: "ticket" }>;

/** What "Chat about this ticket" starts from: the ticket, and its Project's folder if any. */
type TicketStart = { ticket: TicketRecord; folder: string | null };
type PlanStart = {
  plan: Extract<LinkedRecord, { kind: "plan" }>;
  spec: Extract<LinkedRecord, { kind: "document" }> | null;
  folder: null;
  intent?: "discuss";
};
export type ChatStart = TicketStart | PlanStart;

/**
 * A request, from outside the Chats screen, to show a Chat there: an existing
 * one opened from a ticket (which its crumb returns to), or New Chat with a
 * draft. `n` rises with each request.
 */
export type ChatRequest =
  | {
      kind: "open";
      chatId: string;
      retention: Retention;
      /** The ticket it was opened from: its crumb goes back there. */
      from?: string;
      /** A sub-agent of that Chat whose view opens inside it (its Back returns to the Chat). */
      subAgent?: string;
      /** The pending request to bring to the front of that view's tray. */
      requestId?: string;
    }
  | { kind: "new"; start?: ChatStart };

/**
 * How a Chat started from a ticket begins: "Work on T-12: <title>". The Chat's
 * stored title is that first line, and the Rust host reads it back by this same
 * lead to show the ticket's own title: `WORK_ON_LEAD` in
 * `src-tauri/src/chat_view.rs`. Change both together.
 */
export const WORK_ON_LEAD = "Work on ";

/** The unsent prompt New Chat opens with: the ticket as a mention, then its title. */
function ticketPrompt(ticket: TicketRecord): {
  text: string;
  tokens: Token[];
} {
  return {
    text: `${WORK_ON_LEAD}${ticket.reference}: ${ticket.title}`,
    tokens: [
      {
        kind: "record",
        start: WORK_ON_LEAD.length,
        end: WORK_ON_LEAD.length + ticket.reference.length,
        text: ticket.reference,
        record: ticket,
      },
    ],
  };
}

/** Draft text and any record mentions offered by the originating view. */
export function chatStartPrompt(start: ChatStart): {
  label: string;
  text: string;
  tokens: Token[];
} {
  if ("ticket" in start)
    return { label: start.ticket.reference, ...ticketPrompt(start.ticket) };

  const {
    plan: { title: planName },
    spec,
    intent,
  } = start;
  const discuss = intent === "discuss";
  if (!spec)
    return {
      label: planName,
      text: discuss
        ? `Discuss the Plan ${planName}`
        : `Break the Plan ${planName} into tickets`,
      tokens: [],
    };

  const lead = discuss ? `Discuss the Plan ${planName} using ` : "Break ";
  const tail = discuss
    ? " as context."
    : ` into tickets in the Plan ${planName}`;
  return {
    label: planName,
    text: `${lead}${spec.title}${tail}`,
    tokens: [
      {
        kind: "record",
        start: lead.length,
        end: lead.length + spec.title.length,
        text: spec.title,
        record: spec,
      },
    ],
  };
}
