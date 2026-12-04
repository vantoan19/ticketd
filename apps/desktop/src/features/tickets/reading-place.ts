import { createContext } from "react";

/**
 * How far down the open ticket is read, kept in the ticket scope's place. The
 * detail pane reports it as the person scrolls; a ticket page asks for where to
 * start when it is shown (the top, unless a recalled place owes it a position).
 */
export interface ReadingPlace {
  remember: (reference: string, top: number) => void;
  of: (reference: string) => number;
}

export const ReadingPlaceContext = createContext<ReadingPlace | null>(null);
