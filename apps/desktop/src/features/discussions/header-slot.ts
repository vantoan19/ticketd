import { createContext } from "react";

/** Where a record's header takes its "Discussion" button; null without a header. */
export const DiscussionSlot = createContext<HTMLElement | null>(null);

/** A column beside a whole record page, where its open discussion stands. */
export const DiscussionColumn = createContext<HTMLElement | null>(null);
