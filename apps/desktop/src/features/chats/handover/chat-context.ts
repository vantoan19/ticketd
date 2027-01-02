import { createContext } from "react";

/** The Chat a menu belongs to, and whether a sent handoff already holds it. */
export const HandoverChatContext = createContext<{
  chatId: string;
  held: boolean;
} | null>(null);

/** What a conversation that changed hands says beside its messages. */
export const HandoverTranscriptContext = createContext<{
  /** The Harness that ran each Turn, by `turn_id`; empty until the Chat changes hands. */
  ranOn: ReadonlyMap<string, RanOn>;
  /** The handoff each opening message went with, by the message's ID. */
  sentWith: ReadonlyMap<string, { handoverId: string; parts: number }>;
  /** Session dividers a handoff's own divider stands for. */
  covered: ReadonlySet<string>;
} | null>(null);

export interface RanOn {
  harness: { id: string; name: string };
  model?: string | undefined;
}
